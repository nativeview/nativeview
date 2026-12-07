//! Thin Skia GPU/CPU shape helpers delegating pure geometry to `nativeview_tables`:
//! continuous G2 squircle `Path`s, CSS `clip-path` shapes, and `DstIn` scroll fading-edge masks.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::clip::{
    ClipShape, PathVerb, emit_continuous_rrect, resolve_circle_radius_px,
};
use nativeview_tables::tables::{CornerCurve, FadingEdgeExtents, fading_edge_mask_stops};
use skia_safe::gradient::{
    self, interpolation::InPremul, Colors as GradientColors, Gradient, Interpolation,
};
use skia_safe::{
    BlendMode, Canvas, ClipOp, Color4f, Paint, PaintStyle, Path, PathBuilder, PathFillType, Point,
    RRect, Rect, TileMode,
};

use super::primitives::{
    apply_clip, draw_border_rrect, draw_fill_rrect, rect_is_valid, safe_radius,
};
use super::renderer::to_skia_color;

pub(crate) fn append_continuous_rrect(pb: &mut PathBuilder, rect: LayoutRect, radius: f32) {
    emit_continuous_rrect(rect.x, rect.y, rect.width, rect.height, radius, |verb| match verb {
        PathVerb::MoveTo(x, y) => { pb.move_to((x, y)); }
        PathVerb::LineTo(x, y) => { pb.line_to((x, y)); }
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            pb.cubic_to((c1x, c1y), (c2x, c2y), (x, y));
        }
        PathVerb::Close => { pb.close(); }
    });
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

/// Clips `canvas` to a CSS `clip-path` basic shape anchored at `rect`.
pub(crate) fn apply_clip_path(canvas: &Canvas, rect: LayoutRect, shape: &ClipShape) {
    if shape.is_none() {
        return;
    }
    if !rect_is_valid(rect) {
        canvas.clip_rect(Rect::from_xywh(0.0, 0.0, 0.0, 0.0), ClipOp::Intersect, false);
        return;
    }
    match shape {
        ClipShape::None => {}
        ClipShape::Inset { top, right, bottom, left, radius } => {
            let x0 = rect.x + left;
            let y0 = rect.y + top;
            let w = (rect.width - left - right).max(0.0);
            let h = (rect.height - top - bottom).max(0.0);
            let sk = Rect::from_xywh(x0, y0, w, h);
            let r = safe_radius(*radius).min(w * 0.5).min(h * 0.5);
            if r > 0.01 {
                canvas.clip_rrect(RRect::new_rect_xy(sk, r, r), ClipOp::Intersect, true);
            } else {
                canvas.clip_rect(sk, ClipOp::Intersect, true);
            }
        }
        ClipShape::Circle { cx, cy, radius } => {
            let r = resolve_circle_radius_px(rect.width, rect.height, *radius);
            let mut pb = PathBuilder::new();
            if r > 0.0 {
                pb.add_circle((rect.x + cx * rect.width, rect.y + cy * rect.height), r, None);
            }
            canvas.clip_path(&pb.detach(), ClipOp::Intersect, true);
        }
        ClipShape::Ellipse { cx, cy, rx, ry } => {
            let rx_px = (rx * rect.width).max(0.0);
            let ry_px = (ry * rect.height).max(0.0);
            let mut pb = PathBuilder::new();
            if rx_px > 0.0 && ry_px > 0.0 {
                let c_x = rect.x + cx * rect.width;
                let c_y = rect.y + cy * rect.height;
                pb.add_oval(Rect::from_xywh(c_x - rx_px, c_y - ry_px, rx_px * 2.0, ry_px * 2.0), None, None);
            }
            canvas.clip_path(&pb.detach(), ClipOp::Intersect, true);
        }
        ClipShape::Polygon(pts) => {
            let mut pb = PathBuilder::new_with_fill_type(PathFillType::EvenOdd);
            if let Some(&(x0, y0)) = pts.first() {
                pb.move_to((rect.x + x0 * rect.width, rect.y + y0 * rect.height));
                for &(px, py) in &pts[1..] {
                    pb.line_to((rect.x + px * rect.width, rect.y + py * rect.height));
                }
                pb.close();
            }
            canvas.clip_path(&pb.detach(), ClipOp::Intersect, true);
        }
    }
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
