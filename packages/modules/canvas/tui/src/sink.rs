//! Post-sanitization [`CanvasSink`] implementation over `tiny_skia::PixmapMut`.

use nativeview_abi::ColorRgba;
use nativeview_canvas::{CanvasSink, PolylinePoints, MAX_CLIP_DEPTH};
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, PixmapMut,
    PremultipliedColorU8, Rect, Shader, Stroke, Transform,
};

/// Cubic Bézier quarter-circle approximation constant (`4 * (sqrt(2) - 1) / 3`).
const KAPPA: f32 = 0.552_284_8;

#[inline]
fn to_skia_color(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

#[inline]
fn solid_paint(color: ColorRgba, blend_mode: BlendMode) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(to_skia_color(color)),
        blend_mode,
        anti_alias: true,
        force_hq_pipeline: false,
        ..Paint::default()
    }
}

/// [`CanvasSink`] rendering logical-coordinate canvas ops onto a `tiny-skia` [`PixmapMut`].
pub struct TinySkiaCanvasSink<'a> {
    pixmap: PixmapMut<'a>,
    logical_w: f32,
    logical_h: f32,
    transform: Transform,
    clip_rects: [(f32, f32, f32, f32); MAX_CLIP_DEPTH],
    clip_len: usize,
    active_mask: Option<Mask>,
    mask_dirty: bool,
}

impl<'a> TinySkiaCanvasSink<'a> {
    /// Creates a new sink targeting `pixmap` from logical dimensions `(logical_w, logical_h)`.
    #[must_use]
    pub fn new(pixmap: PixmapMut<'a>, logical_w: f32, logical_h: f32) -> Self {
        let lw = if logical_w.is_finite() && logical_w > 0.0 {
            logical_w
        } else {
            pixmap.width() as f32
        };
        let lh = if logical_h.is_finite() && logical_h > 0.0 {
            logical_h
        } else {
            pixmap.height() as f32
        };
        let sx = (pixmap.width() as f32) / lw.max(1e-3);
        let sy = (pixmap.height() as f32) / lh.max(1e-3);
        Self {
            pixmap,
            logical_w: lw,
            logical_h: lh,
            transform: Transform::from_scale(sx, sy),
            clip_rects: [(0.0, 0.0, 0.0, 0.0); MAX_CLIP_DEPTH],
            clip_len: 0,
            active_mask: None,
            mask_dirty: false,
        }
    }

    fn ensure_mask(&mut self) {
        if !self.mask_dirty {
            return;
        }
        self.mask_dirty = false;
        if self.clip_len == 0 {
            self.active_mask = None;
            return;
        }

        // Intersect all active axis-aligned logical clip rects into one rect before filling a mask.
        let mut x0 = 0.0f32;
        let mut y0 = 0.0f32;
        let mut x1 = self.logical_w;
        let mut y1 = self.logical_h;
        for &(cx, cy, cw, ch) in &self.clip_rects[..self.clip_len] {
            x0 = x0.max(cx);
            y0 = y0.max(cy);
            x1 = x1.min(cx + cw);
            y1 = y1.min(cy + ch);
        }

        let Some(mut mask) = Mask::new(self.pixmap.width(), self.pixmap.height()) else {
            self.active_mask = None;
            return;
        };
        if x1 > x0
            && y1 > y0
            && let Some(rect) = Rect::from_ltrb(x0, y0, x1, y1)
        {
            let path = PathBuilder::from_rect(rect);
            mask.fill_path(&path, FillRule::Winding, false, self.transform);
        }
        self.active_mask = Some(mask);
    }
}

impl CanvasSink for TinySkiaCanvasSink<'_> {
    fn clear(&mut self, color: ColorRgba) {
        if self.clip_len == 0 {
            self.pixmap.fill(to_skia_color(color));
            return;
        }
        self.ensure_mask();
        let Some(rect) = Rect::from_xywh(0.0, 0.0, self.logical_w, self.logical_h) else {
            return;
        };
        let path = PathBuilder::from_rect(rect);
        let paint = solid_paint(color, BlendMode::Source);
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            self.transform,
            self.active_mask.as_ref(),
        );
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        self.ensure_mask();
        let paint = solid_paint(color, BlendMode::SourceOver);
        let path = PathBuilder::from_rect(rect);
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            self.transform,
            self.active_mask.as_ref(),
        );
    }

    fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: ColorRgba,
    ) {
        if color.a == 0 {
            return;
        }
        let r = radius.min(w * 0.5).min(h * 0.5);
        if r <= 1e-4 {
            self.fill_rect(x, y, w, h, color);
            return;
        }
        let Some(path) = rounded_rect_path(x, y, w, h, r) else {
            return;
        };
        self.ensure_mask();
        let paint = solid_paint(color, BlendMode::SourceOver);
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            self.transform,
            self.active_mask.as_ref(),
        );
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        let Some(path) = PathBuilder::from_circle(cx, cy, radius) else {
            return;
        };
        self.ensure_mask();
        let paint = solid_paint(color, BlendMode::SourceOver);
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            self.transform,
            self.active_mask.as_ref(),
        );
    }

    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        let Some(path) = pb.finish() else {
            return;
        };
        self.ensure_mask();
        let paint = solid_paint(color, BlendMode::SourceOver);
        let stroke = Stroke {
            width,
            miter_limit: 4.0,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            dash: None,
        };
        self.pixmap.stroke_path(
            &path,
            &paint,
            &stroke,
            self.transform,
            self.active_mask.as_ref(),
        );
    }

    fn stroke_polyline(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        if color.a == 0 || points.is_empty() {
            return;
        }
        if points.len() == 1 {
            if let Some((px, py)) = points.get(0) {
                self.fill_circle(px, py, (width * 0.5).max(0.5), color);
            }
            return;
        }
        let mut pb = PathBuilder::new();
        let mut iter = points.iter();
        let Some((x0, y0)) = iter.next() else {
            return;
        };
        pb.move_to(x0, y0);
        for (px, py) in iter {
            pb.line_to(px, py);
        }
        let Some(path) = pb.finish() else {
            return;
        };
        self.ensure_mask();
        let paint = solid_paint(color, BlendMode::SourceOver);
        let stroke = Stroke {
            width,
            miter_limit: 4.0,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            dash: None,
        };
        self.pixmap.stroke_path(
            &path,
            &paint,
            &stroke,
            self.transform,
            self.active_mask.as_ref(),
        );
    }

    fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.clip_len < MAX_CLIP_DEPTH {
            self.clip_rects[self.clip_len] = (x, y, w, h);
            self.clip_len += 1;
            self.mask_dirty = true;
        }
    }

    fn pop_clip(&mut self) {
        if self.clip_len > 0 {
            self.clip_len -= 1;
            self.mask_dirty = true;
        }
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let k = r * KAPPA;
    let x1 = x + w;
    let y1 = y + h;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x1 - r, y);
    pb.cubic_to(x1 - r + k, y, x1, y + r - k, x1, y + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x + r, y1);
    pb.cubic_to(x + r - k, y1, x, y1 - r + k, x, y1 - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Converts premultiplied RGBA8 `tiny-skia` pixels into straight-alpha RGBA8 bytes inside `dst`.
pub(crate) fn demultiply_pixmap_into(src: &[u8], dst: &mut [u8]) {
    let (src_px, _) = src.as_chunks::<4>();
    let (dst_px, _) = dst.as_chunks_mut::<4>();
    for (s, d) in src_px.iter().zip(dst_px.iter_mut()) {
        let a = s[3];
        if a == 0 {
            *d = [0, 0, 0, 0];
        } else if a == 255 {
            *d = *s;
        } else if let Some(pm) = PremultipliedColorU8::from_rgba(s[0], s[1], s[2], a) {
            let c = pm.demultiply();
            *d = [c.red(), c.green(), c.blue(), c.alpha()];
        } else {
            *d = [s[0].min(a), s[1].min(a), s[2].min(a), a];
        }
    }
}
