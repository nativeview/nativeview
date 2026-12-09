//! Lowers parsed [`ColorSpec`] values into compile-time `ColorRgba` or runtime `ColorExpr::resolve`.

use nativeview_style_syntax::{
    ColorExpr as CssColorExpr, ColorSpec, ColorValue, Rgba8, SemanticColor as SynSemanticColor,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use crate::color_math::{eval_color_expr, rgba_tokens, scale_alpha};
use crate::palette::lookup_palette;

/// Maps `nativeview_style_syntax::SemanticColor` to `::nativeview_style::SemanticColor::<Var>`.
pub(crate) fn semantic_color_tokens(sem: SynSemanticColor) -> TokenStream {
    let sc = quote! { ::nativeview_style::SemanticColor };
    match sem {
        SynSemanticColor::Background => quote! { #sc::Background },
        SynSemanticColor::Foreground => quote! { #sc::Foreground },
        SynSemanticColor::Surface => quote! { #sc::Surface },
        SynSemanticColor::SurfaceForeground => quote! { #sc::SurfaceForeground },
        SynSemanticColor::Card => quote! { #sc::Card },
        SynSemanticColor::CardForeground => quote! { #sc::CardForeground },
        SynSemanticColor::Popover => quote! { #sc::Popover },
        SynSemanticColor::PopoverForeground => quote! { #sc::PopoverForeground },
        SynSemanticColor::Sunken => quote! { #sc::Sunken },
        SynSemanticColor::Muted => quote! { #sc::Muted },
        SynSemanticColor::MutedForeground => quote! { #sc::MutedForeground },
        SynSemanticColor::Subtle => quote! { #sc::Subtle },
        SynSemanticColor::SubtleForeground => quote! { #sc::SubtleForeground },
        SynSemanticColor::Primary => quote! { #sc::Primary },
        SynSemanticColor::PrimaryForeground => quote! { #sc::PrimaryForeground },
        SynSemanticColor::Secondary => quote! { #sc::Secondary },
        SynSemanticColor::SecondaryForeground => quote! { #sc::SecondaryForeground },
        SynSemanticColor::Accent => quote! { #sc::Accent },
        SynSemanticColor::AccentForeground => quote! { #sc::AccentForeground },
        SynSemanticColor::Destructive => quote! { #sc::Destructive },
        SynSemanticColor::DestructiveForeground => quote! { #sc::DestructiveForeground },
        SynSemanticColor::Success => quote! { #sc::Success },
        SynSemanticColor::Warning => quote! { #sc::Warning },
        SynSemanticColor::Info => quote! { #sc::Info },
        SynSemanticColor::Border => quote! { #sc::Border },
        SynSemanticColor::BorderSubtle => quote! { #sc::BorderSubtle },
        SynSemanticColor::BorderStrong => quote! { #sc::BorderStrong },
        SynSemanticColor::Input => quote! { #sc::Input },
        SynSemanticColor::Ring => quote! { #sc::Ring },
    }
}

/// Lowers `spec` into a `ColorRgba` token expression (compile-time constant when static, or
/// `ColorExpr::resolve(__nv_theme)` when theme-dependent).
pub(crate) fn lower_color(
    spec: &ColorSpec,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let alpha_frac = spec.alpha.map(|a| a.as_fraction());

    // Fast path for compile-time concrete colors.
    if let Some(rgba) = try_eval_static_color(&spec.color, span)? {
        let final_c = match alpha_frac {
            Some(f) => scale_alpha(rgba, f),
            None => rgba,
        };
        return Ok(rgba_tokens(final_c));
    }

    if !themed {
        return Err(syn::Error::new(
            span,
            "internal error: theme-dependent color reached static lowering path",
        ));
    }

    let color_ref = match &spec.color {
        ColorValue::Semantic(sem) => {
            let role = semantic_color_tokens(*sem);
            quote! { ::nativeview_style::ColorRef::semantic(#role) }
        }
        ColorValue::Current | ColorValue::Inherit => {
            quote! { ::nativeview_style::ColorRef::semantic(::nativeview_style::SemanticColor::Foreground) }
        }
        ColorValue::CustomVar(name) => {
            quote! {
                ::nativeview_style::ColorRef::custom(
                    ::nativeview_style::TokenId::of(#name),
                    ::nativeview_style::__macro_support::ColorRgba::TRANSPARENT,
                )
            }
        }
        ColorValue::Arbitrary(css_expr) => lower_dynamic_css_color(css_expr, span)?,
        ColorValue::Transparent
        | ColorValue::White
        | ColorValue::Black
        | ColorValue::Palette { .. } => {
            return Err(syn::Error::new(
                span,
                "internal error: static color fell through to dynamic path",
            ));
        }
    };

    let expr = match alpha_frac {
        Some(f) => quote! { ::nativeview_style::ColorExpr::Alpha { base: #color_ref, alpha: #f } },
        None => quote! { ::nativeview_style::ColorExpr::Base(#color_ref) },
    };
    Ok(quote! { (#expr).resolve(__nv_theme) })
}

fn try_eval_static_color(val: &ColorValue, span: Span) -> syn::Result<Option<Rgba8>> {
    let out = match val {
        ColorValue::Transparent => Rgba8::new(0, 0, 0, 0),
        ColorValue::White => Rgba8::new(255, 255, 255, 255),
        ColorValue::Black => Rgba8::new(0, 0, 0, 255),
        ColorValue::Palette { family, shade } => {
            let (r, g, b) = lookup_palette(*family, *shade);
            Rgba8::new(r, g, b, 255)
        }
        ColorValue::Arbitrary(expr) => {
            if crate::color_math::color_expr_is_dynamic(expr) {
                return Ok(None);
            }
            eval_color_expr(expr, false, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(span, msg))?
        }
        ColorValue::Semantic(_)
        | ColorValue::Current
        | ColorValue::Inherit
        | ColorValue::CustomVar(_) => return Ok(None),
    };
    Ok(Some(out))
}

fn lower_dynamic_css_color(expr: &CssColorExpr, span: Span) -> syn::Result<TokenStream> {
    match expr {
        CssColorExpr::LightDark { light, dark } => {
            let l = eval_color_expr(light, false, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(span, msg))?;
            let d = eval_color_expr(dark, true, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(span, msg))?;
            let lt = rgba_tokens(l);
            let dt = rgba_tokens(d);
            Ok(quote! { ::nativeview_style::ColorRef::light_dark(#lt, #dt) })
        }
        CssColorExpr::Var { name, fallback } => {
            let fb_tok = match fallback.as_deref() {
                Some(nativeview_style_syntax::CssValue::Color(c)) => {
                    let rgba = eval_color_expr(c, false, &|_, _| None, 0)
                        .map_err(|msg| syn::Error::new(span, msg))?;
                    rgba_tokens(rgba)
                }
                _ => quote! { ::nativeview_style::__macro_support::ColorRgba::TRANSPARENT },
            };
            Ok(quote! {
                ::nativeview_style::ColorRef::custom(
                    ::nativeview_style::TokenId::of(#name),
                    #fb_tok,
                )
            })
        }
        _ => {
            let l = eval_color_expr(expr, false, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(span, msg))?;
            let d = eval_color_expr(expr, true, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(span, msg))?;
            if l == d {
                let t = rgba_tokens(l);
                Ok(quote! { ::nativeview_style::ColorRef::fixed(#t) })
            } else {
                let lt = rgba_tokens(l);
                let dt = rgba_tokens(d);
                Ok(quote! { ::nativeview_style::ColorRef::light_dark(#lt, #dt) })
            }
        }
    }
}
