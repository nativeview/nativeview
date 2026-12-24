//! Lowers Tailwind v4 `mix-blend-*` and `mask-*` (`mask-none`, `mask-alpha`, `mask-luminance`,
//! directional linear fades `mask-{t,b,l,r,x,y}-{from,to}-*`, `mask-linear-*`, `mask-radial*`,
//! `mask-conic*`, and `mask-[url(...)]`) into `TypedStyle` / `PendingStylePatch` calls.

use nativeview_style_syntax::{
    BlendModeKind, ColorSpec, MaskEdge, MaskModeKind, MaskStopBound, MaskStopValue, ParsedClass,
    UtilityDecl,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::color_lower::lower_color;

/// Emits `::nativeview_style::__macro_support::BlendMode::<Variant>` tokens for `mode`.
pub(crate) fn blend_mode_tokens(mode: BlendModeKind) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    match mode {
        BlendModeKind::Normal => quote! { #ms::BlendMode::Normal },
        BlendModeKind::Multiply => quote! { #ms::BlendMode::Multiply },
        BlendModeKind::Screen => quote! { #ms::BlendMode::Screen },
        BlendModeKind::Overlay => quote! { #ms::BlendMode::Overlay },
        BlendModeKind::Darken => quote! { #ms::BlendMode::Darken },
        BlendModeKind::Lighten => quote! { #ms::BlendMode::Lighten },
        BlendModeKind::ColorDodge => quote! { #ms::BlendMode::ColorDodge },
        BlendModeKind::ColorBurn => quote! { #ms::BlendMode::ColorBurn },
        BlendModeKind::HardLight => quote! { #ms::BlendMode::HardLight },
        BlendModeKind::SoftLight => quote! { #ms::BlendMode::SoftLight },
        BlendModeKind::Difference => quote! { #ms::BlendMode::Difference },
        BlendModeKind::Exclusion => quote! { #ms::BlendMode::Exclusion },
        BlendModeKind::Hue => quote! { #ms::BlendMode::Hue },
        BlendModeKind::Saturation => quote! { #ms::BlendMode::Saturation },
        BlendModeKind::Color => quote! { #ms::BlendMode::Color },
        BlendModeKind::Luminosity => quote! { #ms::BlendMode::Luminosity },
        BlendModeKind::PlusLighter => quote! { #ms::BlendMode::PlusLighter },
    }
}

#[derive(Default)]
struct MaskStopPair<'a> {
    from_pos: Option<f32>,
    to_pos: Option<f32>,
    from_color: Option<&'a ColorSpec>,
    to_color: Option<&'a ColorSpec>,
}

impl<'a> MaskStopPair<'a> {
    fn record(&mut self, bound: MaskStopBound, value: &'a MaskStopValue) {
        match (bound, value) {
            (MaskStopBound::From, MaskStopValue::Position(p)) => self.from_pos = Some(*p),
            (MaskStopBound::To, MaskStopValue::Position(p)) => self.to_pos = Some(*p),
            (MaskStopBound::From, MaskStopValue::Color(c)) => self.from_color = Some(c),
            (MaskStopBound::To, MaskStopValue::Color(c)) => self.to_color = Some(c),
        }
    }
}

#[derive(Clone, Copy)]
enum ActiveMaskKind {
    None,
    Url,
    Edge(MaskEdge),
}

/// Lowers any `mask-*` declarations in `items` into `.mask_image(...)` or `.mask_none()` on
/// `target`. When `is_conditional` is `true`, a standalone `mask-alpha` or `mask-luminance`
/// without a mask source in the same variant group emits a compile-time error instead of being
/// silently ignored.
pub(crate) fn lower_group_mask(
    target: TokenStream,
    items: &[&ParsedClass],
    themed: bool,
    is_conditional: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let mut mode = MaskModeKind::Alpha;
    let mut mode_explicit = false;
    let mut active: Option<ActiveMaskKind> = None;
    let mut url: Option<&str> = None;
    let mut linear_angle_deg: f32 = 180.0;
    let mut conic_angle_deg: f32 = 0.0;
    let mut radial_cx: f32 = 0.5;
    let mut radial_cy: f32 = 0.5;
    let mut radial_rx: f32 = 1.0;
    let mut radial_ry: f32 = 1.0;
    let mut stops = MaskStopPair::default();

    for cls in items {
        match &cls.utility {
            UtilityDecl::MaskNone => {
                active = Some(ActiveMaskKind::None);
            }
            UtilityDecl::MaskMode(m) => {
                mode = *m;
                mode_explicit = true;
            }
            UtilityDecl::MaskUrl(u) => {
                url = Some(u.as_str());
                active = Some(ActiveMaskKind::Url);
            }
            UtilityDecl::MaskLinearAngle(deg) => {
                linear_angle_deg = *deg;
                active = Some(ActiveMaskKind::Edge(MaskEdge::Linear));
            }
            UtilityDecl::MaskRadial { rx, ry } => {
                radial_rx = *rx;
                radial_ry = *ry;
                active = Some(ActiveMaskKind::Edge(MaskEdge::Radial));
            }
            UtilityDecl::MaskRadialAt { cx, cy } => {
                radial_cx = *cx;
                radial_cy = *cy;
                if active.is_none() {
                    active = Some(ActiveMaskKind::Edge(MaskEdge::Radial));
                }
            }
            UtilityDecl::MaskConicAngle(deg) => {
                conic_angle_deg = *deg;
                active = Some(ActiveMaskKind::Edge(MaskEdge::Conic));
            }
            UtilityDecl::MaskEdgeStop { edge, bound, value } => {
                stops.record(*bound, value);
                active = Some(ActiveMaskKind::Edge(*edge));
            }
            _ => {}
        }
    }

    let Some(kind) = active else {
        if is_conditional && mode_explicit {
            return Err(syn::Error::new(
                span,
                "`mask-alpha` / `mask-luminance` in a conditional variant requires a mask source (e.g. `hover:mask-b-from-50%`) in the same variant",
            ));
        }
        return Ok(target);
    };

    let ms = quote! { ::nativeview_style::__macro_support };
    let mode_tok = match mode {
        MaskModeKind::Alpha => quote! { #ms::MaskMode::Alpha },
        MaskModeKind::Luminance => quote! { #ms::MaskMode::Luminance },
    };

    match kind {
        ActiveMaskKind::None => Ok(quote! { #target.mask_none() }),
        ActiveMaskKind::Url => {
            let uri = url.unwrap_or("");
            Ok(quote! { #target.mask_image(#ms::MaskImage::image(#uri).with_mode(#mode_tok)) })
        }
        ActiveMaskKind::Edge(edge) => {
            let from_col = match stops.from_color {
                Some(c) => lower_color(c, themed, span)?,
                None => quote! { #ms::ColorRgba::WHITE },
            };
            let to_col = match stops.to_color {
                Some(c) => lower_color(c, themed, span)?,
                None => quote! { #ms::ColorRgba::TRANSPARENT },
            };
            let from_pos = stops.from_pos.unwrap_or(0.0).clamp(0.0, 1.0);
            let to_pos = stops.to_pos.unwrap_or(1.0).clamp(from_pos, 1.0);

            let mask_expr = match edge {
                MaskEdge::Top
                | MaskEdge::Bottom
                | MaskEdge::Left
                | MaskEdge::Right
                | MaskEdge::Linear => {
                    let angle = match edge {
                        MaskEdge::Top => 0.0f32,
                        MaskEdge::Right => 90.0f32,
                        MaskEdge::Bottom => 180.0f32,
                        MaskEdge::Left => 270.0f32,
                        MaskEdge::Linear => linear_angle_deg,
                        _ => 180.0f32,
                    };
                    quote! {
                        #ms::MaskImage::linear(#angle, [
                            #ms::GradientStop::new(#from_pos, #from_col),
                            #ms::GradientStop::new(#to_pos, #to_col),
                        ]).with_mode(#mode_tok)
                    }
                }
                MaskEdge::X | MaskEdge::Y => {
                    let angle = if edge == MaskEdge::X { 90.0f32 } else { 180.0f32 };
                    let raw_from = stops.from_pos.unwrap_or(0.8).clamp(0.0, 1.0);
                    let raw_to = stops.to_pos.unwrap_or(1.0).clamp(raw_from, 1.0);
                    let left_outer = (1.0 - raw_to).clamp(0.0, 0.5);
                    let left_inner = (1.0 - raw_from).clamp(left_outer, 0.5);
                    let right_inner = raw_from.clamp(0.5, 1.0);
                    let right_outer = raw_to.clamp(right_inner, 1.0);
                    quote! {
                        #ms::MaskImage::linear(#angle, [
                            #ms::GradientStop::new(#left_outer, #to_col),
                            #ms::GradientStop::new(#left_inner, #from_col),
                            #ms::GradientStop::new(#right_inner, #from_col),
                            #ms::GradientStop::new(#right_outer, #to_col),
                        ]).with_mode(#mode_tok)
                    }
                }
                MaskEdge::Radial => {
                    quote! {
                        #ms::MaskImage::radial(#radial_cx, #radial_cy, #radial_rx, #radial_ry, [
                            #ms::GradientStop::new(#from_pos, #from_col),
                            #ms::GradientStop::new(#to_pos, #to_col),
                        ]).with_mode(#mode_tok)
                    }
                }
                MaskEdge::Conic => {
                    let start_rad = quote! { ::core::primitive::f32::to_radians(#conic_angle_deg) };
                    quote! {
                        #ms::MaskImage::conic(0.5f32, 0.5f32, #start_rad, [
                            #ms::GradientStop::new(#from_pos, #from_col),
                            #ms::GradientStop::new(#to_pos, #to_col),
                        ]).with_mode(#mode_tok)
                    }
                }
            };
            Ok(quote! { #target.mask_image(#mask_expr) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::compile_tw_str;
    use proc_macro2::Span;

    #[test]
    fn conditional_standalone_mask_mode_is_compile_error() {
        let err = compile_tw_str("hover:mask-luminance", Span::call_site())
            .expect_err("standalone hover:mask-luminance must error");
        assert!(err.to_string().contains("requires a mask source"), "err={err}");

        let err_alpha = compile_tw_str("focus:mask-alpha", Span::call_site())
            .expect_err("standalone focus:mask-alpha must error");
        assert!(err_alpha.to_string().contains("requires a mask source"), "err={err_alpha}");

        assert!(
            compile_tw_str("hover:mask-luminance hover:mask-b-from-50%", Span::call_site()).is_ok(),
            "hover:mask-luminance paired with mask source must compile"
        );
    }
}
