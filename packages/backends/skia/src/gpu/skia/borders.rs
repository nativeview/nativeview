//! Styled uniform borders/outlines (`Solid`, `Dashed`, `Dotted`, `Double`, `None`), per-side
//! `BoxBorders` with CSS mitered corners, and decoupled layout-neutral focus rings (`ring-offset`,
//! `ring-offset-color`, `ring-inset`) for Skia GPU and CPU canvases.

use nativeview_abi::ColorRgba;
use nativeview_engine::{rrect_perimeter, LayoutRect};
use nativeview_tables::shape::{BoxShape, CornerKind};
use nativeview_tables::tables::{
    BorderStyle, CornerCurve, DashPattern, OutlineOuterBox, ResolvedBoxBorders, ResolvedRing,
};
use skia_safe::{Canvas, ClipOp, Paint, Path, PathBuilder, RRect, Rect};

use super::borders_dash::{path_perimeter, stroke_paint_for_dash};
use super::borders_stripe::{
    build_per_side_band_paths, draw_edge_stripe, draw_flat_clipped_sides, path_tight_bounds,
    side_wedge_path,
};
use super::primitives::{draw_border_rrect, rect_is_valid, safe_radius};
use super::renderer::to_skia_color;
use super::shapes::{
    append_continuous_rrect, build_box_shape_path, draw_border_rrect_curved, draw_border_shape,
};

#[inline]
pub(super) fn build_rrect_path(rect: LayoutRect, radius: f32, curve: CornerCurve) -> Path {
    let clamped_r = safe_radius(radius)
        .min(rect.width * 0.5)
        .min(rect.height * 0.5);
    let mut pb = PathBuilder::new();
    if curve == CornerCurve::Continuous && clamped_r > 0.01 {
        append_continuous_rrect(&mut pb, rect, clamped_r);
    } else {
        let r = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
        pb.add_rrect(RRect::new_rect_xy(r, clamped_r, clamped_r), None, None);
    }
    pb.detach()
}

/// Draws a uniform rounded-rect border or outline with any [`BorderStyle`] and optional custom
/// [`DashPattern`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_border_rrect_styled(
    canvas: &Canvas,
    fill_paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    width: f32,
    color: ColorRgba,
    curve: CornerCurve,
    style: BorderStyle,
    dash: Option<DashPattern>,
) {
    if !rect_is_valid(rect) || !width.is_finite() || width <= 0.0 || color.a == 0 {
        return;
    }
    match style {
        BorderStyle::None => {}
        BorderStyle::Solid => {
            draw_border_rrect_curved(canvas, fill_paint, rect, radius, width, color, curve);
        }
        BorderStyle::Double => {
            if width < 1.5 {
                draw_border_rrect_curved(canvas, fill_paint, rect, radius, width, color, curve);
                return;
            }
            let band = width / 3.0;
            draw_border_rrect_curved(canvas, fill_paint, rect, radius, band, color, curve);
            let inner_inset = width - band;
            let iw = rect.width - 2.0 * inner_inset;
            let ih = rect.height - 2.0 * inner_inset;
            if iw > 0.0 && ih > 0.0 {
                let inner_rect = LayoutRect {
                    x: rect.x + inner_inset,
                    y: rect.y + inner_inset,
                    width: iw,
                    height: ih,
                };
                let inner_r = (safe_radius(radius) - inner_inset).max(0.0);
                draw_border_rrect_curved(
                    canvas,
                    fill_paint,
                    inner_rect,
                    inner_r,
                    band,
                    color,
                    curve,
                );
            }
        }
        BorderStyle::Dashed | BorderStyle::Dotted => {
            let half = width * 0.5;
            let mw = (rect.width - width).max(0.0);
            let mh = (rect.height - width).max(0.0);
            if mw <= 0.0 || mh <= 0.0 {
                draw_border_rrect_curved(canvas, fill_paint, rect, radius, width, color, curve);
                return;
            }
            let mid_rect = LayoutRect {
                x: rect.x + half,
                y: rect.y + half,
                width: mw,
                height: mh,
            };
            let mid_r = (safe_radius(radius) - half).max(0.0);
            let perimeter = rrect_perimeter(mw, mh, mid_r, curve);
            let Some(stroke_paint) = stroke_paint_for_dash(color, width, style, perimeter, dash)
            else {
                return;
            };
            let path = build_rrect_path(mid_rect, mid_r, curve);
            canvas.draw_path(&path, &stroke_paint);
        }
    }
}

/// Draws a uniform [`BoxShape`] border (`inset == 0.0`) or outline (`inset != 0.0`) with any
/// [`BorderStyle`] and optional custom [`DashPattern`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_border_shape_styled(
    canvas: &Canvas,
    fill_paint: &mut Paint,
    rect: LayoutRect,
    shape: &BoxShape,
    width: f32,
    inset: f32,
    color: ColorRgba,
    style: BorderStyle,
    dash: Option<DashPattern>,
) {
    if !rect_is_valid(rect)
        || !width.is_finite()
        || width <= 0.0
        || !inset.is_finite()
        || color.a == 0
        || shape.is_none()
    {
        return;
    }
    match style {
        BorderStyle::None => {}
        BorderStyle::Solid => {
            draw_border_shape(canvas, fill_paint, rect, shape, width, inset, color);
        }
        BorderStyle::Double => {
            if width < 1.5 {
                draw_border_shape(canvas, fill_paint, rect, shape, width, inset, color);
                return;
            }
            let band = width / 3.0;
            draw_border_shape(canvas, fill_paint, rect, shape, band, inset, color);
            draw_border_shape(
                canvas,
                fill_paint,
                rect,
                shape,
                band,
                inset + width - band,
                color,
            );
        }
        BorderStyle::Dashed | BorderStyle::Dotted => {
            let mid_path = build_box_shape_path(rect, shape, inset + 0.5 * width);
            if mid_path.is_empty() {
                return;
            }
            let perimeter = path_perimeter(&mid_path);
            let Some(stroke_paint) = stroke_paint_for_dash(color, width, style, perimeter, dash)
            else {
                return;
            };
            canvas.draw_path(&mid_path, &stroke_paint);
        }
    }
}

/// Draws an optional accent edge stripe (first, clipped to the padding box) and uniform,
/// flat-clipped, or curved per-side borders (`Top`, `Right`, `Bottom`, `Left`).
pub(crate) fn draw_box_borders(
    canvas: &Canvas,
    fill_paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    borders: &ResolvedBoxBorders,
    shape: Option<&BoxShape>,
    curve: CornerCurve,
) {
    if !rect_is_valid(rect) || (!borders.has_visible_border() && !borders.has_visible_stripe()) {
        return;
    }
    let shape = shape.filter(|s| !s.is_none());
    let outer_path = shape.map(|sh| build_box_shape_path(rect, sh, 0.0));
    if outer_path.as_ref().is_some_and(Path::is_empty) {
        return;
    }
    let ob = outer_path
        .as_ref()
        .map_or(rect, |p| path_tight_bounds(p, rect));

    if borders.has_visible_stripe() {
        draw_edge_stripe(
            canvas,
            fill_paint,
            rect,
            radius,
            borders,
            shape,
            outer_path.as_ref(),
            ob,
            curve,
        );
    }
    if !borders.has_visible_border() {
        return;
    }
    if borders.is_uniform_border() {
        let s0 = borders.sides[0];
        let col = ColorRgba::from(s0.color);
        if let Some(sh) = shape {
            draw_border_shape_styled(
                canvas, fill_paint, rect, sh, s0.width, 0.0, col, s0.style, borders.dash,
            );
        } else {
            draw_border_rrect_styled(
                canvas, fill_paint, rect, radius, s0.width, col, curve, s0.style, borders.dash,
            );
        }
        return;
    }

    if borders.has_any_flat_clipped_side() {
        draw_flat_clipped_sides(
            canvas,
            fill_paint,
            rect,
            radius,
            borders,
            shape,
            outer_path.as_ref(),
            ob,
            curve,
        );
    }
    let has_curved = (0..4).any(|i| {
        borders.side_present(i)
            && borders.sides[i].color.a() > 0
            && !borders.is_flat_clipped_side(i)
    });
    if !has_curved {
        return;
    }

    let widths = core::array::from_fn(|i| {
        if borders.side_present(i) { safe_radius(borders.sides[i].width) } else { 0.0 }
    });
    let (outer, band_path, clip_outer, exact_inner) =
        build_per_side_band_paths(rect, radius, widths, shape, outer_path.as_ref(), ob, curve);

    // Single-draw fast path when all present sides are solid with the exact same visible color
    // and `inner` is an exact per-side inset (zero miter seams, single blend).
    if exact_inner && !borders.has_any_flat_clipped_side() {
        let lead = (0..4).find(|&i| widths[i] > 0.0 && borders.sides[i].color.a() > 0);
        if let Some(lead_i) = lead {
            let lead_col = borders.sides[lead_i].color;
            let one_solid_color = (0..4).all(|i| {
                widths[i] == 0.0
                    || (borders.sides[i].color == lead_col
                        && (borders.sides[i].style == BorderStyle::Solid
                            || (borders.sides[i].style == BorderStyle::Double && widths[i] < 1.5)))
            });
            if one_solid_color {
                fill_paint.set_color(to_skia_color(ColorRgba::from(lead_col)));
                if clip_outer {
                    canvas.save();
                    canvas.clip_path(&outer, ClipOp::Intersect, true);
                    canvas.draw_path(&band_path, fill_paint);
                    canvas.restore();
                } else {
                    canvas.draw_path(&band_path, fill_paint);
                }
                return;
            }
        }
    }

    let half_min = ob.width.min(ob.height) * 0.5;
    let corner_ext = match shape {
        Some(BoxShape::Rect { corners } | BoxShape::Inset { corners, .. }) => {
            let min_dim = ob.width.min(ob.height);
            let mut max_ext = 0.0f32;
            for c in corners {
                let r = safe_radius(c.radius.resolve(min_dim));
                let factor = if matches!(
                    c.kind.canonical(),
                    CornerKind::Squircle | CornerKind::Smooth(_)
                ) {
                    1.53
                } else {
                    1.0
                };
                max_ext = max_ext.max(r * factor);
            }
            max_ext
        }
        Some(_) => half_min,
        None => {
            let factor = if curve == CornerCurve::Continuous { 1.53 } else { 1.0 };
            safe_radius(radius) * factor
        }
    }
    .min(half_min);

    for (idx, side) in borders.sides.iter().enumerate() {
        if !borders.side_present(idx) || side.color.a() == 0 || borders.is_flat_clipped_side(idx) {
            continue;
        }
        let col = ColorRgba::from(side.color);
        let wedge = side_wedge_path(ob, widths, corner_ext, idx);
        canvas.save();
        if clip_outer {
            canvas.clip_path(&outer, ClipOp::Intersect, true);
        }
        canvas.clip_path(&wedge, ClipOp::Intersect, true);
        match side.style {
            BorderStyle::Solid => {
                fill_paint.set_color(to_skia_color(col));
                canvas.draw_path(&band_path, fill_paint);
            }
            BorderStyle::Double => {
                if side.width < 1.5 {
                    fill_paint.set_color(to_skia_color(col));
                    canvas.draw_path(&band_path, fill_paint);
                } else {
                    let band = side.width / 3.0;
                    if let Some(sh) = shape.filter(|s| !s.is_none()) {
                        draw_border_shape_styled(
                            canvas, fill_paint, rect, sh, band, 0.0, col, BorderStyle::Solid, None,
                        );
                        draw_border_shape_styled(
                            canvas,
                            fill_paint,
                            rect,
                            sh,
                            band,
                            side.width - band,
                            col,
                            BorderStyle::Solid,
                            None,
                        );
                    } else {
                        draw_border_rrect_styled(
                            canvas, fill_paint, rect, radius, band, col, curve, BorderStyle::Solid,
                            None,
                        );
                        let inner_inset = side.width - band;
                        let iw = rect.width - 2.0 * inner_inset;
                        let ih = rect.height - 2.0 * inner_inset;
                        if iw > 0.0 && ih > 0.0 {
                            let ir = LayoutRect {
                                x: rect.x + inner_inset,
                                y: rect.y + inner_inset,
                                width: iw,
                                height: ih,
                            };
                            draw_border_rrect_styled(
                                canvas,
                                fill_paint,
                                ir,
                                (safe_radius(radius) - inner_inset).max(0.0),
                                band,
                                col,
                                curve,
                                BorderStyle::Solid,
                                None,
                            );
                        }
                    }
                }
            }
            BorderStyle::Dashed | BorderStyle::Dotted => {
                let half = side.width * 0.5;
                let (stroke_path, perimeter) = if let Some(sh) = shape.filter(|s| !s.is_none()) {
                    let p = build_box_shape_path(rect, sh, half);
                    let len = path_perimeter(&p);
                    (p, len)
                } else if safe_radius(radius) > 0.01 {
                    let mw = (rect.width - side.width).max(0.0);
                    let mh = (rect.height - side.width).max(0.0);
                    if mw > 0.0 && mh > 0.0 {
                        let mid_r = (safe_radius(radius) - half).max(0.0);
                        let p = build_rrect_path(
                            LayoutRect {
                                x: rect.x + half,
                                y: rect.y + half,
                                width: mw,
                                height: mh,
                            },
                            mid_r,
                            curve,
                        );
                        (p, rrect_perimeter(mw, mh, mid_r, curve))
                    } else {
                        (Path::new(), 0.0)
                    }
                } else {
                    let mut pb = PathBuilder::new();
                    let len = match idx {
                        0 => {
                            pb.move_to((rect.x, rect.y + half));
                            pb.line_to((rect.x + rect.width, rect.y + half));
                            rect.width
                        }
                        1 => {
                            pb.move_to((rect.x + rect.width - half, rect.y));
                            pb.line_to((rect.x + rect.width - half, rect.y + rect.height));
                            rect.height
                        }
                        2 => {
                            pb.move_to((rect.x + rect.width, rect.y + rect.height - half));
                            pb.line_to((rect.x, rect.y + rect.height - half));
                            rect.width
                        }
                        _ => {
                            pb.move_to((rect.x + half, rect.y + rect.height));
                            pb.line_to((rect.x + half, rect.y));
                            rect.height
                        }
                    };
                    (pb.detach(), len)
                };
                if !stroke_path.is_empty()
                    && let Some(stroke_paint) = stroke_paint_for_dash(
                        col,
                        side.width,
                        side.style,
                        perimeter,
                        borders.dash,
                    )
                {
                    canvas.draw_path(&stroke_path, &stroke_paint);
                }
            }
            BorderStyle::None => {}
        }
        canvas.restore();
    }
}

/// Draws a decoupled layout-neutral focus ring (`ring_width`, `ring_color`, `ring_offset_width`,
/// `ring_offset_color`, `ring_inset`) without colliding with `Visual::outline_*`.
///
/// When `ring.inset` is `true`, `border_insets` (`[top, right, bottom, left]`) offsets the ring
/// into the padding box inside any visible borders (matching CSS `box-shadow: inset` on Web).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_focus_ring(
    canvas: &Canvas,
    fill_paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    ring: ResolvedRing,
    border_insets: [f32; 4],
    shape: Option<&BoxShape>,
    curve: CornerCurve,
) {
    if !rect_is_valid(rect) || !ring.width.is_finite() || ring.width <= 0.0 || ring.color.a() == 0 {
        return;
    }
    let offset = if ring.offset_width.is_finite() && ring.offset_width > 0.0 {
        ring.offset_width
    } else {
        0.0
    };
    let ring_col = ColorRgba::from(ring.color);
    let offset_col = ColorRgba::from(ring.offset_color);
    let [bt, br, bb, bl] = [
        if border_insets[0].is_finite() { border_insets[0].max(0.0) } else { 0.0 },
        if border_insets[1].is_finite() { border_insets[1].max(0.0) } else { 0.0 },
        if border_insets[2].is_finite() { border_insets[2].max(0.0) } else { 0.0 },
        if border_insets[3].is_finite() { border_insets[3].max(0.0) } else { 0.0 },
    ];
    let max_border = bt.max(br).max(bb).max(bl);

    if let Some(sh) = shape.filter(|s| !s.is_none()) {
        if ring.inset {
            if offset > 0.0 && offset_col.a > 0 {
                draw_border_shape(canvas, fill_paint, rect, sh, offset, max_border, offset_col);
            }
            draw_border_shape(
                canvas,
                fill_paint,
                rect,
                sh,
                ring.width,
                max_border + offset,
                ring_col,
            );
        } else {
            if offset > 0.0 && offset_col.a > 0 {
                draw_border_shape(canvas, fill_paint, rect, sh, offset, -offset, offset_col);
            }
            draw_border_shape(
                canvas,
                fill_paint,
                rect,
                sh,
                ring.width,
                -(offset + ring.width),
                ring_col,
            );
        }
        return;
    }

    if ring.inset {
        let pad_w = rect.width - bl - br;
        let pad_h = rect.height - bt - bb;
        if pad_w <= 0.0 || pad_h <= 0.0 {
            return;
        }
        let pad_rect = LayoutRect {
            x: rect.x + bl,
            y: rect.y + bt,
            width: pad_w,
            height: pad_h,
        };
        let pad_r = (safe_radius(radius) - max_border).max(0.0);
        if offset > 0.0 && offset_col.a > 0 {
            draw_border_rrect_curved(
                canvas,
                fill_paint,
                pad_rect,
                pad_r,
                offset,
                offset_col,
                curve,
            );
        }
        let iw = pad_rect.width - 2.0 * offset;
        let ih = pad_rect.height - 2.0 * offset;
        if iw > 0.0 && ih > 0.0 {
            let inner = LayoutRect {
                x: pad_rect.x + offset,
                y: pad_rect.y + offset,
                width: iw,
                height: ih,
            };
            let ir = (pad_r - offset).max(0.0);
            draw_border_rrect_curved(canvas, fill_paint, inner, ir, ring.width, ring_col, curve);
        }
    } else {
        if offset > 0.0
            && offset_col.a > 0
            && let Some(ob) = OutlineOuterBox::compute(
                rect.x, rect.y, rect.width, rect.height, radius, offset, 0.0,
            )
        {
            let r_rect = LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height };
            if curve == CornerCurve::Continuous && ob.outer_radius > 0.0 {
                draw_border_rrect_curved(
                    canvas, fill_paint, r_rect, ob.outer_radius, ob.stroke_width, offset_col, curve,
                );
            } else {
                draw_border_rrect(canvas, fill_paint, r_rect, ob.outer_radius, ob.stroke_width, offset_col);
            }
        }
        if let Some(ob) = OutlineOuterBox::compute(
            rect.x, rect.y, rect.width, rect.height, radius, ring.width, offset,
        ) {
            let r_rect = LayoutRect { x: ob.x, y: ob.y, width: ob.width, height: ob.height };
            if curve == CornerCurve::Continuous && ob.outer_radius > 0.0 {
                draw_border_rrect_curved(
                    canvas, fill_paint, r_rect, ob.outer_radius, ob.stroke_width, ring_col, curve,
                );
            } else {
                draw_border_rrect(canvas, fill_paint, r_rect, ob.outer_radius, ob.stroke_width, ring_col);
            }
        }
    }
}
