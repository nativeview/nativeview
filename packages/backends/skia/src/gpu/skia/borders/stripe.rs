//! Flat-clipped isolated solid borders (`BorderCornerJoin::FlatClip`) and padding-box clipped
//! accent [`nativeview_tables::tables::ResolvedEdgeStripe`] rendering for Skia GPU/CPU canvases.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::{BoxShape, CornerKind};
use nativeview_tables::tables::{CornerCurve, ResolvedBoxBorders};
use skia_safe::{Canvas, ClipOp, Paint, Path, PathBuilder, PathFillType, Point, RRect, Rect, Vector};

use super::build_rrect_path;
use super::super::primitives::{rect_is_valid, safe_radius};
use super::super::renderer::to_skia_color;
use super::super::shapes::{build_box_shape_path, build_continuous_rrect_path};

/// Builds the outer path, `EvenOdd` band path, whether `outer` must clip the band (when the inner
/// contour could protrude outside `outer`), and whether `inner` is an exact per-side inset.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_per_side_band_paths(
    rect: LayoutRect,
    radius: f32,
    widths: [f32; 4],
    shape: Option<&BoxShape>,
    outer_path: Option<&Path>,
    ob: LayoutRect,
    curve: CornerCurve,
) -> (Path, Path, bool, bool) {
    let [wt, wr, wb, wl] = widths;
    let outer = match outer_path {
        Some(p) => p.clone(),
        None => build_rrect_path(rect, radius, curve),
    };
    let iw = (ob.width - wl - wr).max(0.0);
    let ih = (ob.height - wt - wb).max(0.0);
    if iw <= 0.0 || ih <= 0.0 {
        let mut pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
        pb.add_path(&outer, None);
        return (outer, pb.detach(), false, true);
    }
    let pad_rect = LayoutRect { x: ob.x + wl, y: ob.y + wt, width: iw, height: ih };
    let uniform_w = wt == wr && wt == wb && wt == wl;
    let r_clamped = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    let (inner, protrudes, exact_inner) = if let Some(sh) = shape {
        if uniform_w {
            (build_box_shape_path(rect, sh, wt), false, true)
        } else if let Some(outer_radii) = round_shape_outer_radii(sh, ob) {
            let (rr, shrunk) = inner_elliptical_rrect_checked(pad_rect, outer_radii, widths);
            let mut pb = PathBuilder::new();
            pb.add_rrect(rr, None, None);
            let continuous_shape = matches!(
                sh,
                BoxShape::Rect { corners } | BoxShape::Inset { corners, .. }
                    if corners.iter().any(|c| matches!(c.kind.canonical(), CornerKind::Squircle | CornerKind::Smooth(_)))
            );
            (pb.detach(), shrunk || continuous_shape, true)
        } else {
            (build_box_shape_path(rect, sh, wt.max(wr).max(wb).max(wl)), false, false)
        }
    } else if uniform_w && curve == CornerCurve::Continuous {
        (build_rrect_path(pad_rect, (r_clamped - wt).max(0.0), curve), false, true)
    } else {
        let (rr, shrunk) = inner_elliptical_rrect_checked(pad_rect, [(r_clamped, r_clamped); 4], widths);
        let mut pb = PathBuilder::new();
        pb.add_rrect(rr, None, None);
        (pb.detach(), shrunk || (curve == CornerCurve::Continuous && !uniform_w), true)
    };
    let mut ring_pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
    if protrudes {
        ring_pb.add_rect(
            Rect::from_xywh(ob.x - 1.0, ob.y - 1.0, ob.width + 2.0, ob.height + 2.0),
            None,
            None,
        );
    } else {
        ring_pb.add_path(&outer, None);
    }
    ring_pb.add_path(&inner, None);
    (outer, ring_pb.detach(), protrudes, exact_inner)
}

/// Builds a mitered clipping wedge for side `side_idx` (`0=Top, 1=Right, 2=Bottom, 3=Left`).
pub(super) fn side_wedge_path(rect: LayoutRect, widths: [f32; 4], corner_ext: f32, side_idx: usize) -> Path {
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.width;
    let y1 = rect.y + rect.height;
    let [wt, wr, wb, wl] = widths;
    let sx = if wl + wr > rect.width && wl + wr > 0.0 {
        rect.width / (wl + wr)
    } else {
        1.0
    };
    let sy = if wt + wb > rect.height && wt + wb > 0.0 {
        rect.height / (wt + wb)
    } else {
        1.0
    };

    let corner_pt = |wx: f32, wy: f32| -> (f32, f32) {
        let dx = wx * sx;
        let dy = wy * sy;
        if corner_ext <= 0.0 {
            return (dx, dy);
        }
        if dx == 0.0 && dy == 0.0 {
            return (0.0, 0.0);
        }
        if dx == 0.0 {
            return (0.0, dy.max(corner_ext).min(rect.height));
        }
        if dy == 0.0 {
            return (dx.max(corner_ext).min(rect.width), 0.0);
        }
        let max_d = dx.max(dy);
        let scale = (corner_ext / max_d).max(1.0);
        ((dx * scale).min(rect.width * 0.5), (dy * scale).min(rect.height * 0.5))
    };

    let (tl_x, tl_y) = corner_pt(wl, wt);
    let (tr_x, tr_y) = corner_pt(wr, wt);
    let (br_x, br_y) = corner_pt(wr, wb);
    let (bl_x, bl_y) = corner_pt(wl, wb);

    let pts = match side_idx {
        0 => [
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1 - tr_x, y0 + tr_y),
            Point::new(x0 + tl_x, y0 + tl_y),
        ],
        1 => [
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x1 - br_x, y1 - br_y),
            Point::new(x1 - tr_x, y0 + tr_y),
        ],
        2 => [
            Point::new(x1, y1),
            Point::new(x0, y1),
            Point::new(x0 + bl_x, y1 - bl_y),
            Point::new(x1 - br_x, y1 - br_y),
        ],
        _ => [
            Point::new(x0, y1),
            Point::new(x0, y0),
            Point::new(x0 + tl_x, y0 + tl_y),
            Point::new(x0 + bl_x, y1 - bl_y),
        ],
    };

    let mut pb = PathBuilder::new();
    pb.move_to(pts[0]);
    pb.line_to(pts[1]);
    pb.line_to(pts[2]);
    pb.line_to(pts[3]);
    pb.close();
    pb.detach()
}

/// Returns tight finite non-empty bounds of `path`, falling back to `fallback`.
#[inline]
pub(super) fn path_tight_bounds(path: &Path, fallback: LayoutRect) -> LayoutRect {
    let r = path.compute_tight_bounds();
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if r.left.is_finite() && r.top.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
        LayoutRect { x: r.left, y: r.top, width: w, height: h }
    } else {
        fallback
    }
}

/// Computes the flush axis-aligned strip rectangle anchored to `b` for physical side `side`
/// (`0=Top, 1=Right, 2=Bottom, 3=Left`) and thickness `width`.
///
/// When `bleed_outer` is `true` (drawn inside an outer or padding-box clip), outer edges expand by
/// `1.0` px (and the far edge too when `width` spans the full box) so only the clip contour
/// antialiases outer boundaries while the inner cut edge remains exact.
#[inline]
pub(super) fn edge_strip_rect(
    b: LayoutRect,
    side: usize,
    width: f32,
    bleed_outer: bool,
) -> Rect {
    let w = safe_radius(width);
    let pad = if bleed_outer { 1.0 } else { 0.0 };
    match side {
        0 => {
            let t = w.min(b.height);
            let far = if w >= b.height { pad } else { 0.0 };
            Rect::from_xywh(b.x - pad, b.y - pad, b.width + 2.0 * pad, t + pad + far)
        }
        1 => {
            let t = w.min(b.width);
            let far = if w >= b.width { pad } else { 0.0 };
            Rect::from_xywh(b.x + b.width - t - far, b.y - pad, t + pad + far, b.height + 2.0 * pad)
        }
        2 => {
            let t = w.min(b.height);
            let far = if w >= b.height { pad } else { 0.0 };
            Rect::from_xywh(b.x - pad, b.y + b.height - t - far, b.width + 2.0 * pad, t + pad + far)
        }
        _ => {
            let t = w.min(b.width);
            let far = if w >= b.width { pad } else { 0.0 };
            Rect::from_xywh(b.x - pad, b.y - pad, t + pad + far, b.height + 2.0 * pad)
        }
    }
}

/// Returns fitted CSS Backgrounds 3 §5.5 outer corner radii `[(rx, ry); 4]` for round-corner
/// `BoxShape`s (`Rect`, `Inset`, `Capsule`, `Circle`, `Ellipse`), or `None` for non-round shapes.
pub(super) fn round_shape_outer_radii(sh: &BoxShape, ob: LayoutRect) -> Option<[(f32, f32); 4]> {
    let min_dim = ob.width.min(ob.height);
    let raw = match sh {
        BoxShape::Capsule => [(min_dim * 0.5, min_dim * 0.5); 4],
        BoxShape::Circle { .. } | BoxShape::Ellipse { .. } => {
            [(ob.width * 0.5, ob.height * 0.5); 4]
        }
        BoxShape::Rect { corners } | BoxShape::Inset { corners, .. } => {
            let mut out = [(0.0f32, 0.0f32); 4];
            for i in 0..4 {
                let r = safe_radius(corners[i].radius.resolve(min_dim));
                if r > 0.0
                    && !matches!(
                        corners[i].kind.canonical(),
                        CornerKind::Round | CornerKind::Squircle | CornerKind::Smooth(_)
                    )
                {
                    return None;
                }
                out[i] = (r, r);
            }
            out
        }
        _ => return None,
    };
    let fit = [
        (raw[0].0 + raw[1].0, ob.width),
        (raw[1].1 + raw[2].1, ob.height),
        (raw[2].0 + raw[3].0, ob.width),
        (raw[3].1 + raw[0].1, ob.height),
    ]
    .into_iter()
    .fold(1.0f32, |f, (sum, len)| {
        if sum > len && sum > 0.0 { f.min(len / sum) } else { f }
    });
    Some(raw.map(|(rx, ry)| (rx * fit, ry * fit)))
}

/// Builds the CSS Backgrounds 3 §5.3 elliptical inner padding-box [`RRect`] from outer corner
/// radii and `[top, right, bottom, left]` border widths, also reporting whether §5.5 shrunk
/// overlapping inner corners (which may protrude past the outer contour).
#[inline]
pub(super) fn inner_elliptical_rrect_checked(
    pad_rect: LayoutRect,
    outer_radii: [(f32, f32); 4],
    [wt, wr, wb, wl]: [f32; 4],
) -> (RRect, bool) {
    let inset_corner = |(rx, ry): (f32, f32), wx: f32, wy: f32| {
        let nx = rx - wx;
        let ny = ry - wy;
        if nx > 0.0 && ny > 0.0 {
            Vector::new(nx, ny)
        } else {
            Vector::new(0.0, 0.0)
        }
    };
    let radii = [
        inset_corner(outer_radii[0], wl, wt),
        inset_corner(outer_radii[1], wr, wt),
        inset_corner(outer_radii[2], wr, wb),
        inset_corner(outer_radii[3], wl, wb),
    ];
    let shrunk = radii[0].x + radii[1].x > pad_rect.width + 1e-3
        || radii[1].y + radii[2].y > pad_rect.height + 1e-3
        || radii[2].x + radii[3].x > pad_rect.width + 1e-3
        || radii[3].y + radii[0].y > pad_rect.height + 1e-3;
    let r = Rect::from_xywh(pad_rect.x, pad_rect.y, pad_rect.width, pad_rect.height);
    (RRect::new_rect_radii(r, &radii), shrunk)
}

/// Builds the CSS Backgrounds 3 §5.3 elliptical inner padding-box [`RRect`].
#[inline]
pub(super) fn inner_elliptical_rrect(
    pad_rect: LayoutRect,
    outer_radii: [(f32, f32); 4],
    widths: [f32; 4],
) -> RRect {
    inner_elliptical_rrect_checked(pad_rect, outer_radii, widths).0
}

/// Clips `canvas` to the node's outer contour (zero `Path` alloc for circular `RRect`s).
#[inline]
pub(super) fn clip_outer_contour(
    canvas: &Canvas,
    rect: LayoutRect,
    radius: f32,
    outer_path: Option<&Path>,
    curve: CornerCurve,
) {
    if let Some(p) = outer_path {
        canvas.clip_path(p, ClipOp::Intersect, true);
        return;
    }
    let r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    if curve == CornerCurve::Continuous && r > 0.01 {
        let p = build_continuous_rrect_path(rect, r);
        canvas.clip_path(&p, ClipOp::Intersect, true);
    } else if r > 0.01 {
        let sk_r = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
        canvas.clip_rrect(RRect::new_rect_xy(sk_r, r, r), ClipOp::Intersect, true);
    } else {
        canvas.clip_rect(
            Rect::from_xywh(rect.x, rect.y, rect.width, rect.height),
            ClipOp::Intersect,
            true,
        );
    }
}

/// Paints the layout-neutral accent [`nativeview_tables::tables::ResolvedEdgeStripe`] clipped to
/// the padding-box contour (inset by active border widths, or flush to outer contour when
/// borderless), layered above background fill and below box borders. Zero Rust heap allocations.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_edge_stripe(
    canvas: &Canvas,
    fill_paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    borders: &ResolvedBoxBorders,
    shape: Option<&BoxShape>,
    outer_path: Option<&Path>,
    ob: LayoutRect,
    curve: CornerCurve,
) {
    let Some(stripe) = borders.stripe.filter(|s| s.is_visible()) else {
        return;
    };
    let sw = safe_radius(stripe.width);
    if sw <= 0.0 || !rect_is_valid(ob) {
        return;
    }
    let bw = core::array::from_fn(|i| {
        if borders.side_present(i) { safe_radius(borders.sides[i].width) } else { 0.0 }
    });
    let [bt, br, bb, bl] = bw;
    let pw = ob.width - bl - br;
    let ph = ob.height - bt - bb;
    if !pw.is_finite() || !ph.is_finite() || pw <= 0.0 || ph <= 0.0 {
        return;
    }
    let pad_rect = LayoutRect { x: ob.x + bl, y: ob.y + bt, width: pw, height: ph };
    let has_border = bt > 0.0 || br > 0.0 || bb > 0.0 || bl > 0.0;
    let uniform_border = bt == br && bt == bb && bt == bl;
    let r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    let side = stripe.side as usize;

    fill_paint.set_color(to_skia_color(ColorRgba::from(stripe.color)));

    if shape.is_none() && r <= 0.01 {
        canvas.draw_rect(edge_strip_rect(pad_rect, side, sw, false), fill_paint);
        return;
    }

    canvas.save();
    if !has_border {
        clip_outer_contour(canvas, rect, radius, outer_path, curve);
        canvas.draw_rect(edge_strip_rect(ob, side, sw, true), fill_paint);
        canvas.restore();
        return;
    }

    if let Some(sh) = shape {
        if uniform_border {
            let inner = build_box_shape_path(rect, sh, bt);
            if !inner.is_empty() {
                let inner_b = path_tight_bounds(&inner, pad_rect);
                canvas.clip_path(&inner, ClipOp::Intersect, true);
                canvas.draw_rect(edge_strip_rect(inner_b, side, sw, true), fill_paint);
            }
        } else if let Some(outer_radii) = round_shape_outer_radii(sh, ob) {
            if let Some(outer) = outer_path {
                canvas.clip_path(outer, ClipOp::Intersect, true);
            }
            let inner_rrect = inner_elliptical_rrect(pad_rect, outer_radii, bw);
            canvas.clip_rrect(inner_rrect, ClipOp::Intersect, true);
            canvas.draw_rect(edge_strip_rect(pad_rect, side, sw, true), fill_paint);
        } else {
            let min_b = bt.min(br).min(bb).min(bl);
            if min_b > 0.0 {
                let inset_p = build_box_shape_path(rect, sh, min_b);
                if inset_p.is_empty() {
                    canvas.restore();
                    return;
                }
                canvas.clip_path(&inset_p, ClipOp::Intersect, true);
            } else if let Some(outer) = outer_path {
                canvas.clip_path(outer, ClipOp::Intersect, true);
            }
            canvas.draw_rect(edge_strip_rect(pad_rect, side, sw, false), fill_paint);
        }
        canvas.restore();
        return;
    }

    if uniform_border {
        let inner_r = (r - bt).max(0.0).min(pw * 0.5).min(ph * 0.5);
        if curve == CornerCurve::Continuous && inner_r > 0.01 {
            let p = build_continuous_rrect_path(pad_rect, inner_r);
            canvas.clip_path(&p, ClipOp::Intersect, true);
        } else if inner_r > 0.01 {
            let sk_pad = Rect::from_xywh(pad_rect.x, pad_rect.y, pad_rect.width, pad_rect.height);
            canvas.clip_rrect(
                RRect::new_rect_xy(sk_pad, inner_r, inner_r),
                ClipOp::Intersect,
                true,
            );
        } else {
            canvas.clip_rect(
                Rect::from_xywh(pad_rect.x, pad_rect.y, pad_rect.width, pad_rect.height),
                ClipOp::Intersect,
                true,
            );
        }
    } else {
        if curve == CornerCurve::Continuous {
            clip_outer_contour(canvas, rect, radius, None, curve);
        }
        let inner_rrect = inner_elliptical_rrect(pad_rect, [(r, r); 4], bw);
        canvas.clip_rrect(inner_rrect, ClipOp::Intersect, true);
    }
    canvas.draw_rect(edge_strip_rect(pad_rect, side, sw, true), fill_paint);
    canvas.restore();
}

/// Paints isolated flat-clipped solid border sides (`borders.is_flat_clipped_side(idx)`) as
/// straight edge strips anchored to outer shape bounds `ob`, clipped cleanly to the outer contour.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_flat_clipped_sides(
    canvas: &Canvas,
    fill_paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    borders: &ResolvedBoxBorders,
    shape: Option<&BoxShape>,
    outer_path: Option<&Path>,
    ob: LayoutRect,
    curve: CornerCurve,
) {
    let fw: [f32; 4] = core::array::from_fn(|i| {
        if borders.is_flat_clipped_side(i) { safe_radius(borders.sides[i].width) } else { 0.0 }
    });
    let fsx = if fw[3] + fw[1] > ob.width && fw[3] + fw[1] > 0.0 {
        ob.width / (fw[3] + fw[1])
    } else {
        1.0
    };
    let fsy = if fw[0] + fw[2] > ob.height && fw[0] + fw[2] > 0.0 {
        ob.height / (fw[0] + fw[2])
    } else {
        1.0
    };
    let is_clipped = shape.is_some() || safe_radius(radius) > 0.01;
    if is_clipped {
        canvas.save();
        clip_outer_contour(canvas, rect, radius, outer_path, curve);
    }

    // Merge opposite full-coverage same-color strips into one fill to avoid seams/double-blending.
    let merged_color = if borders.is_flat_clipped_side(0)
        && borders.is_flat_clipped_side(2)
        && fw[0] + fw[2] >= ob.height
        && borders.sides[0].color == borders.sides[2].color
    {
        Some(borders.sides[0].color)
    } else if borders.is_flat_clipped_side(1)
        && borders.is_flat_clipped_side(3)
        && fw[1] + fw[3] >= ob.width
        && borders.sides[1].color == borders.sides[3].color
    {
        Some(borders.sides[1].color)
    } else {
        None
    };

    if let Some(col) = merged_color {
        fill_paint.set_color(to_skia_color(ColorRgba::from(col)));
        let pad = if is_clipped { 1.0 } else { 0.0 };
        canvas.draw_rect(
            Rect::from_xywh(
                ob.x - pad,
                ob.y - pad,
                ob.width + 2.0 * pad,
                ob.height + 2.0 * pad,
            ),
            fill_paint,
        );
    } else {
        for idx in 0..4 {
            if !borders.is_flat_clipped_side(idx) {
                continue;
            }
            let w = if idx == 0 || idx == 2 { fw[idx] * fsy } else { fw[idx] * fsx };
            fill_paint.set_color(to_skia_color(ColorRgba::from(borders.sides[idx].color)));
            canvas.draw_rect(edge_strip_rect(ob, idx, w, is_clipped), fill_paint);
        }
    }

    if is_clipped {
        canvas.restore();
    }
}
