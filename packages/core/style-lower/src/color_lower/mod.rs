//! Lowers parsed [`ColorSpec`] values into compile-time `ColorRgba` or runtime `ColorExpr::resolve`.

pub(crate) mod math;
mod palette;

use nativeview_style_syntax::{
    CssColorExpr, CssColorMixSpace, ColorSpec, ColorValue, CssValue, Rgba8,
    SemanticColor as SynSemanticColor,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use crate::color_lower::math::{
    color_expr_is_dynamic, eval_color_expr, normalize_mix_weights, rgba_tokens, scale_alpha,
};
use self::palette::lookup_palette;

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
        SynSemanticColor::DestructiveSubtle => quote! { #sc::DestructiveSubtle },
        SynSemanticColor::DestructiveBorder => quote! { #sc::DestructiveBorder },
        SynSemanticColor::DestructiveText => quote! { #sc::DestructiveText },
        SynSemanticColor::Success => quote! { #sc::Success },
        SynSemanticColor::SuccessForeground => quote! { #sc::SuccessForeground },
        SynSemanticColor::SuccessSubtle => quote! { #sc::SuccessSubtle },
        SynSemanticColor::SuccessBorder => quote! { #sc::SuccessBorder },
        SynSemanticColor::SuccessText => quote! { #sc::SuccessText },
        SynSemanticColor::Warning => quote! { #sc::Warning },
        SynSemanticColor::WarningForeground => quote! { #sc::WarningForeground },
        SynSemanticColor::WarningSubtle => quote! { #sc::WarningSubtle },
        SynSemanticColor::WarningBorder => quote! { #sc::WarningBorder },
        SynSemanticColor::WarningText => quote! { #sc::WarningText },
        SynSemanticColor::Info => quote! { #sc::Info },
        SynSemanticColor::InfoForeground => quote! { #sc::InfoForeground },
        SynSemanticColor::InfoSubtle => quote! { #sc::InfoSubtle },
        SynSemanticColor::InfoBorder => quote! { #sc::InfoBorder },
        SynSemanticColor::InfoText => quote! { #sc::InfoText },
        SynSemanticColor::Border => quote! { #sc::Border },
        SynSemanticColor::BorderSubtle => quote! { #sc::BorderSubtle },
        SynSemanticColor::BorderStrong => quote! { #sc::BorderStrong },
        SynSemanticColor::Input => quote! { #sc::Input },
        SynSemanticColor::Ring => quote! { #sc::Ring },
        SynSemanticColor::AccentBorder => quote! { #sc::AccentBorder },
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
        ColorValue::Arbitrary(css_expr) => {
            let resolved = lower_dynamic_css_color(css_expr, span)?;
            return Ok(match alpha_frac {
                Some(f) => quote! { ::nativeview_style::color::scale_alpha(#resolved, #f) },
                None => resolved,
            });
        }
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

pub(crate) fn try_eval_static_color(val: &ColorValue, span: Span) -> syn::Result<Option<Rgba8>> {
    let out = match val {
        ColorValue::Transparent => Rgba8::new(0, 0, 0, 0),
        ColorValue::White => Rgba8::new(255, 255, 255, 255),
        ColorValue::Black => Rgba8::new(0, 0, 0, 255),
        ColorValue::Palette { family, shade } => {
            let (r, g, b) = lookup_palette(*family, *shade);
            Rgba8::new(r, g, b, 255)
        }
        ColorValue::Arbitrary(expr) => {
            if color_expr_is_dynamic(expr) {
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

fn css_color_contains_var(expr: &CssColorExpr) -> bool {
    match expr {
        CssColorExpr::Var { .. } => true,
        CssColorExpr::LightDark { light, dark } => {
            css_color_contains_var(light) || css_color_contains_var(dark)
        }
        CssColorExpr::ColorMix { first, second, .. } => {
            css_color_contains_var(&first.color) || css_color_contains_var(&second.color)
        }
        _ => false,
    }
}

/// Lowers a dynamic [`CssColorExpr`] (`light-dark(...)`, `var(...)`, `color-mix(...)`) into a
/// zero-allocation runtime `ColorRgba` expression evaluated against `__nv_theme`.
fn lower_dynamic_css_color(expr: &CssColorExpr, span: Span) -> syn::Result<TokenStream> {
    if !color_expr_is_dynamic(expr) {
        let rgba = eval_color_expr(expr, false, &|_, _| None, 0)
            .map_err(|msg| syn::Error::new(span, msg))?;
        return Ok(rgba_tokens(rgba));
    }

    // Pure `light-dark(...)` / `color-mix(...)` with no `var(...)` can be pre-evaluated at compile
    // time for both light and dark modes with exact gamut-mapped precision.
    if !css_color_contains_var(expr) {
        let l = eval_color_expr(expr, false, &|_, _| None, 0)
            .map_err(|msg| syn::Error::new(span, msg))?;
        let d = eval_color_expr(expr, true, &|_, _| None, 0)
            .map_err(|msg| syn::Error::new(span, msg))?;
        if l == d {
            return Ok(rgba_tokens(l));
        }
        let lt = rgba_tokens(l);
        let dt = rgba_tokens(d);
        return Ok(quote! { ::nativeview_style::ColorRef::light_dark(#lt, #dt).resolve(__nv_theme) });
    }

    match expr {
        CssColorExpr::LightDark { light, dark } => {
            let l_ts = lower_dynamic_css_color(light, span)?;
            let d_ts = lower_dynamic_css_color(dark, span)?;
            Ok(quote! { if __nv_theme.is_dark { #d_ts } else { #l_ts } })
        }
        CssColorExpr::Var { name, fallback } => {
            let fb_ts = match fallback.as_deref() {
                Some(CssValue::Color(c)) => lower_dynamic_css_color(c, span)?,
                Some(CssValue::Var {
                    name: fnm,
                    fallback: ffb,
                }) => {
                    let wrapped = CssColorExpr::Var {
                        name: fnm.clone(),
                        fallback: ffb.clone(),
                    };
                    lower_dynamic_css_color(&wrapped, span)?
                }
                _ => quote! { ::nativeview_style::__macro_support::ColorRgba::TRANSPARENT },
            };
            Ok(quote! {
                __nv_theme
                    .custom_color(::nativeview_style::TokenId::of(#name))
                    .unwrap_or_else(|| #fb_ts)
            })
        }
        CssColorExpr::ColorMix {
            space,
            first,
            second,
            ..
        } => {
            let c1 = lower_dynamic_css_color(&first.color, span)?;
            let c2 = lower_dynamic_css_color(&second.color, span)?;
            let (p1, _p2, alpha_mult) = normalize_mix_weights(first.percent, second.percent);
            let p1_f32 = p1 as f32;
            let mix_fn = match space {
                CssColorMixSpace::Srgb | CssColorMixSpace::DisplayP3 | CssColorMixSpace::SrgbLinear => {
                    quote! { ::nativeview_style::color::mix_srgb }
                }
                CssColorMixSpace::Oklab | CssColorMixSpace::Oklch | CssColorMixSpace::Hsl => {
                    quote! { ::nativeview_style::color::mix_oklab }
                }
            };
            let mixed = quote! { #mix_fn(#c1, #c2, #p1_f32) };
            if alpha_mult < 1.0 - 1e-6 {
                let am = alpha_mult as f32;
                Ok(quote! { ::nativeview_style::color::scale_alpha(#mixed, #am) })
            } else {
                Ok(mixed)
            }
        }
        _ => {
            let rgba = eval_color_expr(expr, false, &|_, _| None, 0)
                .map_err(|msg| syn::Error::new(span, msg))?;
            Ok(rgba_tokens(rgba))
        }
    }
}
