//! Lowers Tailwind v4 `bg-conic*` and `from-*` / `via-*` / `to-*` stops into
//! `.conic_gradient(cx, cy, start_angle_rad, [GradientStop::new(...), ...])`.

use nativeview_style_syntax::{
    BgConicSpec, ColorSpec, GradientStopDecl, GradientStopSlot, ParsedClass, UtilityDecl,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::color_lower::lower_color;

#[derive(Default)]
struct StopAccumulator<'a> {
    from_color: Option<&'a ColorSpec>,
    from_pos: Option<f32>,
    via_color: Option<&'a ColorSpec>,
    via_pos: Option<f32>,
    to_color: Option<&'a ColorSpec>,
    to_pos: Option<f32>,
}

impl<'a> StopAccumulator<'a> {
    fn record(&mut self, slot: GradientStopSlot, decl: &'a GradientStopDecl) {
        match (slot, decl) {
            (GradientStopSlot::From, GradientStopDecl::Color(c)) => self.from_color = Some(c),
            (GradientStopSlot::From, GradientStopDecl::Position(p)) => self.from_pos = Some(*p),
            (GradientStopSlot::Via, GradientStopDecl::Color(c)) => self.via_color = Some(c),
            (GradientStopSlot::Via, GradientStopDecl::Position(p)) => self.via_pos = Some(*p),
            (GradientStopSlot::To, GradientStopDecl::Color(c)) => self.to_color = Some(c),
            (GradientStopSlot::To, GradientStopDecl::Position(p)) => self.to_pos = Some(*p),
        }
    }
}

/// Lowers any conic gradient (`bg-conic*` + `from-*` / `via-*` / `to-*`) present in `items`,
/// appending `.conic_gradient(...)` onto `target`.
pub(crate) fn lower_group_conic(
    target: TokenStream,
    items: &[&ParsedClass],
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let mut conic: Option<&BgConicSpec> = None;
    let mut acc = StopAccumulator::default();

    for cls in items {
        match &cls.utility {
            UtilityDecl::BgConic(spec) => conic = Some(spec),
            UtilityDecl::GradientStop { slot, value } => acc.record(*slot, value),
            _ => {}
        }
    }

    let Some(spec) = conic else {
        return Ok(target);
    };

    let ms = quote! { ::nativeview_style::__macro_support };
    let cx = spec.center_x;
    let cy = spec.center_y;
    // Left to the compiler: a literal like `0.785398` trips Clippy's `approx_constant` in the app.
    let start_deg = spec.start_angle_deg;
    let start_rad = quote! { ::core::primitive::f32::to_radians(#start_deg) };

    let stop_tokens: Vec<TokenStream> = if !spec.stops.is_empty() {
        let positions = resolve_stop_positions(&spec.stops);
        let mut out = Vec::with_capacity(spec.stops.len());
        for (stop, pos) in spec.stops.iter().zip(positions) {
            let col = lower_color(&stop.color, themed, span)?;
            out.push(quote! { #ms::GradientStop::new(#pos, #col) });
        }
        out
    } else {
        let transparent = quote! { #ms::ColorRgba::TRANSPARENT };
        let mut out = Vec::with_capacity(3);
        match (acc.from_color, acc.via_color, acc.to_color) {
            (None, None, None) => {
                out.push(quote! { #ms::GradientStop::new(0.0f32, #transparent) });
                out.push(quote! { #ms::GradientStop::new(1.0f32, #transparent) });
            }
            (from_c, via_c, to_c) => {
                let from_pos = acc.from_pos.unwrap_or(0.0);
                let to_pos = acc.to_pos.unwrap_or(1.0);
                let from_tok = match from_c {
                    Some(c) => lower_color(c, themed, span)?,
                    None => transparent.clone(),
                };
                out.push(quote! { #ms::GradientStop::new(#from_pos, #from_tok) });
                if let Some(vc) = via_c {
                    let via_pos = acc.via_pos.unwrap_or(0.5);
                    let via_tok = lower_color(vc, themed, span)?;
                    out.push(quote! { #ms::GradientStop::new(#via_pos, #via_tok) });
                }
                let to_tok = match to_c {
                    Some(c) => lower_color(c, themed, span)?,
                    None => transparent,
                };
                out.push(quote! { #ms::GradientStop::new(#to_pos, #to_tok) });
            }
        }
        out
    };

    Ok(quote! { #target.conic_gradient(#cx, #cy, #start_rad, [#(#stop_tokens),*]) })
}

fn resolve_stop_positions(stops: &[nativeview_style_syntax::ConicGradientStopSpec]) -> Vec<f32> {
    let n = stops.len();
    let mut pos: Vec<Option<f32>> = stops.iter().map(|s| s.position).collect();
    if n == 0 {
        return Vec::new();
    }
    if pos[0].is_none() {
        pos[0] = Some(0.0);
    }
    if n > 1 && pos[n - 1].is_none() {
        pos[n - 1] = Some(1.0);
    }
    // CSS Images 4 linear fill for omitted interior stop positions.
    let mut i = 0usize;
    while i < n {
        if pos[i].is_some() {
            i += 1;
            continue;
        }
        let start = i - 1;
        let mut end = i + 1;
        while end < n && pos[end].is_none() {
            end += 1;
        }
        let p0 = pos[start].unwrap_or(0.0);
        let p1 = pos[end].unwrap_or(1.0);
        let span = (end - start) as f32;
        for (k, slot) in pos[start + 1..end].iter_mut().enumerate() {
            *slot = Some(p0 + (p1 - p0) * ((k + 1) as f32 / span));
        }
        i = end + 1;
    }
    pos.into_iter().map(|p| p.unwrap_or(0.0).clamp(0.0, 1.0)).collect()
}
