//! Thin Skia GPU/CPU shape helpers delegating pure geometry to `nativeview_tables`:
//! continuous G2 squircle `Path`s, unified `BoxShape` fill/border/outline/shadow and
//! `clip-path` / `border-shape` clips, and `DstIn` scroll fading-edge masks.

use nativeview_abi::ColorRgba;
use nativeview_engine::shape::{PathVerb, emit_box_shape, emit_continuous_rrect};
use nativeview_engine::LayoutRect;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{CornerCurve, FadingEdgeExtents, fading_edge_mask_stops};
use skia_safe::gradient::{
    self, interpolation::InPremul, Colors as GradientColors, Gradient, Interpolation,
};
use skia_safe::paint::Join;
use skia_safe::{
    path_utils, BlendMode, Canvas, ClipOp, Color4f, Paint, PaintStyle, Path, PathBuilder,
    PathFillType, PathOp, Point, Rect, TileMode,
};

use crate::gpu::renderer_cache::SkiaRendererCaches;
use crate::gpu::shadow_geometry::{linear_ctm_scales, physical_blur_sigma, MAX_BLUR_SIGMA};
use super::graphics::{draw_background_fill_with, GradientScratch};
use super::primitives::{
    apply_clip, draw_border_rrect, draw_fill_rrect, rect_is_valid, safe_radius,
};
use super::renderer::to_skia_color;

#[inline]
fn feed_path_verb(pb: &mut PathBuilder, verb: PathVerb) {
    match verb {
        PathVerb::MoveTo(x, y) => {
            pb.move_to((x, y));
        }
        PathVerb::LineTo(x, y) => {
            pb.line_to((x, y));
        }
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            pb.cubic_to((c1x, c1y), (c2x, c2y), (x, y));
        }
        PathVerb::Close => {
            pb.close();
        }
    }
}

pub(crate) fn append_continuous_rrect(pb: &mut PathBuilder, rect: LayoutRect, radius: f32) {
    emit_continuous_rrect(rect.x, rect.y, rect.width, rect.height, radius, |verb| {
        feed_path_verb(pb, verb);
    });
}

/// The continuous (G2 squircle, `CornerCurve::Continuous`) rounded-rect [`Path`] of `rect` with
/// corner `radius`, for module table systems that clip or fill a node's corner shape.
#[must_use]
pub fn continuous_rrect_path(rect: Rect, radius: f32) -> Path {
    let mut pb = PathBuilder::new();
    emit_continuous_rrect(rect.left, rect.top, rect.width(), rect.height(), radius, |verb| {
        feed_path_verb(&mut pb, verb);
    });
    pb.detach()
}

/// Builds a Skia `Path` for `shape` anchored at `rect` with signed `inset_px` (`> 0` shrinks
/// inward for inner clips/borders/inset-shadow holes, `< 0` grows outward for outlines/spread).
///
/// Geometric shapes offset analytically in `emit_box_shape`; `BoxShape::Path` has no analytic
/// normal offset, so its contour is offset here with [`offset_path`]. An empty path means the
/// shape collapsed (e.g. `inset_px >= min(w, h) / 2`).
pub(crate) fn build_box_shape_path(rect: LayoutRect, shape: &BoxShape, inset_px: f32) -> Path {
    if !rect_is_valid(rect) || !inset_px.is_finite() || shape.is_none() {
        return Path::new();
    }
    let is_path = matches!(shape, BoxShape::Path(_));
    let emit_inset = if is_path { 0.0 } else { inset_px };
    let fill_type = match shape.fill_rule() {
        nativeview_tables::shape::ShapeFillRule::EvenOdd => PathFillType::EvenOdd,
        nativeview_tables::shape::ShapeFillRule::NonZero => PathFillType::Winding,
    };
    let mut pb = PathBuilder::new_with_fill_type(fill_type);
    emit_box_shape(shape, rect.x, rect.y, rect.width, rect.height, emit_inset, |verb| {
        feed_path_verb(&mut pb, verb);
    });
    let path = pb.detach();
    if !is_path || inset_px == 0.0 || path.is_empty() {
        return path;
    }
    offset_path(&path, inset_px)
}

/// Offsets `path` along its normals by `inset_px` (`> 0` shrinks, `< 0` grows) with round joins:
/// its stroke outline at `2·|inset_px|` is subtracted from (shrink) or unioned with (grow) the fill.
fn offset_path(path: &Path, inset_px: f32) -> Path {
    let mut stroke = Paint::default();
    stroke.set_style(PaintStyle::Stroke);
    stroke.set_stroke_width(2.0 * inset_px.abs());
    stroke.set_stroke_join(Join::Round);
    let mut outline = PathBuilder::new();
    if !path_utils::fill_path_with_paint(path, &stroke, &mut outline, None, None) {
        return path.clone();
    }
    let op = if inset_px > 0.0 { PathOp::Difference } else { PathOp::Union };
    path.op(&outline.detach(), op).unwrap_or_default()
}

/// `EvenOdd` region between `outer` and `inner` (`inner` empty: all of `outer`).
fn even_odd_ring(outer: &Path, inner: &Path) -> Path {
    let mut pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
    pb.add_path(outer, None);
    pb.add_path(inner, None);
    pb.detach()
}

/// Fills a solid-color [`BoxShape`] anchored at `rect`.
#[inline]
pub(crate) fn draw_fill_shape(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    shape: &BoxShape,
    color: ColorRgba,
) {
    if !rect_is_valid(rect) || color.a == 0 || shape.is_none() {
        return;
    }
    let path = build_box_shape_path(rect, shape, 0.0);
    if !path.is_empty() {
        paint.set_color(to_skia_color(color));
        canvas.draw_path(&path, paint);
    }
}

/// Fills a [`BoxShape`] with a solid, wide-color, linear, or radial [`BackgroundFill`].
pub(crate) fn draw_fill_shape_gradient(
    canvas: &Canvas,
    paint: &mut Paint,
    scratch: &mut GradientScratch,
    rect: LayoutRect,
    shape: &BoxShape,
    gradient: &BackgroundFill,
) {
    if !rect_is_valid(rect) || shape.is_none() {
        return;
    }
    let path = build_box_shape_path(rect, shape, 0.0);
    if path.is_empty() {
        return;
    }
    draw_background_fill_with(canvas, rect, gradient, paint, scratch, |canvas, paint| {
        canvas.draw_path(&path, paint);
    });
}

/// Strokes a [`BoxShape`] inner border (`inset == 0.0`) or concentric focus outline (`inset != 0.0`).
///
/// - When `inset == 0.0` (CSS border-box inner border), clips to `outer_path` and strokes
///   `outer_path` at `2.0 * width` with `Join::Round` so concave cutouts, sharp notches, and
///   arbitrary paths never bleed outside `outer_path` and never suffer miter spikes. Skia
///   rasterizes the single stroke path into one coverage mask, so semi-transparent borders never
///   double-blend.
/// - When `inset != 0.0` (CSS `outline` + `outline-offset`), fills the `EvenOdd` concentric ring
///   between `inset_px = inset` (outer edge) and `inset_px = inset + width` (inner edge); a
///   collapsed inner edge fills the whole outer edge.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_border_shape(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    shape: &BoxShape,
    width: f32,
    inset: f32,
    color: ColorRgba,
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
    paint.set_color(to_skia_color(color));
    if inset == 0.0 {
        let outer = build_box_shape_path(rect, shape, 0.0);
        if outer.is_empty() {
            return;
        }
        canvas.save();
        canvas.clip_path(&outer, ClipOp::Intersect, true);
        let prev_style = paint.style();
        let prev_width = paint.stroke_width();
        let prev_join = paint.stroke_join();
        paint.set_style(PaintStyle::Stroke);
        paint.set_stroke_width(width * 2.0);
        paint.set_stroke_join(Join::Round);
        canvas.draw_path(&outer, paint);
        paint.set_style(prev_style);
        paint.set_stroke_width(prev_width);
        paint.set_stroke_join(prev_join);
        canvas.restore();
        return;
    }

    let outer = build_box_shape_path(rect, shape, inset);
    if outer.is_empty() {
        return;
    }
    let inner = build_box_shape_path(rect, shape, inset + width);
    canvas.draw_path(&even_odd_ring(&outer, &inner), paint);
}

/// Draws an outer or inset CSS `box-shadow` matching a [`BoxShape`] (bypasses 9-slice RRect cache).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_shadow_shape(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    paint: &mut Paint,
    rect: LayoutRect,
    shape: &BoxShape,
    offset_x: f32,
    offset_y: f32,
    blur_radius: f32,
    spread_radius: f32,
    color: ColorRgba,
    border_width: f32,
    inset: bool,
) {
    if !rect_is_valid(rect)
        || !offset_x.is_finite()
        || !offset_y.is_finite()
        || !blur_radius.is_finite()
        || !spread_radius.is_finite()
        || !border_width.is_finite()
        || color.a == 0
        || shape.is_none()
    {
        return;
    }
    let m = canvas.local_to_device_as_3x3();
    let (ctm_scale, min_axis_scale) =
        linear_ctm_scales(&[m.scale_x(), m.skew_y(), m.skew_x(), m.scale_y(), 0.0, 0.0]);
    if ctm_scale <= 0.0 {
        return;
    }
    let phys_sigma = physical_blur_sigma(blur_radius, ctm_scale);
    paint.set_color(to_skia_color(color));
    if let Some(sigma) = phys_sigma {
        paint.set_mask_filter(caches.get_or_create_gaussian_filter(sigma / ctm_scale));
    } else {
        paint.set_mask_filter(None);
    }

    let shifted_rect = LayoutRect {
        x: rect.x + offset_x,
        y: rect.y + offset_y,
        width: rect.width,
        height: rect.height,
    };

    if !inset {
        let shadow_path = build_box_shape_path(shifted_rect, shape, -spread_radius);
        if shadow_path.is_empty() {
            paint.set_mask_filter(None);
            return;
        }
        let outer_path = build_box_shape_path(rect, shape, 0.0);
        canvas.save();
        if !outer_path.is_empty() {
            canvas.clip_path(&outer_path, ClipOp::Difference, true);
        }
        canvas.draw_path(&shadow_path, paint);
        canvas.restore();
        paint.set_mask_filter(None);
        return;
    }

    let bw = border_width.max(0.0);
    let inner_clip = build_box_shape_path(rect, shape, bw);
    if inner_clip.is_empty() {
        paint.set_mask_filter(None);
        return;
    }
    // The unshadowed hole: the shifted padding box shrunk by `spread_radius`. A collapsed hole
    // means the shadow covers the whole padding box solidly (blur of full coverage is opaque).
    let hole_path = build_box_shape_path(shifted_rect, shape, bw + spread_radius);
    if hole_path.is_empty() {
        paint.set_mask_filter(None);
        canvas.draw_path(&inner_clip, paint);
        return;
    }
    // The opaque frame around the hole must reach past both the visible padding box and the
    // hole (which grows beyond it for negative spread) by the blur's reach, so the blurred
    // falloff never shows the frame's own outer edge.
    let eff_min_axis = min_axis_scale.max(1e-3);
    let capped_phys_sigma = phys_sigma.unwrap_or(0.0).min(MAX_BLUR_SIGMA);
    let outset = (capped_phys_sigma * 4.0 + 4.0) / eff_min_axis;
    let mut frame = *inner_clip.bounds();
    frame.join(hole_path.bounds());
    let frame = frame.with_outset((outset, outset));
    if !frame.is_finite() || !frame.width().is_finite() || !frame.height().is_finite() {
        paint.set_mask_filter(None);
        return;
    }
    let mut pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
    pb.add_rect(frame, None, None);
    pb.add_path(&hole_path, None);
    let inv_path = pb.detach();

    canvas.save();
    canvas.clip_path(&inner_clip, ClipOp::Intersect, true);
    canvas.draw_path(&inv_path, paint);
    canvas.restore();
    paint.set_mask_filter(None);
}

/// Clips `canvas` to `shape` anchored at `rect` and inset along its normals by `inset_px`:
/// `0` for `Visual::clip_path`, `border_width` for a `Visual::border_shape` overflow clip.
pub(crate) fn apply_box_shape_clip(canvas: &Canvas, rect: LayoutRect, shape: &BoxShape, inset_px: f32) {
    if shape.is_none() {
        return;
    }
    if !rect_is_valid(rect) {
        canvas.clip_rect(Rect::from_xywh(0.0, 0.0, 0.0, 0.0), ClipOp::Intersect, false);
        return;
    }
    let inset = if inset_px.is_finite() { inset_px.max(0.0) } else { 0.0 };
    let path = build_box_shape_path(rect, shape, inset);
    if path.is_empty() {
        canvas.clip_rect(Rect::from_xywh(0.0, 0.0, 0.0, 0.0), ClipOp::Intersect, false);
    } else {
        canvas.clip_path(&path, ClipOp::Intersect, true);
    }
}

/// Builds a Skia `Path` for a continuous G2 squircle rounded rectangle.
#[inline]
pub(crate) fn build_continuous_rrect_path(rect: LayoutRect, radius: f32) -> Path {
    let mut pb = PathBuilder::new();
    append_continuous_rrect(&mut pb, rect, radius);
    pb.detach()
}

/// Clips `canvas` to `rect` with `radius` and `curve` (`Circular` RRect or `Continuous` squircle).
#[inline]
pub(crate) fn apply_clip_curved(canvas: &Canvas, rect: LayoutRect, radius: f32, curve: CornerCurve) {
    if curve == CornerCurve::Continuous && rect_is_valid(rect) && safe_radius(radius) > 0.01 {
        let path = build_continuous_rrect_path(rect, radius);
        canvas.clip_path(&path, ClipOp::Intersect, true);
    } else {
        apply_clip(canvas, rect, radius);
    }
}

/// Fills a solid-color rounded rectangle using `CornerCurve::Circular` or `CornerCurve::Continuous`.
#[inline]
pub(crate) fn draw_fill_rrect_curved(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    color: ColorRgba,
    curve: CornerCurve,
) {
    if curve == CornerCurve::Continuous && rect_is_valid(rect) && color.a > 0 && safe_radius(radius) > 0.01 {
        paint.set_color(to_skia_color(color));
        let path = build_continuous_rrect_path(rect, radius);
        canvas.draw_path(&path, paint);
    } else {
        draw_fill_rrect(canvas, paint, rect, radius, color);
    }
}

/// Strokes a uniform CSS border ring using `CornerCurve::Circular` or `CornerCurve::Continuous`.
#[inline]
pub(crate) fn draw_border_rrect_curved(
    canvas: &Canvas,
    paint: &mut Paint,
    rect: LayoutRect,
    radius: f32,
    width: f32,
    color: ColorRgba,
    curve: CornerCurve,
) {
    if curve != CornerCurve::Continuous || !rect_is_valid(rect) || !width.is_finite() || width <= 0.0 || color.a == 0 || safe_radius(radius) <= 0.01 {
        draw_border_rrect(canvas, paint, rect, radius, width, color);
        return;
    }
    paint.set_color(to_skia_color(color));
    let outer_r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    let mut pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
    append_continuous_rrect(&mut pb, rect, outer_r);
    if width * 2.0 < rect.width.min(rect.height) {
        let inner = LayoutRect {
            x: rect.x + width,
            y: rect.y + width,
            width: rect.width - width * 2.0,
            height: rect.height - width * 2.0,
        };
        let inner_r = (outer_r - width).max(0.0);
        append_continuous_rrect(&mut pb, inner, inner_r);
    }
    canvas.draw_path(&pb.detach(), paint);
}

/// Draws a zero-Rust-alloc `BlendMode::DstIn` alpha fade mask for active scroll fading edges.
pub(crate) fn draw_fading_edge_mask(
    canvas: &Canvas,
    rect: LayoutRect,
    edges: FadingEdgeExtents,
    paint: &mut Paint,
) {
    if !rect_is_valid(rect) || !edges.is_active() {
        return;
    }
    let sk_rect = Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
    paint.set_style(PaintStyle::Fill);
    paint.set_blend_mode(BlendMode::DstIn);
    let draw_axis = |canvas: &Canvas, paint: &mut Paint, p0: (f32, f32), p1: (f32, f32), start_px: f32, end_px: f32, extent: f32| {
        let Some((pos, alphas)) = fading_edge_mask_stops(start_px, end_px, extent) else { return };
        let colors = [
            Color4f::new(0.0, 0.0, 0.0, alphas[0]),
            Color4f::new(0.0, 0.0, 0.0, alphas[1]),
            Color4f::new(0.0, 0.0, 0.0, alphas[2]),
            Color4f::new(0.0, 0.0, 0.0, alphas[3]),
        ];
        let grad = Gradient::new(
            GradientColors::new(&colors, Some(&pos), TileMode::Clamp, None),
            Interpolation { in_premul: InPremul::Yes, ..Default::default() },
        );
        if let Some(shader) = gradient::shaders::linear_gradient((Point::new(p0.0, p0.1), Point::new(p1.0, p1.1)), &grad, None) {
            paint.set_shader(shader);
            canvas.draw_rect(sk_rect, paint);
            paint.set_shader(None);
        }
    };
    draw_axis(canvas, paint, (rect.x, rect.y), (rect.x, rect.y + rect.height), edges.top, edges.bottom, rect.height);
    draw_axis(canvas, paint, (rect.x, rect.y), (rect.x + rect.width, rect.y), edges.left, edges.right, rect.width);
    paint.set_blend_mode(BlendMode::SrcOver);
}
