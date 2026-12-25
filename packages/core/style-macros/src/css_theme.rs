//! Compile-time CSS `@theme` / `@variant` / `:root` / `.dark` / `[data-theme="..."]` importer
//! powering `include_css_theme!("...")` and `css_theme!("...")`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use nativeview_style_syntax::eval::{
    collect_scope_buckets, explicit_color_scheme_dark, is_variant_dark, merge_decl_maps,
    resolve_value, DeclMap, ResolvedVal,
};
use nativeview_style_syntax::{
    parse_css_theme, CssPropertyRule, CssPropertySyntax, Polarity, Rgba8,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use nativeview_style_lower::rgba_tokens;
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

    let light_env = buckets.env_for(None, Polarity::Light);
    let dark_env = buckets.env_for(None, Polarity::Dark);

    let light_ov = emit_theme_override(&light_env, false, false, false, span)?;
    let dark_ov = emit_theme_override(&dark_env, true, true, false, span)?;

    let mut extra_calls = Vec::new();
    if !buckets.hc_light.is_empty() {
        let hc_light_env = buckets.env_for(None, Polarity::HighContrastLight);
        let ov = emit_theme_override(&hc_light_env, false, true, true, span)?;
        extra_calls.push(quote! { .with_high_contrast_light(#ov) });
    }
    if !buckets.hc_dark.is_empty() {
        let hc_dark_env = buckets.env_for(None, Polarity::HighContrastDark);
        let ov = emit_theme_override(&hc_dark_env, true, true, true, span)?;
        extra_calls.push(quote! { .with_high_contrast_dark(#ov) });
    }

    let prop_initials = buckets.property_initial_decls();
    for (vname, vmap) in &buckets.named_variants {
        let is_dark = is_variant_dark(vname, vmap);
        let merged = if is_dark {
            merge_decl_maps(&[&prop_initials, &buckets.theme, &buckets.root, &buckets.dark, vmap])
        } else {
            merge_decl_maps(&[&prop_initials, &buckets.theme, &buckets.root, vmap])
        };
        let ov = emit_theme_override(&merged, is_dark, is_dark, false, span)?;
        extra_calls.push(quote! { .with_variant(#vname, #ov) });
    }

    for skin_name in buckets.skin_names() {
        for pol in Polarity::ALL {
            let env = buckets.env_for(Some(&skin_name), pol);
            let ov = emit_theme_override(&env, pol.is_dark(), true, pol.is_high_contrast(), span)?;
            let pol_tok = polarity_tokens(pol);
            extra_calls.push(quote! { .with_skin(#skin_name, #pol_tok, #ov) });
        }
    }

    for prop in &sheet.properties {
        let prop_tok = emit_property_def(prop, &light_env, span)?;
        extra_calls.push(quote! { .with_property(#prop_tok) });
    }

    for cv in &sheet.custom_variants {
        if nativeview_style_syntax::parse_custom_variant_condition(&cv.condition).is_none() {
            return Err(syn::Error::new(
                span,
                format!(
                    "unsupported `@custom-variant {} {}` condition (expected e.g. `(&:hover)`, `(&:where([data-active]))`, `(&:is(.dark *))`, or `(@media print)`)",
                    cv.name, cv.condition
                ),
            ));
        }
        let name = &cv.name;
        let cond = &cv.condition;
        extra_calls.push(quote! { .with_custom_variant(#name, #cond) });
    }

    let dep_guard =
        include_dep_path.map(|p| quote! { const _: &[u8] = ::core::include_bytes!(#p); });
    Ok(quote! {
        {
            #dep_guard
            ::nativeview_style::CssThemePack::new(#light_ov, #dark_ov)
                #(#extra_calls)*
        }
    })
}

fn polarity_tokens(pol: Polarity) -> TokenStream {
    match pol {
        Polarity::Light => quote! { ::nativeview_style::Polarity::Light },
        Polarity::Dark => quote! { ::nativeview_style::Polarity::Dark },
        Polarity::HighContrastLight => quote! { ::nativeview_style::Polarity::HighContrastLight },
        Polarity::HighContrastDark => quote! { ::nativeview_style::Polarity::HighContrastDark },
    }
}

fn property_syntax_tokens(syntax: CssPropertySyntax) -> TokenStream {
    let s = quote! { ::nativeview_style::CssPropertySyntax };
    match syntax {
        CssPropertySyntax::Universal => quote! { #s::Universal },
        CssPropertySyntax::Color => quote! { #s::Color },
        CssPropertySyntax::Length => quote! { #s::Length },
        CssPropertySyntax::Number => quote! { #s::Number },
        CssPropertySyntax::Integer => quote! { #s::Integer },
        CssPropertySyntax::Percentage => quote! { #s::Percentage },
        CssPropertySyntax::LengthPercentage => quote! { #s::LengthPercentage },
        CssPropertySyntax::Angle => quote! { #s::Angle },
        CssPropertySyntax::Time => quote! { #s::Time },
        CssPropertySyntax::CustomIdent => quote! { #s::CustomIdent },
    }
}

fn emit_property_def(
    prop: &CssPropertyRule,
    env: &DeclMap,
    span: Span,
) -> syn::Result<TokenStream> {
    let name = &prop.name;
    let syntax_tok = property_syntax_tokens(prop.syntax);
    let inherits = prop.inherits;
    let initial_raw_tok = match &prop.initial_raw {
        Some(raw) => quote! { ::core::option::Option::Some(::nativeview_style::__macro_support::Cow::Borrowed(#raw)) },
        None => quote! { ::core::option::Option::None },
    };
    let initial_val_tok = match &prop.initial_value {
        Some(val) => {
            let mut visiting = Vec::new();
            match resolve_value(val, prop.span, env, false, 0, &mut visiting)
                .map_err(|err| syn::Error::new(span, err.message))?
            {
                Some(ResolvedVal::Color(rgba)) => {
                    let ct = rgba_tokens(rgba);
                    quote! { ::core::option::Option::Some(::nativeview_style::TokenValue::Color(#ct)) }
                }
                Some(ResolvedVal::LengthPx(px)) => {
                    quote! { ::core::option::Option::Some(::nativeview_style::TokenValue::Length(#px)) }
                }
                Some(ResolvedVal::Font(stack)) => {
                    quote! {
                        ::core::option::Option::Some(
                            ::nativeview_style::TokenValue::FontFamily(
                                ::nativeview_style::__macro_support::Cow::Borrowed(#stack)
                            )
                        )
                    }
                }
                None => quote! { ::core::option::Option::None },
            }
        }
        None => quote! { ::core::option::Option::None },
    };

    Ok(quote! {
        ::nativeview_style::CssPropertyDef {
            name: ::nativeview_style::__macro_support::Cow::Borrowed(#name),
            id: ::nativeview_style::TokenId::of(#name),
            syntax: #syntax_tok,
            inherits: #inherits,
            initial_value: #initial_val_tok,
            initial_raw: #initial_raw_tok,
        }
    })
}

fn emit_theme_override(
    env: &DeclMap,
    is_dark: bool,
    explicit_dark_flag: bool,
    high_contrast: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let mut ops = Vec::new();
    if explicit_dark_flag {
        ops.push(quote! { .dark(#is_dark) });
    } else if let Some(scheme_dark) = explicit_color_scheme_dark(env) {
        ops.push(quote! { .dark(#scheme_dark) });
    }
    if high_contrast {
        ops.push(quote! { .high_contrast(true) });
    }

    // Apply `--radius` (base_radius) and `--spacing` before specific `--radius-*` overrides so
    // explicit steps always win over derived steps.
    let mut visiting = Vec::new();
    if let Some((val, decl_span)) = env.get("--spacing") {
        visiting.clear();
        visiting.push("--spacing".to_owned());
        if let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, *decl_span, env, is_dark, 0, &mut visiting)
                .map_err(|err| syn::Error::new(span, err.message))?
        {
            ops.push(quote! { .spacing_unit(#px) });
        }
    }
    if let Some((val, decl_span)) = env.get("--radius") {
        visiting.clear();
        visiting.push("--radius".to_owned());
        if let Some(ResolvedVal::LengthPx(px)) =
            resolve_value(val, *decl_span, env, is_dark, 0, &mut visiting)
                .map_err(|err| syn::Error::new(span, err.message))?
        {
            ops.push(quote! { .base_radius(#px) });
        }
    }

    // Track semantic colors so `--color-<role>` wins over plain `--<role>` if both exist.
    let mut semantic_colors: BTreeMap<String, (bool, Rgba8)> = BTreeMap::new();
    let mut custom_ops = Vec::new();

    for (name, (val, decl_span)) in env {
        if !name.starts_with("--") || name == "--radius" || name == "--spacing" {
            continue;
        }
        visiting.clear();
        visiting.push(name.clone());
        let Some(resolved) = resolve_value(val, *decl_span, env, is_dark, 0, &mut visiting)
            .map_err(|err| syn::Error::new(span, err.message))?
        else {
            continue;
        };

        if let Some(step_name) = name.strip_prefix("--radius-")
            && let ResolvedVal::LengthPx(px) = resolved
            && let Ok(step_tok) = semantic_radius_ident(step_name, span)
        {
            ops.push(quote! { .radius(#step_tok, #px) });
            continue;
        }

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

        if let Some(ts_name) = name.strip_prefix("--text-")
            && let ResolvedVal::LengthPx(px) = resolved
            && let Some((ts_tok, default_lh)) = semantic_text_size_tokens(ts_name)
        {
            ops.push(quote! { .text_size(#ts_tok, #px, #default_lh) });
            continue;
        }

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
                if !is_prefixed {
                    let ct = rgba_tokens(rgba);
                    custom_ops.push(quote! {
                        .custom_color(::nativeview_style::TokenId::of(#name), #ct)
                    });
                }
                continue;
            }
        }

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
