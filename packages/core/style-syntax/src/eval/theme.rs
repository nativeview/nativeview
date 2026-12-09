//! Shared CSS `@theme` / `@variant` scope bucket collection and token value resolution.

use std::collections::BTreeMap;

use crate::css::{
    CssLength, CssThemeSheet, CssValue, LengthUnit, Rgba8, ThemeDecl, ThemeRule, ThemeScope,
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
    /// Declarations from `.light` / `[data-theme="light"]` / `@variant light`.
    pub light_variant: DeclMap,
    /// Declarations from `.dark` / `[data-theme="dark"]` / `@variant dark`.
    pub dark: DeclMap,
    /// Declarations from named `[data-theme="<name>"]` / `@variant <name>` scopes.
    pub named_variants: BTreeMap<String, DeclMap>,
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
    Named(String),
}

/// Collects declarations from `sheet` into partitioned [`ScopeBuckets`].
pub fn collect_scope_buckets(sheet: &CssThemeSheet) -> ScopeBuckets {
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
        ThemeScope::Root | ThemeScope::LayerTheme => {
            vec![inherited.cloned().unwrap_or(ScopeTarget::Root)]
        }
        ThemeScope::LightClass => vec![ScopeTarget::LightVariant],
        ThemeScope::DarkClass => vec![ScopeTarget::Dark],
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
