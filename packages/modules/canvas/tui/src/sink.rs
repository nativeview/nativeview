//! Post-sanitization [`CanvasSink`] implementation over `tiny_skia::PixmapMut`.

use nativeview_abi::ColorRgba;
use nativeview_canvas::{CanvasSink, PolylinePoints, MAX_CLIP_DEPTH};
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, PixmapMut, Rect,
    Shader, Stroke, Transform,
};

/// Cubic Bézier quarter-circle approximation constant (`4 * (sqrt(2) - 1) / 3`).
const KAPPA: f32 = 0.552_284_8;

#[inline]
fn solid_paint(color: ColorRgba, blend_mode: BlendMode) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(Color::from_rgba8(color.r, color.g, color.b, color.a)),
        blend_mode,
        anti_alias: true,
        force_hq_pipeline: false,
        ..Paint::default()
    }
}

enum MaskSlot<'a> {
    Owned(Option<Mask>),
    Borrowed(&'a mut Option<Mask>),
}

impl MaskSlot<'_> {
    #[inline]
    fn as_ref(&self) -> Option<&Mask> {
        match self {
            Self::Owned(m) => m.as_ref(),
            Self::Borrowed(m) => m.as_ref(),
        }
    }

    #[inline]
    fn as_mut(&mut self) -> &mut Option<Mask> {
        match self {
            Self::Owned(m) => m,
            Self::Borrowed(m) => m,
        }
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
    mask_slot: MaskSlot<'a>,
    mask_active: bool,
    mask_dirty: bool,
}

impl<'a> TinySkiaCanvasSink<'a> {
    /// Creates a new sink targeting `pixmap` from logical dimensions `(logical_w, logical_h)`.
    #[must_use]
    pub fn new(pixmap: PixmapMut<'a>, logical_w: f32, logical_h: f32) -> Self {
        Self::new_inner(pixmap, logical_w, logical_h, MaskSlot::Owned(None))
    }

    /// Creates a new sink reusing a caller-owned `mask_scratch` across frames so `clip_rect` /
    /// `restore_clip` perform zero heap allocations once warm.
    #[must_use]
    pub fn with_mask_scratch(
        pixmap: PixmapMut<'a>,
        logical_w: f32,
        logical_h: f32,
        mask_scratch: &'a mut Option<Mask>,
    ) -> Self {
        Self::new_inner(pixmap, logical_w, logical_h, MaskSlot::Borrowed(mask_scratch))
    }

    fn new_inner(
        pixmap: PixmapMut<'a>,
        logical_w: f32,
        logical_h: f32,
        mask_slot: MaskSlot<'a>,
    ) -> Self {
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
            mask_slot,
            mask_active: false,
            mask_dirty: false,
        }
    }

    #[inline]
    fn intersected_clip_bounds(&self) -> (f32, f32, f32, f32) {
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
        (x0, y0, x1, y1)
    }

    fn ensure_mask(&mut self) {
        if !self.mask_dirty {
            return;
        }
        self.mask_dirty = false;
        if self.clip_len == 0 {
            self.mask_active = false;
            return;
        }

        let (x0, y0, x1, y1) = self.intersected_clip_bounds();
        let w = self.pixmap.width();
        let h = self.pixmap.height();
        let slot = self.mask_slot.as_mut();
        let need_new = slot.as_ref().is_none_or(|m| m.width() != w || m.height() != h);
        if need_new {
            *slot = Mask::new(w, h);
        } else if let Some(m) = slot.as_mut() {
            m.data_mut().fill(0);
        }
        let Some(mask) = slot.as_mut() else {
            self.mask_active = false;
            return;
        };
        if x1 > x0
            && y1 > y0
            && let Some(rect) = Rect::from_ltrb(x0, y0, x1, y1)
        {
            let path = PathBuilder::from_rect(rect);
            mask.fill_path(&path, FillRule::Winding, false, self.transform);
        }
        self.mask_active = true;
    }
}

impl CanvasSink for TinySkiaCanvasSink<'_> {
    fn clear(&mut self, color: ColorRgba) {
        if self.clip_len == 0 {
            self.pixmap
                .fill(Color::from_rgba8(color.r, color.g, color.b, color.a));
            return;
        }
        let (x0, y0, x1, y1) = self.intersected_clip_bounds();
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        fill_premul_rect(&mut self.pixmap, self.transform, x0, y0, x1, y1, color, true);
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        if color.a == 0 {
            return;
        }
        let (rx0, ry0, rx1, ry1) = if self.clip_len > 0 {
            let (cx0, cy0, cx1, cy1) = self.intersected_clip_bounds();
            (x.max(cx0), y.max(cy0), (x + w).min(cx1), (y + h).min(cy1))
        } else {
            (x, y, x + w, y + h)
        };
        if rx1 <= rx0 || ry1 <= ry0 {
            return;
        }
        fill_premul_rect(&mut self.pixmap, self.transform, rx0, ry0, rx1, ry1, color, false);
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
        let mask = self.mask_active.then(|| self.mask_slot.as_ref()).flatten();
        self.pixmap
            .fill_path(&path, &paint, FillRule::Winding, self.transform, mask);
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
        let mask = self.mask_active.then(|| self.mask_slot.as_ref()).flatten();
        self.pixmap
            .fill_path(&path, &paint, FillRule::Winding, self.transform, mask);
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
        let mask = self.mask_active.then(|| self.mask_slot.as_ref()).flatten();
        self.pixmap
            .stroke_path(&path, &paint, &stroke, self.transform, mask);
    }

    fn stroke_polyline(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        if color.a == 0 || points.is_empty() {
            return;
        }
        if points.len() == 1 {
            if let Some((px, py)) = points.get(0) {
                let r = width * 0.5;
                if r.is_finite() && r > 0.0 {
                    self.fill_circle(px, py, r, color);
                }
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
        let mask = self.mask_active.then(|| self.mask_slot.as_ref()).flatten();
        self.pixmap
            .stroke_path(&path, &paint, &stroke, self.transform, mask);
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

/// Zero-allocation axis-aligned solid rectangle fill directly onto a premultiplied `PixmapMut`
/// with exact box-filter sub-pixel edge coverage.
#[allow(clippy::too_many_arguments)]
fn fill_premul_rect(
    pixmap: &mut PixmapMut<'_>,
    transform: Transform,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: ColorRgba,
    replace_source: bool,
) {
    let w = pixmap.width();
    let h = pixmap.height();
    let fx0 = (x0 * transform.sx + transform.tx).clamp(0.0, w as f32);
    let fy0 = (y0 * transform.sy + transform.ty).clamp(0.0, h as f32);
    let fx1 = (x1 * transform.sx + transform.tx).clamp(0.0, w as f32);
    let fy1 = (y1 * transform.sy + transform.ty).clamp(0.0, h as f32);
    if fx1 <= fx0 || fy1 <= fy0 {
        return;
    }

    let px0 = fx0.floor() as u32;
    let py0 = fy0.floor() as u32;
    let px1 = (fx1.ceil() as u32).min(w);
    let py1 = (fy1.ceil() as u32).min(h);
    let pa = u32::from(color.a);
    let pr = (u32::from(color.r) * pa + 127) / 255;
    let pg = (u32::from(color.g) * pa + 127) / 255;
    let pb = (u32::from(color.b) * pa + 127) / 255;

    let stride = (w as usize) * 4;
    let data = pixmap.data_mut();
    for py in py0..py1 {
        let cy = (((py + 1) as f32).min(fy1) - (py as f32).max(fy0)).clamp(0.0, 1.0);
        let row_off = (py as usize) * stride;
        for px in px0..px1 {
            let cx = (((px + 1) as f32).min(fx1) - (px as f32).max(fx0)).clamp(0.0, 1.0);
            let cov = (cx * cy * 255.0).round() as u32;
            if cov == 0 {
                continue;
            }
            let off = row_off + (px as usize) * 4;
            if replace_source && cov == 255 {
                data[off] = pr as u8;
                data[off + 1] = pg as u8;
                data[off + 2] = pb as u8;
                data[off + 3] = pa as u8;
                continue;
            }
            let sa = (pa * cov + 127) / 255;
            let sr = (pr * cov + 127) / 255;
            let sg = (pg * cov + 127) / 255;
            let sb = (pb * cov + 127) / 255;
            if replace_source {
                let inv = 255 - cov;
                data[off] = (sr + (u32::from(data[off]) * inv + 127) / 255).min(255) as u8;
                data[off + 1] = (sg + (u32::from(data[off + 1]) * inv + 127) / 255).min(255) as u8;
                data[off + 2] = (sb + (u32::from(data[off + 2]) * inv + 127) / 255).min(255) as u8;
                data[off + 3] = (sa + (u32::from(data[off + 3]) * inv + 127) / 255).min(255) as u8;
            } else {
                let inv = 255 - sa;
                data[off] = (sr + (u32::from(data[off]) * inv + 127) / 255).min(255) as u8;
                data[off + 1] = (sg + (u32::from(data[off + 1]) * inv + 127) / 255).min(255) as u8;
                data[off + 2] = (sb + (u32::from(data[off + 2]) * inv + 127) / 255).min(255) as u8;
                data[off + 3] = (sa + (u32::from(data[off + 3]) * inv + 127) / 255).min(255) as u8;
            }
        }
    }
}
