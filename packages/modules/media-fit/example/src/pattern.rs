//! Calibration test pattern [`DrawList`] builders for the live clipped viewport and source crop
//! mini-map across Skia desktop and Web Canvas2D.

use core::f32::consts::TAU;

use nativeview_abi::ColorRgba;
use nativeview_canvas::{DrawList, DrawListRecorder};

use crate::state::{FitEvaluation, STAGE_WELL_BG};

const STAGE_CHECKER_ALT: ColorRgba = ColorRgba::rgb(21, 31, 54);

const QUAD_TL_BG: ColorRgba = ColorRgba::rgb(136, 19, 55);
const QUAD_TR_BG: ColorRgba = ColorRgba::rgb(12, 74, 110);
const QUAD_BL_BG: ColorRgba = ColorRgba::rgb(6, 78, 59);
const QUAD_BR_BG: ColorRgba = ColorRgba::rgb(120, 53, 15);

const MARKER_TL: ColorRgba = ColorRgba::rgb(251, 113, 133);
const MARKER_TR: ColorRgba = ColorRgba::rgb(56, 189, 248);
const MARKER_BL: ColorRgba = ColorRgba::rgb(52, 211, 153);
const MARKER_BR: ColorRgba = ColorRgba::rgb(251, 191, 36);

const GRID_LINE: ColorRgba = ColorRgba::rgba(255, 255, 255, 58);
const DIAG_LINE: ColorRgba = ColorRgba::rgba(255, 255, 255, 76);
const RING_OUTER: ColorRgba = ColorRgba::rgb(248, 250, 252);
const RING_INNER: ColorRgba = ColorRgba::rgb(56, 189, 248);
const SOURCE_BORDER: ColorRgba = ColorRgba::rgba(248, 250, 252, 220);
const FOCAL_RING: ColorRgba = ColorRgba::rgb(244, 114, 182);
const FOCAL_CROSS: ColorRgba = ColorRgba::rgb(255, 255, 255);
const DIM_MASK: ColorRgba = ColorRgba::rgba(9, 14, 26, 162);

/// Paints the four-quadrant calibration pattern mapped through `src -> dst` onto `rec`.
#[allow(clippy::too_many_arguments)]
fn paint_test_pattern(
    rec: &mut DrawListRecorder,
    nat_w: f32,
    nat_h: f32,
    src_x: f32,
    src_y: f32,
    scale_x: f32,
    scale_y: f32,
    dst_x: f32,
    dst_y: f32,
    anchor: (f32, f32),
) {
    let map_x = |sx: f32| dst_x + (sx - src_x) * scale_x;
    let map_y = |sy: f32| dst_y + (sy - src_y) * scale_y;

    let half_w = nat_w * 0.5;
    let half_h = nat_h * 0.5;

    // 4 quadrant fills (distinct hues so Cover/None anchor shifts produce dramatic pixel changes).
    rec.fill_rect(map_x(0.0), map_y(0.0), half_w * scale_x, half_h * scale_y, QUAD_TL_BG);
    rec.fill_rect(map_x(half_w), map_y(0.0), half_w * scale_x, half_h * scale_y, QUAD_TR_BG);
    rec.fill_rect(map_x(0.0), map_y(half_h), half_w * scale_x, half_h * scale_y, QUAD_BL_BG);
    rec.fill_rect(map_x(half_w), map_y(half_h), half_w * scale_x, half_h * scale_y, QUAD_BR_BG);

    // 8x6 coordinate grid in source space.
    for col in 1..8 {
        let sx = nat_w * (col as f32 / 8.0);
        rec.stroke_line(map_x(sx), map_y(0.0), map_x(sx), map_y(nat_h), 1.0, GRID_LINE);
    }
    for row in 1..6 {
        let sy = nat_h * (row as f32 / 6.0);
        rec.stroke_line(map_x(0.0), map_y(sy), map_x(nat_w), map_y(sy), 1.0, GRID_LINE);
    }

    // Diagonal guides.
    rec.stroke_line(map_x(0.0), map_y(0.0), map_x(nat_w), map_y(nat_h), 1.25, DIAG_LINE);
    rec.stroke_line(map_x(nat_w), map_y(0.0), map_x(0.0), map_y(nat_h), 1.25, DIAG_LINE);

    // Aspect-sensitive concentric circles in source coordinates (stretch into ellipses under Fill).
    let radius = nat_w.min(nat_h) * 0.28;
    let mut outer_pts = [(0.0f32, 0.0f32); 37];
    let mut inner_pts = [(0.0f32, 0.0f32); 37];
    for i in 0..37 {
        let theta = TAU * (i as f32 / 36.0);
        let (sin_t, cos_t) = theta.sin_cos();
        outer_pts[i] = (map_x(half_w + radius * cos_t), map_y(half_h + radius * sin_t));
        inner_pts[i] = (
            map_x(half_w + radius * 0.45 * cos_t),
            map_y(half_h + radius * 0.45 * sin_t),
        );
    }
    rec.stroke_polyline(&outer_pts, 2.0, RING_OUTER);
    rec.stroke_polyline(&inner_pts, 1.5, RING_INNER);

    // Four high-contrast corner pads so cropping vs full framing is unmistakable.
    let pad = (nat_w.min(nat_h) * 0.16).max(12.0);
    let pad_w = pad * scale_x;
    let pad_h = pad * scale_y;
    let inset = pad * 0.25;
    for (cx, cy, color) in [
        (inset, inset, MARKER_TL),
        (nat_w - pad - inset, inset, MARKER_TR),
        (inset, nat_h - pad - inset, MARKER_BL),
        (nat_w - pad - inset, nat_h - pad - inset, MARKER_BR),
    ] {
        rec.fill_rect(map_x(cx), map_y(cy), pad_w, pad_h, color);
    }

    // Source perimeter outline.
    let (x0, y0, x1, y1) = (map_x(0.0), map_y(0.0), map_x(nat_w), map_y(nat_h));
    rec.stroke_polyline(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)], 1.5, SOURCE_BORDER);

    // Focal-point crosshair at `(ax * nat_w, ay * nat_h)`.
    let fx = map_x(anchor.0 * nat_w);
    let fy = map_y(anchor.1 * nat_h);
    rec.fill_circle(fx, fy, 6.0, FOCAL_RING);
    rec.stroke_line(fx - 14.0, fy, fx + 14.0, fy, 2.0, FOCAL_CROSS);
    rec.stroke_line(fx, fy - 14.0, fx, fy + 14.0, 2.0, FOCAL_CROSS);
}

/// Builds the live clipped viewport [`DrawList`] rendering checkerboard letterbox margins plus
/// the exact `src_rect -> dst_rect` mapped calibration pattern.
#[must_use]
pub fn build_viewport_draw_list(eval: &FitEvaluation) -> DrawList {
    DrawList::record(|rec| {
        rec.clear(STAGE_WELL_BG);

        let tile = 16.0f32;
        let cols = (eval.container_w / tile).ceil() as u32;
        let rows = (eval.container_h / tile).ceil() as u32;
        for row in 0..rows {
            for col in 0..cols {
                if (row + col) % 2 == 1 {
                    rec.fill_rect(
                        col as f32 * tile,
                        row as f32 * tile,
                        tile,
                        tile,
                        STAGE_CHECKER_ALT,
                    );
                }
            }
        }

        let p = eval.placement;
        rec.clip_rect(p.dst_x, p.dst_y, p.dst_w, p.dst_h);
        paint_test_pattern(
            rec,
            eval.nat_w as f32,
            eval.nat_h as f32,
            p.src_x,
            p.src_y,
            eval.scale_x,
            eval.scale_y,
            p.dst_x,
            p.dst_y,
            eval.params.anchor.normalized(),
        );
        rec.restore_clip();
    })
}

/// Builds the source-frame mini-map [`DrawList`] showing the uncropped source pattern with any
/// cropped-out regions dimmed around `src_rect`.
#[must_use]
pub fn build_source_map_draw_list(eval: &FitEvaluation) -> DrawList {
    let m = eval.source_map;
    let sx = m.map_w / eval.nat_w as f32;
    let sy = m.map_h / eval.nat_h as f32;
    DrawList::record(|rec| {
        rec.clear(STAGE_WELL_BG);
        paint_test_pattern(
            rec,
            eval.nat_w as f32,
            eval.nat_h as f32,
            0.0,
            0.0,
            sx,
            sy,
            0.0,
            0.0,
            eval.params.anchor.normalized(),
        );

        if m.crop_y > 0.5 {
            rec.fill_rect(0.0, 0.0, m.map_w, m.crop_y, DIM_MASK);
        }
        let bottom_y = m.crop_y + m.crop_h;
        if m.map_h - bottom_y > 0.5 {
            rec.fill_rect(0.0, bottom_y, m.map_w, m.map_h - bottom_y, DIM_MASK);
        }
        if m.crop_x > 0.5 {
            rec.fill_rect(0.0, m.crop_y, m.crop_x, m.crop_h, DIM_MASK);
        }
        let right_x = m.crop_x + m.crop_w;
        if m.map_w - right_x > 0.5 {
            rec.fill_rect(right_x, m.crop_y, m.map_w - right_x, m.crop_h, DIM_MASK);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::FitParams;

    #[test]
    fn draw_lists_encode_non_empty_ops() {
        let eval = FitEvaluation::evaluate(FitParams::default());
        assert!(build_viewport_draw_list(&eval).op_count() > 10);
        assert!(build_source_map_draw_list(&eval).op_count() > 10);
    }
}
