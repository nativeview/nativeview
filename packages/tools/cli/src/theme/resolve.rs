//! CSS theme scope collection and compile-time token resolution for `nv theme import`.
//!
//! Delegates CSS parsing, scope bucket collection, color evaluation, and `calc(...)` evaluation
//! to [`nativeview_style_syntax::eval`].

use std::borrow::Cow;
use std::collections::BTreeMap;

use nativeview_abi::ColorRgba;
use nativeview_style::{
    SemanticColor, SemanticRadius, SemanticTextSize, ThemeOverride, ThemeValues, TokenId,
    TokenValue,
};
use nativeview_style_syntax::eval::{
    collect_scope_buckets, explicit_color_scheme_dark, is_variant_dark, merge_decl_maps,
    resolve_value, value_uses_light_dark, DeclMap, EvalError, ResolvedVal,
};
use nativeview_style_syntax::{line_col_at, parse_css_theme, Rgba8};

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
    let light_env = merge_decl_maps(&[&buckets.theme, &buckets.root, &buckets.light_variant]);
    let dark_env = merge_decl_maps(&[&buckets.theme, &buckets.root, &buckets.dark]);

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
            merge_decl_maps(&[&buckets.theme, &buckets.root, &buckets.dark, vmap])
        } else {
            merge_decl_maps(&[&buckets.theme, &buckets.root, vmap])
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

fn format_eval_err(source_label: &str, src: &str, err: EvalError) -> String {
    let loc = line_col_at(src, err.span.start);
    format!("{source_label}:{}:{}: {}", loc.line, loc.col, err.message)
}

#[inline]
fn rgba8_to_color(c: Rgba8) -> ColorRgba {
    ColorRgba::rgba(c.r, c.g, c.b, c.a)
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

    let mut visiting = Vec::new();
    if let Some((val, span)) = env.get("--spacing") {
        visiting.clear();
        visiting.push("--spacing".to_owned());
        if let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, *span, env, is_dark, 0, &mut visiting)
                .map_err(|err| format_eval_err(source_label, src, err))?
        {
            layer.spacing_unit = Some(px);
        }
    }
    if let Some((val, span)) = env.get("--radius") {
        visiting.clear();
        visiting.push("--radius".to_owned());
        if let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, *span, env, is_dark, 0, &mut visiting)
                .map_err(|err| format_eval_err(source_label, src, err))?
        {
            layer.base_radius = Some(px);
        }
    }

    // Track whether each semantic color came from `--color-<role>` (takes precedence over `--<role>`).
    let mut semantic_colors: BTreeMap<SemanticColor, (bool, ColorRgba)> = BTreeMap::new();

    for (name, (val, span)) in env {
        if !name.starts_with("--") || name == "--radius" || name == "--spacing" {
            continue;
        }
        visiting.clear();
        visiting.push(name.clone());
        let Some(resolved) = resolve_value(val, *span, env, is_dark, 0, &mut visiting)
            .map_err(|err| format_eval_err(source_label, src, err))?
        else {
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

        if let ResolvedVal::Color(raw) = resolved {
            let rgba = rgba8_to_color(raw);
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
            ResolvedVal::Color(raw) => {
                layer.custom.insert(
                    name.clone(),
                    ResolvedCustomToken::Color(rgba8_to_color(raw)),
                );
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

fn semantic_text_size_default(name: &str) -> Option<(SemanticTextSize, f32)> {
    let step = SemanticTextSize::from_name(name)?;
    let (_, default_lh) = nativeview_style::DEFAULT_TEXT_SIZES[step.index()];
    Some((step, default_lh))
}
