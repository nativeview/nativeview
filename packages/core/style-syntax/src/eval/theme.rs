//! Shared CSS `@theme` / `@variant` / 2D `[data-skin][data-polarity]` scope bucket collection
//! and token value resolution.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_abi::Polarity;

use crate::css::{
    CssLength, CssPropertyRule, CssThemeSheet, CssValue, LengthUnit, Rgba8, ThemeDecl, ThemeRule,
    ThemeScope,
};
use crate::span::ByteSpan;

use super::calc::eval_calc_expr;
use super::color::eval_color_expr;

/// Ordered map of CSS custom property names to `(value, byte_span)` pairs.
pub type DeclMap = BTreeMap<String, (CssValue, ByteSpan)>;

/// Evaluation error carrying the originating source [`ByteSpan`] and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalError {
    /// Byte span in the source CSS stylesheet.
    pub span: ByteSpan,
    /// Human-readable error diagnostic.
    pub message: String,
}

impl EvalError {
    /// Constructs a new [`EvalError`] at `span`.
    pub fn new(span: ByteSpan, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }
}

/// Partitioned CSS variable declaration maps collected from a parsed [`CssThemeSheet`].
#[derive(Debug, Default, Clone)]
pub struct ScopeBuckets {
    /// Declarations from `@theme` / `@theme inline`.
    pub theme: DeclMap,
    /// Declarations from `:root` / `@layer theme`.
    pub root: DeclMap,
    /// Declarations from `.light` / `[data-theme="light"]` / `[data-polarity="light"]` / `@variant light`.
    pub light_variant: DeclMap,
    /// Declarations from `.dark` / `[data-theme="dark"]` / `[data-polarity="dark"]` / `@variant dark`.
    pub dark: DeclMap,
    /// Declarations from `[data-polarity="high-contrast-light"]` / `.hc-light`.
    pub hc_light: DeclMap,
    /// Declarations from `[data-polarity="high-contrast-dark"]` / `.hc-dark`.
    pub hc_dark: DeclMap,
    /// Declarations from 1D named `[data-theme="<name>"]` / `@variant <name>` scopes.
    pub named_variants: BTreeMap<String, DeclMap>,
    /// Polarity-agnostic base declarations for `[data-skin="<skin>"]`.
    pub skins: BTreeMap<String, DeclMap>,
    /// 2D cell declarations for `[data-skin="<skin>"][data-polarity="<polarity>"]` (or
    /// `[data-skin="<skin>"].dark`, nested `.dark` inside `[data-skin="<skin>"]`, etc.).
    pub skin_polarities: BTreeMap<(String, Polarity), DeclMap>,
    /// Registered `@property --name { ... }` descriptors from the stylesheet.
    pub properties: Vec<CssPropertyRule>,
}

impl ScopeBuckets {
    /// Returns all distinct skin identifiers declared in `[data-skin="..."]` or 2D compound rules.
    pub fn skin_names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for k in self.skins.keys() {
            names.insert(k.clone());
        }
        for (skin, _) in self.skin_polarities.keys() {
            names.insert(skin.clone());
        }
        names
    }

    /// Collects lowest-precedence initial values from registered `@property` rules.
    pub fn property_initial_decls(&self) -> DeclMap {
        let mut out = BTreeMap::new();
        for prop in &self.properties {
            if let Some(ref val) = prop.initial_value {
                out.insert(prop.name.clone(), (val.clone(), prop.span));
            }
        }
        out
    }

    /// Merges the ordered declaration cascade for `(skin, polarity)`:
    ///
    /// 1. `@property` `initial-value` defaults
    /// 2. `@theme` / `:root`
    /// 3. Skin base (`[data-skin="<skin>"]`)
    /// 4. Base polarity (`.light`/`.dark`), then skin + base polarity (`[data-skin].light`/`.dark`)
    /// 5. If high-contrast: global HC polarity (`[data-polarity="high-contrast-*"]`),
    ///    then exact 2D HC cell (`[data-skin][data-polarity="high-contrast-*"]`)
    pub fn env_for(&self, skin: Option<&str>, polarity: Polarity) -> DeclMap {
        let prop_initials = self.property_initial_decls();
        let mut layers: Vec<&DeclMap> = Vec::with_capacity(9);
        if !prop_initials.is_empty() {
            layers.push(&prop_initials);
        }
        layers.push(&self.theme);
        layers.push(&self.root);
        if let Some(skin_name) = skin
            && let Some(base_skin) = self.skins.get(skin_name)
        {
            layers.push(base_skin);
        }
        let base_pol = if polarity.is_dark() {
            Polarity::Dark
        } else {
            Polarity::Light
        };
        match base_pol {
            Polarity::Light => layers.push(&self.light_variant),
            Polarity::Dark => layers.push(&self.dark),
            _ => {}
        }
        if let Some(skin_name) = skin
            && let Some(cell) = self.skin_polarities.get(&(skin_name.to_owned(), base_pol))
        {
            layers.push(cell);
        }
        if polarity.is_high_contrast() {
            match polarity {
                Polarity::HighContrastLight => layers.push(&self.hc_light),
                Polarity::HighContrastDark => layers.push(&self.hc_dark),
                _ => {}
            }
            if let Some(skin_name) = skin
                && let Some(cell) = self.skin_polarities.get(&(skin_name.to_owned(), polarity))
            {
                layers.push(cell);
            }
        }
        merge_decl_maps(&layers)
    }
}

/// Concrete resolved CSS theme value.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedVal {
    /// Quantized 8-bit sRGBA color.
    Color(Rgba8),
    /// Logical pixel length.
    LengthPx(f32),
    /// Comma-joined font-family stack.
    Font(String),
}

#[derive(Clone)]
enum ScopeTarget {
    Theme,
    Root,
    LightVariant,
    Dark,
    HcLight,
    HcDark,
    Named(String),
    Skin(String),
    SkinPolarity(String, Polarity),
}

/// Collects declarations and deduplicated `@property` descriptors (last-wins per `--name`) from
/// `sheet` into partitioned [`ScopeBuckets`].
pub fn collect_scope_buckets(sheet: &CssThemeSheet) -> ScopeBuckets {
    let mut properties: Vec<CssPropertyRule> = Vec::with_capacity(sheet.properties.len());
    for prop in &sheet.properties {
        if let Some(existing) = properties.iter_mut().find(|p| p.name == prop.name) {
            *existing = prop.clone();
        } else {
            properties.push(prop.clone());
        }
    }
    let mut b = ScopeBuckets {
        properties,
        ..ScopeBuckets::default()
    };
    for rule in &sheet.rules {
        collect_rule(rule, None, &mut b);
    }
    b
}

fn collect_rule(rule: &ThemeRule, inherited: Option<&ScopeTarget>, out: &mut ScopeBuckets) {
    let targets = resolve_scope_targets(&rule.scope, inherited);
    if targets.is_empty() {
        for child in &rule.nested {
            collect_rule(child, inherited, out);
        }
        return;
    }
    for target in &targets {
        insert_decls(target, &rule.declarations, out);
        for child in &rule.nested {
            collect_rule(child, Some(target), out);
        }
    }
}

fn target_for_polarity(p: Polarity, inherited: Option<&ScopeTarget>) -> ScopeTarget {
    if let Some(ScopeTarget::Skin(skin) | ScopeTarget::SkinPolarity(skin, _)) = inherited {
        return ScopeTarget::SkinPolarity(skin.clone(), p);
    }
    match p {
        Polarity::Light => ScopeTarget::LightVariant,
        Polarity::Dark => ScopeTarget::Dark,
        Polarity::HighContrastLight => ScopeTarget::HcLight,
        Polarity::HighContrastDark => ScopeTarget::HcDark,
    }
}

fn resolve_scope_targets(scope: &ThemeScope, inherited: Option<&ScopeTarget>) -> Vec<ScopeTarget> {
    match scope {
        ThemeScope::Theme { .. } => vec![ScopeTarget::Theme],
        ThemeScope::Root | ThemeScope::LayerTheme => {
            vec![inherited.cloned().unwrap_or(ScopeTarget::Root)]
        }
        ThemeScope::LightClass => vec![target_for_polarity(Polarity::Light, inherited)],
        ThemeScope::DarkClass => vec![target_for_polarity(Polarity::Dark, inherited)],
        ThemeScope::DataTheme(name) | ThemeScope::Variant(name) => {
            if name.eq_ignore_ascii_case("dark") {
                vec![target_for_polarity(Polarity::Dark, inherited)]
            } else if name.eq_ignore_ascii_case("light") {
                vec![target_for_polarity(Polarity::Light, inherited)]
            } else if let Some(p) = Polarity::parse(name)
                && matches!(scope, ThemeScope::Variant(_))
            {
                vec![target_for_polarity(p, inherited)]
            } else {
                vec![ScopeTarget::Named(name.clone())]
            }
        }
        ThemeScope::Axis { skin, polarity } => match (skin, polarity) {
            (Some(s), Some(p)) => vec![ScopeTarget::SkinPolarity(s.clone(), *p)],
            (Some(s), None) => vec![ScopeTarget::Skin(s.clone())],
            (None, Some(p)) => vec![target_for_polarity(*p, inherited)],
            (None, None) => vec![inherited.cloned().unwrap_or(ScopeTarget::Root)],
        },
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
        ScopeTarget::HcLight => &mut out.hc_light,
        ScopeTarget::HcDark => &mut out.hc_dark,
        ScopeTarget::Named(name) => out.named_variants.entry(name.clone()).or_default(),
        ScopeTarget::Skin(name) => out.skins.entry(name.clone()).or_default(),
        ScopeTarget::SkinPolarity(name, pol) => out
            .skin_polarities
            .entry((name.clone(), *pol))
            .or_default(),
    };
    for d in decls {
        map.insert(d.name.clone(), (d.value.clone(), d.span));
    }
}

/// Merges ordered [`DeclMap`] layers left-to-right (later layers win).
pub fn merge_decl_maps(layers: &[&DeclMap]) -> DeclMap {
    let mut merged = BTreeMap::new();
    for layer in layers {
        for (k, v) in *layer {
            merged.insert(k.clone(), v.clone());
        }
    }
    merged
}

/// Returns `Some(true)` for `color-scheme: dark`, `Some(false)` for `color-scheme: light`, else `None`.
pub fn explicit_color_scheme_dark(env: &DeclMap) -> Option<bool> {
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

/// Returns `true` when a named variant explicitly sets `color-scheme: dark` or is named `"dark"`.
pub fn is_variant_dark(name: &str, decls: &DeclMap) -> bool {
    if let Some(explicit) = explicit_color_scheme_dark(decls) {
        return explicit;
    }
    name.eq_ignore_ascii_case("dark")
}

/// Resolves one [`CssValue`] against `env` for `is_dark` polarity, detecting cyclic `var(...)`.
pub fn resolve_value(
    val: &CssValue,
    span: ByteSpan,
    env: &DeclMap,
    is_dark: bool,
    depth: usize,
    visiting: &mut Vec<String>,
) -> Result<Option<ResolvedVal>, EvalError> {
    if depth > 16 {
        return Err(EvalError::new(
            span,
            "cyclic CSS `var()` reference detected in theme stylesheet",
        ));
    }
    match val {
        CssValue::Color(expr) => {
            let rgba = eval_color_expr(
                expr,
                is_dark,
                &|var_name, d| {
                    if d > 16 || visiting.iter().any(|k| k == var_name) {
                        return Some(Err(format!(
                            "cyclic CSS `var()` reference involving `{var_name}`"
                        )));
                    }
                    env.get(var_name).map(|(v, _)| Ok(v.clone()))
                },
                depth,
            )
            .map_err(|msg| EvalError::new(span, msg))?;
            Ok(Some(ResolvedVal::Color(rgba)))
        }
        CssValue::Var { name, fallback } => {
            if let Some((target, target_span)) = env.get(name) {
                if visiting.iter().any(|k| k == name) {
                    return Err(EvalError::new(
                        span,
                        format!("cyclic CSS `var()` reference involving `{name}`"),
                    ));
                }
                visiting.push(name.clone());
                let res = resolve_value(target, *target_span, env, is_dark, depth + 1, visiting);
                visiting.pop();
                res
            } else if let Some(fb) = fallback {
                resolve_value(fb, span, env, is_dark, depth + 1, visiting)
            } else {
                Err(EvalError::new(
                    span,
                    format!("unresolved CSS variable `{name}`"),
                ))
            }
        }
        CssValue::Length(len) => Ok(Some(ResolvedVal::LengthPx(css_length_to_px(*len)))),
        CssValue::Calc(expr) => {
            let px = eval_calc_expr(expr, span, env, is_dark, depth, visiting)?;
            Ok(Some(ResolvedVal::LengthPx(px)))
        }
        CssValue::FontStack(families) => Ok(Some(ResolvedVal::Font(families.join(", ")))),
        CssValue::Raw(_) => Ok(None),
    }
}

/// Converts a parsed [`CssLength`] to logical pixels (`px`) using a 16 px root font size.
pub fn css_length_to_px(len: CssLength) -> f32 {
    match len.unit {
        LengthUnit::Px | LengthUnit::Unitless => len.value,
        LengthUnit::Rem | LengthUnit::Em => len.value * 16.0,
        LengthUnit::Ch => len.value * 8.0,
        _ => len.value,
    }
}
