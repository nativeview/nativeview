//! Native Skia GPU/CPU gradient shaders (`gradient::shaders::linear_gradient` / `radial_gradient`)
//!, reusing caller scratch buffers for zero per-frame allocations.

use std::sync::OnceLock;

use nativeview_abi::ColorRgba;
use nativeview_tables::paint::{
    normalize_stops_in_place, stops_are_normalized, BackgroundFill, GradientStop,
};
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::CornerCurve;
use nativeview_tables::wide_color::ColorSpace as NvColorSpace;
use skia_safe::gradient::{
    self, interpolation::InPremul, Colors as GradientColors, Gradient, Interpolation,
};
use skia_safe::{
    named_primaries, named_transfer_fn, Canvas, Color4f, ColorSpace, Paint, PaintStyle, Point,
    RRect, Rect, Shader, TileMode,
};

fn skia_color_space(space: NvColorSpace) -> &'static ColorSpace {
    static SPACES: OnceLock<[ColorSpace; 5]> = OnceLock::new();
    let table = SPACES.get_or_init(|| {
        let srgb = ColorSpace::new_srgb();
        [
            srgb.clone(),
            ColorSpace::new_cicp(
                named_primaries::CicpId::SMPTE_EG_432_1,
                named_transfer_fn::CicpId::SRGB,
            )
            .unwrap_or_else(|| srgb.clone()),
            ColorSpace::new_cicp(
                named_primaries::CicpId::Rec2020,
                named_transfer_fn::CicpId::Rec2020_10bit,
            )
            .unwrap_or_else(|| srgb.clone()),
            ColorSpace::new_srgb_linear(),
            ColorSpace::new_cicp(
                named_primaries::CicpId::SMPTE_EG_432_1,
                named_transfer_fn::CicpId::Linear,
            )
            .unwrap_or_else(ColorSpace::new_srgb_linear),
        ]
    });
    &table[space as usize]
}

use super::primitives::{rect_is_valid, safe_radius};
use super::renderer::to_skia_color;
use super::shapes::build_continuous_rrect_path;

/// Reusable scratch buffers for Skia gradient shader construction (zero per-frame heap churn).
#[derive(Debug, Default)]
pub(crate) struct GradientScratch {
    colors: Vec<Color4f>,
    positions: Vec<f32>,
    stops: Vec<GradientStop>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_rounded_rect_gradient_curved(
    canvas: &Canvas,
    rect: LayoutRect,
    radius: f32,
    fill: &BackgroundFill,
    paint: &mut Paint,
    scratch: &mut GradientScratch,
    curve: CornerCurve,
) {
    if !rect_is_valid(rect) {
        return;
    }
    let sk_rect = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    let r = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    let rrect = RRect::new_rect_xy(sk_rect, r, r);
    draw_background_fill_with(canvas, rect, fill, paint, scratch, |canvas, paint| {
        if curve == CornerCurve::Continuous && r > 0.01 {
            let path = build_continuous_rrect_path(rect, r);
            canvas.draw_path(&path, paint);
        } else {
            canvas.draw_rrect(rrect, paint);
        }
    });
}

/// Applies `fill` (solid, wide-color solid, linear, or radial gradient) to `paint` using
/// `scratch` for zero per-frame allocations and invokes `draw_shape` to rasterize the geometry.
pub(crate) fn draw_background_fill_with(
    canvas: &Canvas,
    rect: LayoutRect,
    fill: &BackgroundFill,
    paint: &mut Paint,
    scratch: &mut GradientScratch,
    draw_shape: impl FnOnce(&Canvas, &Paint),
) {
    if !rect_is_valid(rect) {
        return;
    }

    paint.set_anti_alias(true);
    paint.set_style(PaintStyle::Fill);
    paint.set_shader(None);

    match fill {
        BackgroundFill::Solid(c) => {
            if c.a > 0 {
                paint.set_color(to_skia_color(*c));
                draw_shape(canvas, paint);
            }
        }
        BackgroundFill::WideSolid(c) => {
            if c.r.is_finite()
                && c.g.is_finite()
                && c.b.is_finite()
                && c.a.is_finite()
                && c.a > 0.0
            {
                paint.set_color4f(
                    Color4f::new(c.r, c.g, c.b, c.a.clamp(0.0, 1.0)),
                    skia_color_space(c.space),
                );
                draw_shape(canvas, paint);
            }
        }
        BackgroundFill::Linear(lg) => {
            if lg.stops.is_empty() {
                return;
            }
            if lg.stops.len() == 1 {
                let c = lg.stops[0].color;
                if c.a > 0 {
                    paint.set_color(to_skia_color(c));
                    draw_shape(canvas, paint);
                }
                return;
            }
            let (p0, p1) = lg.endpoints(rect.x, rect.y, rect.width, rect.height);
            if let Some(shader) = build_linear_shader(p0, p1, &lg.stops, scratch) {
                paint.set_shader(shader);
                draw_shape(canvas, paint);
                paint.set_shader(None);
            }
        }
        BackgroundFill::Radial(rg) => {
            if rg.stops.is_empty() {
                return;
            }
            if rg.stops.len() == 1 {
                let c = rg.stops[0].color;
                if c.a > 0 {
                    paint.set_color(to_skia_color(c));
                    draw_shape(canvas, paint);
                }
                return;
            }
            let (cx, cy, rx, ry) = rg.geometry(rect.x, rect.y, rect.width, rect.height);
            if rx <= 1e-6 || ry <= 1e-6 {
                let c = rg.stops.last().map_or(ColorRgba::TRANSPARENT, |s| s.color);
                if c.a > 0 {
                    paint.set_color(to_skia_color(c));
                    draw_shape(canvas, paint);
                }
                return;
            }
            if let Some(shader) = build_radial_shader(cx, cy, rx, ry, &rg.stops, scratch) {
                paint.set_shader(shader);
                draw_shape(canvas, paint);
                paint.set_shader(None);
            }
        }
        BackgroundFill::Conic(cg) => {
            if cg.stops.is_empty() {
                return;
            }
            if cg.stops.len() == 1 {
                let c = cg.stops[0].color;
                if c.a > 0 {
                    paint.set_color(to_skia_color(c));
                    draw_shape(canvas, paint);
                }
                return;
            }
            let (cx, cy, start_rad) = cg.geometry(rect.x, rect.y, rect.width, rect.height);
            if let Some(shader) = build_conic_shader(cx, cy, start_rad, &cg.stops, scratch) {
                paint.set_shader(shader);
                draw_shape(canvas, paint);
                paint.set_shader(None);
            }
        }
    }
}

fn prepare_skia_stops(stops: &[GradientStop], scratch: &mut GradientScratch) {
    scratch.colors.clear();
    scratch.positions.clear();
    if stops_are_normalized(stops) {
        for s in stops {
            scratch.colors.push(Color4f::from(to_skia_color(s.color)));
            scratch.positions.push(s.offset.clamp(0.0, 1.0));
        }
    } else {
        scratch.stops.clear();
        scratch.stops.extend_from_slice(stops);
        normalize_stops_in_place(&mut scratch.stops);
        for s in &scratch.stops {
            scratch.colors.push(Color4f::from(to_skia_color(s.color)));
            scratch.positions.push(s.offset);
        }
    }
}

pub(super) fn build_linear_shader(
    p0: (f32, f32),
    p1: (f32, f32),
    stops: &[GradientStop],
    scratch: &mut GradientScratch,
) -> Option<Shader> {
    prepare_skia_stops(stops, scratch);
    let grad = Gradient::new(
        GradientColors::new(
            &scratch.colors,
            Some(&scratch.positions),
            TileMode::Clamp,
            None,
        ),
        Interpolation {
            in_premul: InPremul::Yes,
            ..Default::default()
        },
    );
    gradient::shaders::linear_gradient(
        (Point::new(p0.0, p0.1), Point::new(p1.0, p1.1)),
        &grad,
        None,
    )
}

pub(super) fn build_radial_shader(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    stops: &[GradientStop],
    scratch: &mut GradientScratch,
) -> Option<Shader> {
    prepare_skia_stops(stops, scratch);
    let grad = Gradient::new(
        GradientColors::new(
            &scratch.colors,
            Some(&scratch.positions),
            TileMode::Clamp,
            None,
        ),
        Interpolation {
            in_premul: InPremul::Yes,
            ..Default::default()
        },
    );
    let r = rx.max(ry);
    let local_matrix = if (rx - ry).abs() > 1e-4 && r > 0.0 {
        let mut m = skia_safe::Matrix::new_identity();
        m.pre_translate((cx, cy));
        m.pre_scale((rx / r, ry / r), None);
        m.pre_translate((-cx, -cy));
        Some(m)
    } else {
        None
    };
    gradient::shaders::radial_gradient((Point::new(cx, cy), r), &grad, local_matrix.as_ref())
}

pub(super) fn build_conic_shader(
    cx: f32,
    cy: f32,
    start_angle_rad: f32,
    stops: &[GradientStop],
    scratch: &mut GradientScratch,
) -> Option<Shader> {
    prepare_skia_stops(stops, scratch);
    let grad = Gradient::new(
        GradientColors::new(
            &scratch.colors,
            Some(&scratch.positions),
            TileMode::Clamp,
            None,
        ),
        Interpolation {
            in_premul: InPremul::Yes,
            ..Default::default()
        },
    );
    // Skia sweep 0° points right (3 o'clock), CSS conic 0° points up (12 o'clock), both clockwise.
    let rot_deg = start_angle_rad.to_degrees() - 90.0;
    let local_matrix = if rot_deg.abs() > 1e-4 {
        Some(skia_safe::Matrix::rotate_deg_pivot(rot_deg, (cx, cy)))
    } else {
        None
    };
    gradient::shaders::sweep_gradient(
        Point::new(cx, cy),
        (0.0, 360.0),
        &grad,
        local_matrix.as_ref(),
    )
}

#[cfg(test)]
mod wide_color_tests {
    use super::*;
    use nativeview_tables::wide_color::{f16_to_f32, WideColor};
    use skia_safe::{surfaces, AlphaType, ColorType, ImageInfo};

    #[test]
    fn wide_solid_preserves_display_p3_and_hdr_overdrive_in_rgba16f_surface() {
        let info = ImageInfo::new(
            (8, 8),
            ColorType::RGBAF16,
            AlphaType::Premul,
            ColorSpace::new_srgb_linear(),
        );
        let mut surface = surfaces::raster(&info, None, None).expect("RGBA16F surface");
        let mut paint = Paint::default();
        let mut scratch = GradientScratch::default();

        let rect = LayoutRect { x: 0.0, y: 0.0, width: 8.0, height: 8.0 };

        // 1. Display P3 pure red (1, 0, 0) in Linear sRGB extends past sRGB gamut (r > 1.0, g < 0.0).
        let p3_red = BackgroundFill::wide_solid(WideColor::display_p3(1.0, 0.0, 0.0));
        draw_rounded_rect_gradient_curved(
            surface.canvas(),
            rect,
            0.0,
            &p3_red,
            &mut paint,
            &mut scratch,
            CornerCurve::Circular,
        );
        let mut buf = [0u8; 8 * 8 * 8];
        assert!(surface.read_pixels(&info, &mut buf, 8 * 8, (0, 0)));
        let read_px = |b: &[u8]| -> [f32; 4] {
            let off = (4 * 8 + 4) * 8;
            [
                f16_to_f32(u16::from_le_bytes([b[off], b[off + 1]])),
                f16_to_f32(u16::from_le_bytes([b[off + 2], b[off + 3]])),
                f16_to_f32(u16::from_le_bytes([b[off + 4], b[off + 5]])),
                f16_to_f32(u16::from_le_bytes([b[off + 6], b[off + 7]])),
            ]
        };
        let p3_px = read_px(&buf);
        assert!(
            p3_px[0] > 1.15 && p3_px[1] < -0.02 && (p3_px[3] - 1.0).abs() < 1e-2,
            "Display P3 red must preserve out-of-sRGB linear primaries in RGBA16F: {p3_px:?}"
        );

        // 2. HDR highlight (2.5, 1.5, 0.5) in Linear sRGB must preserve > 1.0 luminance without clipping.
        let hdr = BackgroundFill::wide_solid(WideColor::hdr_linear_srgb(2.5, 1.5, 0.5, 1.0));
        draw_rounded_rect_gradient_curved(
            surface.canvas(),
            rect,
            0.0,
            &hdr,
            &mut paint,
            &mut scratch,
            CornerCurve::Circular,
        );
        assert!(surface.read_pixels(&info, &mut buf, 8 * 8, (0, 0)));
        let hdr_px = read_px(&buf);
        assert!(
            (hdr_px[0] - 2.5).abs() < 0.05 && (hdr_px[1] - 1.5).abs() < 0.05 && (hdr_px[2] - 0.5).abs() < 0.05,
            "HDR highlight must preserve >1.0 linear values in RGBA16F: {hdr_px:?}"
        );
    }
}
