//! CSS theme scope collection and compile-time token resolution.
//!
//! Reuses [`nativeview_style_syntax::parse_css_theme`] for CSS parsing and delegates color and
//! `calc(...)` evaluation to [`super::color_eval`] and [`super::calc_eval`].

use std::borrow::Cow;
use std::collections::BTreeMap;

use nativeview_abi::ColorRgba;
use nativeview_style::{
    SemanticColor, SemanticRadius, SemanticTextSize, ThemeOverride, ThemeValues, TokenId,
    TokenValue,
};
use nativeview_style_syntax::{
    line_col_at, parse_css_theme, ByteSpan, ColorExpr, CssLength, CssThemeSheet, CssValue,
    LengthUnit, ThemeDecl, ThemeRule, ThemeScope,
};

use super::calc_eval::eval_calc_expr;
use super::color_eval::eval_color_expr;

/// Resolved custom CSS token value preserved for `create_theme! { custom { ... } }`.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedCustomToken {
    /// Resolved 8-bit sRGBA color value.
    Color(ColorRgba),
    /// Resolved logical pixel length value.
    Length(f32),
    /// Resolved font-family stack string.
    Font(String),
}

/// One resolved mode/variant layer (for example `light`, `dark`, or `ocean`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedThemeLayer {
    /// Human-readable mode/variant label (for example `"light"`, `"dark"`, `"ocean"`).
    pub mode_name: String,
    /// Whether this layer represents dark polarity.
    pub is_dark: bool,
    /// Whether dark polarity was explicitly declared (`color-scheme`, `.dark`, `@variant dark`).
    pub explicit_dark: bool,
    /// Optional `--spacing` base unit in logical pixels.
    pub spacing_unit: Option<f32>,
    /// Optional `--radius` base radius in logical pixels.
    pub base_radius: Option<f32>,
    /// Resolved built-in semantic color roles.
    pub colors: BTreeMap<SemanticColor, ColorRgba>,
    /// Resolved explicit semantic corner-radius overrides (`--radius-*`).
    pub radii: BTreeMap<SemanticRadius, f32>,
    /// Resolved semantic typography scale overrides (`--text-*`).
    pub text_sizes: BTreeMap<SemanticTextSize, (f32, f32)>,
    /// Optional `--font-sans` stack.
    pub font_sans: Option<String>,
    /// Optional `--font-serif` stack.
    pub font_serif: Option<String>,
    /// Optional `--font-mono` stack.
    pub font_mono: Option<String>,
    /// Remaining custom CSS variables (`--sidebar`, `--spacing-card`, etc.).
    pub custom: BTreeMap<String, ResolvedCustomToken>,
}

impl ResolvedThemeLayer {
    /// Converts this resolved layer into a runtime [`ThemeOverride`].
    pub fn to_theme_override(&self) -> ThemeOverride {
        let mut ov = ThemeOverride::new();
        if self.explicit_dark {
            ov = ov.dark(self.is_dark);
        }
        if let Some(unit) = self.spacing_unit {
            ov = ov.spacing_unit(unit);
        }
        if let Some(base) = self.base_radius {
            ov = ov.base_radius(base);
        }
        for (&role, &color) in &self.colors {
            ov = ov.color(role, color);
        }
        for (&step, &px) in &self.radii {
            ov = ov.radius(step, px);
        }
        for (&step, &(px, lh)) in &self.text_sizes {
            ov = ov.text_size(step, px, lh);
        }
        if let Some(ref f) = self.font_sans {
            ov = ov.font_sans(Cow::Owned(f.clone()));
        }
        if let Some(ref f) = self.font_serif {
            ov = ov.font_serif(Cow::Owned(f.clone()));
        }
        if let Some(ref f) = self.font_mono {
            ov = ov.font_mono(Cow::Owned(f.clone()));
        }
        for (name, val) in &self.custom {
            let id = TokenId::from_str(name);
            ov = match val {
                ResolvedCustomToken::Color(c) => ov.custom_color(id, *c),
                ResolvedCustomToken::Length(px) => ov.custom_length(id, *px),
                ResolvedCustomToken::Font(s) => {
                    ov.custom(id, TokenValue::FontFamily(Cow::Owned(s.clone())))
                }
            };
        }
        ov
    }

    /// Resolves this layer onto [`ThemeValues::dark()`] or [`ThemeValues::light()`].
    pub fn to_theme_values(&self) -> ThemeValues {
        let base = if self.is_dark {
            ThemeValues::dark()
        } else {
            ThemeValues::light()
        };
        base.with_override(&self.to_theme_override())
    }
}

/// Complete resolved theme extracted from a CSS stylesheet.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedTheme {
    /// Source file label for diagnostics and emitted doc comments.
    pub source_label: String,
    /// Light-mode layer (`@theme` + `:root` + `.light` / `@variant light`).
    pub light: ResolvedThemeLayer,
    /// Dark-mode layer (`@theme` + `:root` + `.dark` / `@variant dark`).
    pub dark: ResolvedThemeLayer,
    /// `true` when the stylesheet declared dark overrides or `light-dark(...)` expressions.
    pub has_dark_rules: bool,
    /// Named theme variants from `[data-theme="<name>"]` and `@variant <name>`.
    pub variants: BTreeMap<String, ResolvedThemeLayer>,
}

/// Parses and resolves a Tailwind v4 / shadcn / Uniwind CSS theme string.
///
/// All parse and variable-resolution errors include exact `<source_label>:<line>:<col>` locations.
pub fn resolve_css_theme(src: &str, source_label: &str) -> Result<ImportedTheme, String> {
    let sheet = parse_css_theme(src).map_err(|err| {
        format!(
            "{source_label}:{}:{}: {}",
            err.location.line, err.location.col, err.message
        )
    })?;

    let buckets = collect_scope_buckets(&sheet);
    let light_env = merge_maps(&[&buckets.theme, &buckets.root, &buckets.light_variant]);
    let dark_env = merge_maps(&[&buckets.theme, &buckets.root, &buckets.dark]);

    let has_light_dark = light_env.values().any(|(v, _)| value_uses_light_dark(v));
    let has_dark_rules = !buckets.dark.is_empty() || has_light_dark;

    let light_is_dark = explicit_color_scheme_dark(&light_env);
    let light = resolve_layer(
        "light",
        &light_env,
        light_is_dark.unwrap_or(false),
        light_is_dark.is_some(),
        src,
        source_label,
    )?;
    let dark = resolve_layer("dark", &dark_env, true, true, src, source_label)?;

    let mut variants = BTreeMap::new();
    for (vname, vmap) in &buckets.named_variants {
        let is_dark = is_variant_dark(vname, vmap);
        let merged = if is_dark {
            merge_maps(&[&buckets.theme, &buckets.root, &buckets.dark, vmap])
        } else {
            merge_maps(&[&buckets.theme, &buckets.root, vmap])
        };
        let layer = resolve_layer(vname, &merged, is_dark, is_dark, src, source_label)?;
        variants.insert(vname.clone(), layer);
    }

    Ok(ImportedTheme {
        source_label: source_label.to_owned(),
        light,
        dark,
        has_dark_rules,
        variants,
    })
}

pub(crate) type DeclMap = BTreeMap<String, (CssValue, ByteSpan)>;

#[derive(Debug, Clone)]
pub(crate) enum ResolvedVal {
    Color(ColorRgba),
    LengthPx(f32),
    Font(String),
}

pub(crate) fn format_span_err(
    source_label: &str,
    src: &str,
    span: ByteSpan,
    msg: impl AsRef<str>,
) -> String {
    let loc = line_col_at(src, span.start);
    format!("{source_label}:{}:{}: {}", loc.line, loc.col, msg.as_ref())
}

#[derive(Default)]
struct ScopeBuckets {
    theme: DeclMap,
    root: DeclMap,
    light_variant: DeclMap,
    dark: DeclMap,
    named_variants: BTreeMap<String, DeclMap>,
}

#[derive(Clone)]
enum ScopeTarget {
    Theme,
    Root,
    LightVariant,
    Dark,
    Named(String),
}

fn collect_scope_buckets(sheet: &CssThemeSheet) -> ScopeBuckets {
    let mut b = ScopeBuckets::default();
    for rule in &sheet.rules {
        collect_rule(rule, None, &mut b);
    }
    b
}

fn collect_rule(rule: &ThemeRule, inherited: Option<&ScopeTarget>, out: &mut ScopeBuckets) {
    let targets = resolve_scope_targets(&rule.scope, inherited);
    for target in &targets {
        insert_decls(target, &rule.declarations, out);
    }
    let next_inherited = if targets.len() == 1 {
        targets.first()
    } else {
        inherited
    };
    for child in &rule.nested {
        collect_rule(child, next_inherited, out);
    }
}

fn resolve_scope_targets(scope: &ThemeScope, inherited: Option<&ScopeTarget>) -> Vec<ScopeTarget> {
    match scope {
        ThemeScope::Theme { .. } => vec![ScopeTarget::Theme],
        ThemeScope::Root => vec![inherited.cloned().unwrap_or(ScopeTarget::Root)],
        ThemeScope::LightClass => vec![ScopeTarget::LightVariant],
        ThemeScope::DarkClass => vec![ScopeTarget::Dark],
        ThemeScope::LayerTheme => vec![inherited.cloned().unwrap_or(ScopeTarget::Root)],
        ThemeScope::DataTheme(name) | ThemeScope::Variant(name) => {
            if name.eq_ignore_ascii_case("dark") {
                vec![ScopeTarget::Dark]
            } else if name.eq_ignore_ascii_case("light") {
                vec![ScopeTarget::LightVariant]
            } else {
                vec![ScopeTarget::Named(name.clone())]
            }
        }
        ThemeScope::SelectorList(list) => list
            .iter()
            .flat_map(|s| resolve_scope_targets(s, inherited))
            .collect(),
    }
}

fn insert_decls(target: &ScopeTarget, decls: &[ThemeDecl], out: &mut ScopeBuckets) {
    let map = match target {
        ScopeTarget::Theme => &mut out.theme,
        ScopeTarget::Root => &mut out.root,
        ScopeTarget::LightVariant => &mut out.light_variant,
        ScopeTarget::Dark => &mut out.dark,
        ScopeTarget::Named(name) => out.named_variants.entry(name.clone()).or_default(),
    };
    for d in decls {
        map.insert(d.name.clone(), (d.value.clone(), d.span));
    }
}

fn merge_maps(layers: &[&DeclMap]) -> DeclMap {
    let mut merged = BTreeMap::new();
    for layer in layers {
        for (k, v) in *layer {
            merged.insert(k.clone(), v.clone());
        }
    }
    merged
}

fn explicit_color_scheme_dark(env: &DeclMap) -> Option<bool> {
    if let Some((CssValue::Raw(raw), _)) = env.get("color-scheme") {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("dark") {
            return Some(true);
        }
        if trimmed.eq_ignore_ascii_case("light") {
            return Some(false);
        }
    }
    None
}

fn is_variant_dark(name: &str, decls: &DeclMap) -> bool {
    if let Some(explicit) = explicit_color_scheme_dark(decls) {
        return explicit;
    }
    name.eq_ignore_ascii_case("dark")
}

fn value_uses_light_dark(val: &CssValue) -> bool {
    match val {
        CssValue::Color(expr) => color_expr_uses_light_dark(expr),
        CssValue::Var {
            fallback: Some(fb), ..
        } => value_uses_light_dark(fb),
        _ => false,
    }
}

fn color_expr_uses_light_dark(expr: &ColorExpr) -> bool {
    match expr {
        ColorExpr::LightDark { .. } => true,
        ColorExpr::ColorMix { first, second, .. } => {
            color_expr_uses_light_dark(&first.color) || color_expr_uses_light_dark(&second.color)
        }
        ColorExpr::Var {
            fallback: Some(fb), ..
        } => value_uses_light_dark(fb),
        _ => false,
    }
}

fn resolve_layer(
    mode_name: &str,
    env: &DeclMap,
    is_dark: bool,
    explicit_dark: bool,
    src: &str,
    source_label: &str,
) -> Result<ResolvedThemeLayer, String> {
    let mut layer = ResolvedThemeLayer {
        mode_name: mode_name.to_owned(),
        is_dark,
        explicit_dark,
        spacing_unit: None,
        base_radius: None,
        colors: BTreeMap::new(),
        radii: BTreeMap::new(),
        text_sizes: BTreeMap::new(),
        font_sans: None,
        font_serif: None,
        font_mono: None,
        custom: BTreeMap::new(),
    };

    if let Some((val, span)) = env.get("--spacing")
        && let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, *span, env, is_dark, 0, src, source_label)?
    {
        layer.spacing_unit = Some(px);
    }
    if let Some((val, span)) = env.get("--radius")
        && let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, *span, env, is_dark, 0, src, source_label)?
    {
        layer.base_radius = Some(px);
    }

    // Track whether each semantic color came from `--color-<role>` (takes precedence over `--<role>`).
    let mut semantic_colors: BTreeMap<SemanticColor, (bool, ColorRgba)> = BTreeMap::new();

    for (name, (val, span)) in env {
        if !name.starts_with("--") || name == "--radius" || name == "--spacing" {
            continue;
        }
        let Some(resolved) = resolve_value(val, *span, env, is_dark, 0, src, source_label)? else {
            continue;
        };

        if let Some(step_name) = name.strip_prefix("--radius-")
            && let ResolvedVal::LengthPx(px) = resolved
            && let Some(step) = SemanticRadius::from_name(step_name)
        {
            layer.radii.insert(step, px);
            continue;
        }

        if let ResolvedVal::Font(ref stack) = resolved {
            match name.as_str() {
                "--font-sans" => {
                    layer.font_sans = Some(stack.clone());
                    continue;
                }
                "--font-serif" => {
                    layer.font_serif = Some(stack.clone());
                    continue;
                }
                "--font-mono" => {
                    layer.font_mono = Some(stack.clone());
                    continue;
                }
                _ => {}
            }
        }

        if let Some(ts_name) = name.strip_prefix("--text-")
            && let ResolvedVal::LengthPx(px) = resolved
            && let Some((step, default_lh)) = semantic_text_size_default(ts_name)
        {
            layer.text_sizes.insert(step, (px, default_lh));
            continue;
        }

        if let ResolvedVal::Color(rgba) = resolved {
            let (stripped, is_prefixed) = if let Some(s) = name.strip_prefix("--color-") {
                (s, true)
            } else {
                (name.strip_prefix("--").unwrap_or(name), false)
            };
            if let Some(role) = SemanticColor::from_name(stripped) {
                let replace = match semantic_colors.get(&role) {
                    None => true,
                    Some((prev_prefixed, _)) => is_prefixed || !prev_prefixed,
                };
                if replace {
                    semantic_colors.insert(role, (is_prefixed, rgba));
                }
                if !is_prefixed {
                    layer
                        .custom
                        .insert(name.clone(), ResolvedCustomToken::Color(rgba));
                }
                continue;
            }
        }

        match resolved {
            ResolvedVal::Color(rgba) => {
                layer
                    .custom
                    .insert(name.clone(), ResolvedCustomToken::Color(rgba));
            }
            ResolvedVal::LengthPx(px) => {
                layer
                    .custom
                    .insert(name.clone(), ResolvedCustomToken::Length(px));
            }
            ResolvedVal::Font(stack) => {
                layer
                    .custom
                    .insert(name.clone(), ResolvedCustomToken::Font(stack));
            }
        }
    }

    for (role, (_, rgba)) in semantic_colors {
        layer.colors.insert(role, rgba);
    }

    Ok(layer)
}

pub(crate) fn resolve_value(
    val: &CssValue,
    span: ByteSpan,
    env: &DeclMap,
    is_dark: bool,
    depth: usize,
    src: &str,
    source_label: &str,
) -> Result<Option<ResolvedVal>, String> {
    if depth > 16 {
        return Err(format_span_err(
            source_label,
            src,
            span,
            "cyclic CSS `var()` reference detected in theme stylesheet",
        ));
    }
    match val {
        CssValue::Color(expr) => {
            let rgba = eval_color_expr(expr, span, env, is_dark, depth, src, source_label)?;
            Ok(Some(ResolvedVal::Color(rgba)))
        }
        CssValue::Var { name, fallback } => {
            if let Some((target, target_span)) = env.get(name) {
                resolve_value(target, *target_span, env, is_dark, depth + 1, src, source_label)
            } else if let Some(fb) = fallback {
                resolve_value(fb, span, env, is_dark, depth + 1, src, source_label)
            } else {
                Err(format_span_err(
                    source_label,
                    src,
                    span,
                    format!("unresolved CSS variable `{name}`"),
                ))
            }
        }
        CssValue::Length(len) => Ok(Some(ResolvedVal::LengthPx(css_length_to_px(*len)))),
        CssValue::Calc(expr) => {
            let px = eval_calc_expr(expr, span, env, is_dark, depth, src, source_label)?;
            Ok(Some(ResolvedVal::LengthPx(px)))
        }
        CssValue::FontStack(families) => Ok(Some(ResolvedVal::Font(families.join(", ")))),
        CssValue::Raw(_) => Ok(None),
    }
}

fn css_length_to_px(len: CssLength) -> f32 {
    match len.unit {
        LengthUnit::Px | LengthUnit::Unitless => len.value,
        LengthUnit::Rem | LengthUnit::Em => len.value * 16.0,
        LengthUnit::Ch => len.value * 8.0,
        _ => len.value,
    }
}

fn semantic_text_size_default(name: &str) -> Option<(SemanticTextSize, f32)> {
    let step = SemanticTextSize::from_name(name)?;
    let (_, default_lh) = nativeview_style::DEFAULT_TEXT_SIZES[step.index()];
    Some((step, default_lh))
}
