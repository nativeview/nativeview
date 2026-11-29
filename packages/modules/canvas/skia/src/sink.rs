//! [`CanvasSink`] emitting native Skia vector draw calls onto the renderer's [`PluginCanvas`]
//! (recorded into a cached picture; no pixel buffer, no texture upload).

use nve_abi::ColorRgba;
use nve_backend_skia::PluginCanvas;
use nve_canvas::{CanvasPaintSize, CanvasPainter, CanvasSink, GuardedPainter, PolylinePoints};
use skia_safe::{
    BlendMode, ClipOp, Color, Paint, PaintCap, PaintJoin, PaintStyle, PathBuilder, RRect, Rect,
};

#[inline(always)]
fn to_skia_color(c: ColorRgba) -> Color {
    Color::from_argb(c.a, c.r, c.g, c.b)
}

#[inline(always)]
fn sanitize_dim(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Post-sanitization [`CanvasSink`] emitting native Skia vector draw calls onto a
/// [`PluginCanvas`].
pub struct SkiaCanvasSink<'a> {
    target: &'a PluginCanvas<'a>,
    width: f32,
    height: f32,
    paint: Paint,
    path_builder: PathBuilder,
    /// Whether any draw reached the canvas yet: before that, a `clear` composites exactly like a
    /// `SrcOver` fill and needs no isolation layer.
    drawn: bool,
}

impl<'a> SkiaCanvasSink<'a> {
    #[inline]
    pub fn new(target: &'a PluginCanvas<'a>) -> Self {
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_stroke_cap(PaintCap::Round);
        paint.set_stroke_join(PaintJoin::Round);
        Self {
            target,
            width: sanitize_dim(target.width()),
            height: sanitize_dim(target.height()),
            paint,
            path_builder: PathBuilder::new(),
            drawn: false,
        }
    }
}

impl CanvasSink for SkiaCanvasSink<'_> {
    #[inline]
    fn clear(&mut self, color: ColorRgba) {
        if self.width <= 0.0 || self.height <= 0.0 {
            return;
        }
        // `Clear` / `Src` must replace only this canvas's own pixels (matching
        // `WebCanvas2dSink`). Over nothing drawn yet that equals a `SrcOver` fill; after earlier
        // draws a non-opaque clear isolates the recording into its own layer (an opaque `Src`
        // fill equals `SrcOver` and needs none).
        let blend = if !(self.drawn || self.target.has_content()) || color.a == 255 {
            if color.a == 0 {
                return;
            }
            BlendMode::SrcOver
        } else {
            self.target.isolate();
            if color.a == 0 {
                BlendMode::Clear
            } else {
                BlendMode::Src
            }
        };
        self.drawn = true;
        let canvas = self.target.canvas();
        let bounds = Rect::from_xywh(0.0, 0.0, self.width, self.height);
        self.paint.set_style(PaintStyle::Fill);
        self.paint.set_blend_mode(blend);
        self.paint.set_color(to_skia_color(color));
        canvas.draw_rect(bounds, &self.paint);
        self.paint.set_blend_mode(BlendMode::SrcOver);
    }

    #[inline]
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        self.drawn = true;
        self.paint.set_style(PaintStyle::Fill);
        self.paint.set_color(to_skia_color(color));
        self.target
            .canvas()
            .draw_rect(Rect::from_xywh(x, y, w, h), &self.paint);
    }

    #[inline]
    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        self.drawn = true;
        self.paint.set_style(PaintStyle::Fill);
        self.paint.set_color(to_skia_color(color));
        let rect = Rect::from_xywh(x, y, w, h);
        if radius <= 0.0 {
            self.target.canvas().draw_rect(rect, &self.paint);
        } else {
            let rrect = RRect::new_rect_xy(rect, radius, radius);
            self.target.canvas().draw_rrect(rrect, &self.paint);
        }
    }

    #[inline]
    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        self.drawn = true;
        self.paint.set_style(PaintStyle::Fill);
        self.paint.set_color(to_skia_color(color));
        self.target
            .canvas()
            .draw_circle((cx, cy), radius, &self.paint);
    }

    #[inline]
    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        self.drawn = true;
        self.paint.set_style(PaintStyle::Stroke);
        self.paint.set_stroke_width(width);
        self.paint.set_color(to_skia_color(color));
        self.target
            .canvas()
            .draw_line((x0, y0), (x1, y1), &self.paint);
    }

    #[inline]
    fn stroke_polyline(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        self.drawn = true;
        if points.len() == 1 {
            if let Some((px, py)) = points.get(0) {
                self.paint.set_style(PaintStyle::Fill);
                self.paint.set_color(to_skia_color(color));
                self.target
                    .canvas()
                    .draw_circle((px, py), (width * 0.5).max(0.5), &self.paint);
            }
            return;
        }
        self.paint.set_style(PaintStyle::Stroke);
        self.paint.set_stroke_width(width);
        self.paint.set_color(to_skia_color(color));

        // Opaque polylines emit zero-alloc round-capped segments directly onto `skia_safe::Canvas`;
        // translucent polylines reuse `path_builder` to avoid double-blending at interior vertices.
        if color.a == 255 {
            let mut iter = points.iter();
            if let Some(mut prev) = iter.next() {
                for cur in iter {
                    self.target.canvas().draw_line(prev, cur, &self.paint);
                    prev = cur;
                }
            }
        } else {
            let mut iter = points.iter();
            if let Some(first) = iter.next() {
                self.path_builder.reset();
                self.path_builder.move_to(first);
                for pt in iter {
                    self.path_builder.line_to(pt);
                }
                let path = self.path_builder.snapshot();
                self.target.canvas().draw_path(&path, &self.paint);
            }
        }
    }

    #[inline]
    fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.target.canvas().save();
        self.target.canvas().clip_rect(
            Rect::from_xywh(x, y, w, h),
            Some(ClipOp::Intersect),
            Some(true),
        );
    }

    #[inline]
    fn pop_clip(&mut self) {
        self.target.canvas().restore();
    }
}

/// Guarded [`CanvasPainter`] emitting native Skia draw calls onto a [`PluginCanvas`].
pub struct SkiaCanvasPainter<'a> {
    inner: GuardedPainter<SkiaCanvasSink<'a>>,
}

impl<'a> SkiaCanvasPainter<'a> {
    /// Wraps `target`; returns the painter and the logical paint size closures receive.
    #[inline]
    pub fn new(target: &'a PluginCanvas<'a>) -> (Self, CanvasPaintSize) {
        let sink = SkiaCanvasSink::new(target);
        let size = CanvasPaintSize::new(sink.width, sink.height);
        (
            Self {
                inner: GuardedPainter::new(sink),
            },
            size,
        )
    }
}

impl CanvasPainter for SkiaCanvasPainter<'_> {
    #[inline]
    fn clear(&mut self, color: ColorRgba) {
        self.inner.clear(color);
    }

    #[inline]
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        self.inner.fill_rect(x, y, w, h, color);
    }

    #[inline]
    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: ColorRgba) {
        self.inner.fill_rounded_rect(x, y, w, h, radius, color);
    }

    #[inline]
    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        self.inner.fill_circle(cx, cy, radius, color);
    }

    #[inline]
    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        self.inner.stroke_line(x0, y0, x1, y1, width, color);
    }

    #[inline]
    fn stroke_polyline_points(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        self.inner.stroke_polyline_points(points, width, color);
    }

    #[inline]
    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: ColorRgba) {
        self.inner.stroke_polyline(points, width, color);
    }

    #[inline]
    fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.inner.clip_rect(x, y, w, h);
    }

    #[inline]
    fn restore_clip(&mut self) {
        self.inner.restore_clip();
    }
}
