//! Compile-time CSS `@theme` / `@variant` / `:root` / `.dark` / `[data-theme="..."]` importer
//! powering `include_css_theme!("...")` and `css_theme!("...")`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use nativeview_style_syntax::{
    parse_css_theme, CssLength, CssThemeSheet, CssValue, LengthUnit, Rgba8, ThemeDecl, ThemeRule,
    ThemeScope,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use crate::color_math::{eval_color_expr, rgba_tokens};
use crate::css_calc::eval_calc_expr;
use crate::tokens_dsl::{semantic_color_ident, semantic_radius_ident};

/// Entrypoint for `css_theme!("inline css")`.
pub(crate) fn expand_css_theme(input: TokenStream) -> TokenStream {
    let lit: syn::LitStr = match syn::parse2(input) {
        Ok(l) => l,
        Err(err) => return err.to_compile_error(),
    };
    match compile_css_theme_str(&lit.value(), lit.span(), None) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

/// Entrypoint for `include_css_theme!("relative/path/to/theme.css")`.
pub(crate) fn expand_include_css_theme(input: TokenStream) -> TokenStream {
    let lit: syn::LitStr = match syn::parse2(input) {
        Ok(l) => l,
        Err(err) => return err.to_compile_error(),
    };
    let manifest_dir = match std::env::var("CARGO_MANIFEST_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(err) => {
            return syn::Error::new(
                lit.span(),
                format!("`CARGO_MANIFEST_DIR` is not set: {err}"),
            )
            .to_compile_error();
        }
    };
    let raw_rel = lit.value();
    if raw_rel.trim().is_empty() {
        return syn::Error::new(lit.span(), "`include_css_theme!` path cannot be empty")
            .to_compile_error();
    }
    let rel_path = Path::new(&raw_rel);
    if rel_path.is_absolute()
        || rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return syn::Error::new(
            lit.span(),
            format!(
                "`include_css_theme!` path `{raw_rel}` must be a crate-relative path inside `CARGO_MANIFEST_DIR` without `..` or leading root"
            ),
        )
        .to_compile_error();
    }
    let full_path = manifest_dir.join(rel_path);
    let bytes = match std::fs::read(&full_path) {
        Ok(b) => b,
        Err(err) => {
            return syn::Error::new(
                lit.span(),
                format!(
                    "failed to read CSS theme file `{}`: {err}",
                    full_path.display()
                ),
            )
            .to_compile_error();
        }
    };
    let src = match std::str::from_utf8(&bytes) {
        Ok(s) => s,
        Err(err) => {
            return syn::Error::new(
                lit.span(),
                format!(
                    "CSS theme file `{}` is not valid UTF-8: {err}",
                    full_path.display()
                ),
            )
            .to_compile_error();
        }
    };
    let abs_path_str = full_path.to_string_lossy().into_owned();
    match compile_css_theme_str(src, lit.span(), Some(&abs_path_str)) {
        Ok(ts) => ts,
        Err(err) => err.to_compile_error(),
    }
}

fn compile_css_theme_str(
    src: &str,
    span: Span,
    include_dep_path: Option<&str>,
) -> syn::Result<TokenStream> {
    let sheet = parse_css_theme(src).map_err(|err| syn::Error::new(span, err.to_string()))?;
    let buckets = collect_scope_buckets(&sheet);

    let light_env = merge_maps(&[&buckets.theme, &buckets.root, &buckets.light_variant]);
    let dark_env = merge_maps(&[&buckets.theme, &buckets.root, &buckets.dark]);

    let light_ov = emit_theme_override(&light_env, false, false, span)?;
    let dark_ov = emit_theme_override(&dark_env, true, true, span)?;

    let mut variant_calls = Vec::new();
    for (vname, vmap) in &buckets.named_variants {
        let is_dark = is_variant_dark(vname, vmap);
        let merged = if is_dark {
            merge_maps(&[&buckets.theme, &buckets.root, &buckets.dark, vmap])
        } else {
            merge_maps(&[&buckets.theme, &buckets.root, vmap])
        };
        let ov = emit_theme_override(&merged, is_dark, is_dark, span)?;
        variant_calls.push(quote! { .with_variant(#vname, #ov) });
    }

    let dep_guard =
        include_dep_path.map(|p| quote! { const _: &[u8] = ::core::include_bytes!(#p); });
    Ok(quote! {
        {
            #dep_guard
            ::nativeview_style::CssThemePack::new(#light_ov, #dark_ov)
                #(#variant_calls)*
        }
    })
}

#[derive(Default)]
struct ScopeBuckets {
    theme: BTreeMap<String, CssValue>,
    root: BTreeMap<String, CssValue>,
    light_variant: BTreeMap<String, CssValue>,
    dark: BTreeMap<String, CssValue>,
    named_variants: BTreeMap<String, BTreeMap<String, CssValue>>,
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
        map.insert(d.name.clone(), d.value.clone());
    }
}

fn merge_maps(layers: &[&BTreeMap<String, CssValue>]) -> BTreeMap<String, CssValue> {
    let mut merged = BTreeMap::new();
    for layer in layers {
        for (k, v) in *layer {
            merged.insert(k.clone(), v.clone());
        }
    }
    merged
}

fn is_variant_dark(name: &str, decls: &BTreeMap<String, CssValue>) -> bool {
    if let Some(CssValue::Raw(raw)) = decls.get("color-scheme") {
        return raw.trim().eq_ignore_ascii_case("dark");
    }
    name.eq_ignore_ascii_case("dark")
}

#[derive(Debug, Clone)]
pub(crate) enum ResolvedVal {
    Color(Rgba8),
    LengthPx(f32),
    Font(String),
}

fn emit_theme_override(
    env: &BTreeMap<String, CssValue>,
    is_dark: bool,
    explicit_dark_flag: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let mut ops = Vec::new();
    if explicit_dark_flag {
        ops.push(quote! { .dark(#is_dark) });
    } else if let Some(CssValue::Raw(scheme)) = env.get("color-scheme") {
        if scheme.trim().eq_ignore_ascii_case("dark") {
            ops.push(quote! { .dark(true) });
        } else if scheme.trim().eq_ignore_ascii_case("light") {
            ops.push(quote! { .dark(false) });
        }
    }

    // Apply `--radius` (base_radius) and `--spacing` before specific `--radius-*` overrides so
    // explicit steps always win over derived steps.
    let mut visiting = Vec::new();
    if let Some(val) = env.get("--spacing") {
        visiting.clear();
        visiting.push("--spacing".to_owned());
        if let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, env, is_dark, 0, &mut visiting, span)?
        {
            ops.push(quote! { .spacing_unit(#px) });
        }
    }
    if let Some(val) = env.get("--radius") {
        visiting.clear();
        visiting.push("--radius".to_owned());
        if let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, env, is_dark, 0, &mut visiting, span)?
        {
            ops.push(quote! { .base_radius(#px) });
        }
    }

    // Track semantic colors so `--color-<role>` wins over plain `--<role>` if both exist.
    let mut semantic_colors: BTreeMap<String, (bool, Rgba8)> = BTreeMap::new();
    let mut custom_ops = Vec::new();

    for (name, val) in env {
        if !name.starts_with("--") || name == "--radius" || name == "--spacing" {
            continue;
        }
        visiting.clear();
        visiting.push(name.clone());
        let Some(resolved) = resolve_value(val, env, is_dark, 0, &mut visiting, span)? else {
            continue;
        };

        // `--radius-*`
        if let Some(step_name) = name.strip_prefix("--radius-")
            && let ResolvedVal::LengthPx(px) = resolved
            && let Ok(step_tok) = semantic_radius_ident(step_name, span)
        {
            ops.push(quote! { .radius(#step_tok, #px) });
            continue;
        }

        // `--font-sans` / `--font-serif` / `--font-mono`
        if let ResolvedVal::Font(ref stack) = resolved {
            match name.as_str() {
                "--font-sans" => {
                    ops.push(quote! { .font_sans(#stack) });
                    continue;
                }
                "--font-serif" => {
                    ops.push(quote! { .font_serif(#stack) });
                    continue;
                }
                "--font-mono" => {
                    ops.push(quote! { .font_mono(#stack) });
                    continue;
                }
                _ => {}
            }
        }

        // `--text-*`
        if let Some(ts_name) = name.strip_prefix("--text-")
            && let ResolvedVal::LengthPx(px) = resolved
            && let Some((ts_tok, default_lh)) = semantic_text_size_tokens(ts_name)
        {
            ops.push(quote! { .text_size(#ts_tok, #px, #default_lh) });
            continue;
        }

        // Semantic color: `--color-<role>` or `--<role>`
        if let ResolvedVal::Color(rgba) = resolved {
            let (stripped, is_prefixed) = if let Some(s) = name.strip_prefix("--color-") {
                (s, true)
            } else {
                (name.strip_prefix("--").unwrap_or(name), false)
            };
            if semantic_color_ident(stripped, span).is_ok() {
                let replace = match semantic_colors.get(stripped) {
                    None => true,
                    Some((prev_prefixed, _)) => is_prefixed || !prev_prefixed,
                };
                if replace {
                    semantic_colors.insert(stripped.to_owned(), (is_prefixed, rgba));
                }
                // Also store as custom token when non-prefixed so `bg-[--primary]` / `custom_color` works.
                if !is_prefixed {
                    let ct = rgba_tokens(rgba);
                    custom_ops.push(quote! {
                        .custom_color(::nativeview_style::TokenId::of(#name), #ct)
                    });
                }
                continue;
            }
        }

        // Any remaining custom token (`--sidebar`, `--spacing-card`, `--font-display`, etc.).
        match resolved {
            ResolvedVal::Color(rgba) => {
                let ct = rgba_tokens(rgba);
                custom_ops.push(quote! {
                    .custom_color(::nativeview_style::TokenId::of(#name), #ct)
                });
            }
            ResolvedVal::LengthPx(px) => {
                custom_ops.push(quote! {
                    .custom_length(::nativeview_style::TokenId::of(#name), #px)
                });
            }
            ResolvedVal::Font(stack) => {
                custom_ops.push(quote! {
                    .custom(
                        ::nativeview_style::TokenId::of(#name),
                        ::nativeview_style::TokenValue::FontFamily(
                            ::nativeview_style::__macro_support::Cow::Borrowed(#stack)
                        ),
                    )
                });
            }
        }
    }

    for (role_name, (_, rgba)) in semantic_colors {
        let role_tok = semantic_color_ident(&role_name, span)?;
        let ct = rgba_tokens(rgba);
        ops.push(quote! { .color(#role_tok, #ct) });
    }
    ops.extend(custom_ops);

    Ok(quote! {
        ::nativeview_style::ThemeOverride::new()
            #(#ops)*
    })
}

pub(crate) fn resolve_value(
    val: &CssValue,
    env: &BTreeMap<String, CssValue>,
    is_dark: bool,
    depth: usize,
    visiting: &mut Vec<String>,
    span: Span,
) -> syn::Result<Option<ResolvedVal>> {
    if depth > 16 {
        return Err(syn::Error::new(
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
                    env.get(var_name).map(|v| Ok(v.clone()))
                },
                depth,
            )
            .map_err(|msg| syn::Error::new(span, msg))?;
            Ok(Some(ResolvedVal::Color(rgba)))
        }
        CssValue::Var { name, fallback } => {
            if let Some(target) = env.get(name) {
                if visiting.iter().any(|k| k == name) {
                    return Err(syn::Error::new(
                        span,
                        format!("cyclic CSS `var()` reference involving `{name}`"),
                    ));
                }
                visiting.push(name.clone());
                let res = resolve_value(target, env, is_dark, depth + 1, visiting, span);
                visiting.pop();
                res
            } else if let Some(fb) = fallback {
                resolve_value(fb, env, is_dark, depth + 1, visiting, span)
            } else {
                Err(syn::Error::new(
                    span,
                    format!("unresolved CSS variable `{name}`"),
                ))
            }
        }
        CssValue::Length(len) => Ok(Some(ResolvedVal::LengthPx(css_length_to_px(*len)))),
        CssValue::Calc(expr) => {
            let px = eval_calc_expr(expr, env, is_dark, depth, visiting, span)?;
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

fn semantic_text_size_tokens(name: &str) -> Option<(TokenStream, f32)> {
    let st = quote! { ::nativeview_style::SemanticTextSize };
    let pair = match name {
        "xs" => (quote! { #st::Xs }, 16.0 / 12.0),
        "sm" => (quote! { #st::Sm }, 20.0 / 14.0),
        "base" => (quote! { #st::Base }, 24.0 / 16.0),
        "lg" => (quote! { #st::Lg }, 28.0 / 18.0),
        "xl" => (quote! { #st::Xl }, 28.0 / 20.0),
        "2xl" => (quote! { #st::Xl2 }, 32.0 / 24.0),
        "3xl" => (quote! { #st::Xl3 }, 36.0 / 30.0),
        "4xl" => (quote! { #st::Xl4 }, 40.0 / 36.0),
        _ => return None,
    };
    Some(pair)
}
