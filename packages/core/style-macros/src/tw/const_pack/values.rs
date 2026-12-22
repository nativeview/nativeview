//! Compile-time value & color lowering helpers for [`super::lower`].

use nativeview_style_syntax::{
    ColorSpec, ColorValue, CssLength, GridSpan, LengthUnit, LineHeightValue, RadiusValue,
    SizeValue, SpacingValue, StrokeWidth,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::super::color_lower::{semantic_color_tokens, try_eval_static_color};
use crate::color_math::scale_alpha;

pub(super) fn lower_const_color(
    target: TokenStream,
    c: &ColorSpec,
    span: Span,
    concrete_setter: TokenStream,
    semantic_setter: TokenStream,
) -> syn::Result<TokenStream> {
    let ms = quote! { ::nativeview_style::__macro_support };
    if let ColorValue::Semantic(sem) = c.color {
        let role = semantic_color_tokens(sem);
        let slot = match c.alpha.map(|a| a.as_fraction()) {
            Some(f) if f < 1.0 - 1e-4 => {
                let clamped = if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 };
                let a_u8 = (clamped * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                quote! { #ms::SemanticColorSlot::role_alpha_u8(#role.index() as ::core::primitive::u8, #a_u8) }
            }
            _ => quote! { #ms::SemanticColorSlot::role(#role.index() as ::core::primitive::u8) },
        };
        return Ok(quote! { #target.#semantic_setter(#slot) });
    }
    let Some(rgba) = try_eval_static_color(&c.color, span)? else {
        return Err(syn::Error::new(
            span,
            "internal error: dynamic color reached ConstStyleBuilder lowering",
        ));
    };
    let final_c = match c.alpha.map(|a| a.as_fraction()) {
        Some(f) => scale_alpha(rgba, f),
        None => rgba,
    };
    let (r, g, b, a) = (final_c.r, final_c.g, final_c.b, final_c.a);
    Ok(quote! { #target.#concrete_setter(#ms::Rgba::new(#r, #g, #b, #a)) })
}

pub(super) fn lower_const_grid_span(
    target: TokenStream,
    span: GridSpan,
    is_col: bool,
) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    let (start, end) = match span {
        GridSpan::Count(n) => (quote! { #ms::GridLine::Span(#n) }, quote! { #ms::GridLine::Auto }),
        GridSpan::Full => (
            quote! { #ms::GridLine::Line(1i16) },
            quote! { #ms::GridLine::Line(-1i16) },
        ),
        GridSpan::Auto => (quote! { #ms::GridLine::Auto }, quote! { #ms::GridLine::Auto }),
    };
    if is_col {
        quote! { #target.grid_column_start(#start).grid_column_end(#end) }
    } else {
        quote! { #target.grid_row_start(#start).grid_row_end(#end) }
    }
}

pub(super) fn const_spacing_px(v: &SpacingValue) -> f32 {
    match v {
        SpacingValue::Scale(step) => step * 4.0,
        SpacingValue::OnePx { negative } => {
            if *negative {
                -1.0
            } else {
                1.0
            }
        }
        SpacingValue::Auto => 0.0,
        SpacingValue::Length(len) => const_css_length_px(*len),
        _ => 0.0,
    }
}

pub(super) fn const_size_px(v: &SizeValue, negative: bool) -> f32 {
    let sign = if negative { -1.0 } else { 1.0 };
    match v {
        SizeValue::Scale(step) => step * 4.0 * sign,
        SizeValue::OnePx => 1.0 * sign,
        SizeValue::Named(tok) => tok.px() * sign,
        SizeValue::Length(len) => const_css_length_px(*len) * sign,
        _ => 0.0,
    }
}

pub(super) fn const_size_length(v: &SizeValue, is_vertical: bool, negative: bool) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    let sign = if negative { -1.0f32 } else { 1.0f32 };
    match v {
        SizeValue::Scale(step) => {
            let px = step * 4.0 * sign;
            quote! { #ms::Length::points(#px) }
        }
        SizeValue::OnePx => {
            let px = 1.0f32 * sign;
            quote! { #ms::Length::points(#px) }
        }
        SizeValue::Full => {
            let pct = 100.0f32 * sign;
            quote! { #ms::Length::percent(#pct) }
        }
        SizeValue::Screen => {
            let pct = 100.0f32 * sign;
            if is_vertical {
                quote! { #ms::Length::vh(#pct) }
            } else {
                quote! { #ms::Length::vw(#pct) }
            }
        }
        SizeValue::Dvh => {
            let pct = 100.0f32 * sign;
            quote! { #ms::Length::dvh(#pct) }
        }
        SizeValue::Svh => {
            let pct = 100.0f32 * sign;
            quote! { #ms::Length::svh(#pct) }
        }
        SizeValue::Lvh => {
            let pct = 100.0f32 * sign;
            quote! { #ms::Length::lvh(#pct) }
        }
        SizeValue::Dvw | SizeValue::Svw | SizeValue::Lvw => {
            let pct = 100.0f32 * sign;
            quote! { #ms::Length::vw(#pct) }
        }
        SizeValue::Fit => quote! { #ms::Length::FIT_CONTENT },
        SizeValue::FitContent(len) => {
            let px = const_css_length_px(*len);
            quote! { #ms::Length::fit_content(#px) }
        }
        SizeValue::Min => quote! { #ms::Length::MIN_CONTENT },
        SizeValue::Max => quote! { #ms::Length::MAX_CONTENT },
        SizeValue::Named(tok) => {
            let px = tok.px() * sign;
            quote! { #ms::Length::points(#px) }
        }
        SizeValue::Fraction(n, d) => {
            let pct = if *d != 0 {
                (f32::from(*n) / f32::from(*d)) * 100.0 * sign
            } else {
                0.0
            };
            quote! { #ms::Length::percent(#pct) }
        }
        SizeValue::Length(len) => {
            let val = len.value * sign;
            match len.unit {
                LengthUnit::Px | LengthUnit::Unitless => quote! { #ms::Length::points(#val) },
                LengthUnit::Percent => quote! { #ms::Length::percent(#val) },
                LengthUnit::Vw | LengthUnit::Svw | LengthUnit::Lvw | LengthUnit::Dvw => {
                    quote! { #ms::Length::vw(#val) }
                }
                LengthUnit::Vh => quote! { #ms::Length::vh(#val) },
                LengthUnit::Dvh => quote! { #ms::Length::dvh(#val) },
                LengthUnit::Svh => quote! { #ms::Length::svh(#val) },
                LengthUnit::Lvh => quote! { #ms::Length::lvh(#val) },
                LengthUnit::Vmin => quote! { #ms::Length::vmin(#val) },
                LengthUnit::Vmax => quote! { #ms::Length::vmax(#val) },
                LengthUnit::Cqw => quote! { #ms::Length::cqw(#val) },
                LengthUnit::Cqh => quote! { #ms::Length::cqh(#val) },
                LengthUnit::Cqi => quote! { #ms::Length::cqi(#val) },
                LengthUnit::Cqb => quote! { #ms::Length::cqb(#val) },
                _ => quote! { #ms::Length::points(#val) },
            }
        }
        _ => quote! { #ms::Length::AUTO },
    }
}

pub(super) fn const_stroke_px(w: StrokeWidth) -> f32 {
    match w {
        StrokeWidth::Px(v) => v,
        StrokeWidth::None | StrokeWidth::Hairline => 0.0,
        StrokeWidth::Length(len) => const_css_length_px(len),
    }
}

pub(super) fn const_radius_px(r: RadiusValue) -> f32 {
    match r {
        RadiusValue::None => 0.0,
        RadiusValue::Full => 9999.0,
        RadiusValue::Length(len) => const_css_length_px(len),
        _ => 0.0,
    }
}

pub(super) fn const_line_height_length(lh: LineHeightValue) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    match lh {
        LineHeightValue::None => quote! { #ms::Length::percent(100.0f32) },
        LineHeightValue::Tight => quote! { #ms::Length::percent(125.0f32) },
        LineHeightValue::Snug => quote! { #ms::Length::percent(137.5f32) },
        LineHeightValue::Normal => quote! { #ms::Length::percent(150.0f32) },
        LineHeightValue::Relaxed => quote! { #ms::Length::percent(162.5f32) },
        LineHeightValue::Loose => quote! { #ms::Length::percent(200.0f32) },
        LineHeightValue::Ratio(r) => {
            let pct = r * 100.0;
            quote! { #ms::Length::percent(#pct) }
        }
        LineHeightValue::Scale(step) => {
            let px = step * 4.0;
            quote! { #ms::Length::points(#px) }
        }
        LineHeightValue::Length(len) => {
            let px = const_css_length_px(len);
            quote! { #ms::Length::points(#px) }
        }
    }
}

pub(super) fn const_css_length_px(len: CssLength) -> f32 {
    match len.unit {
        LengthUnit::Px | LengthUnit::Unitless => len.value,
        LengthUnit::Rem | LengthUnit::Em => len.value * 16.0,
        LengthUnit::Ch => len.value * 8.0,
        _ => len.value,
    }
}
