//! Cross-platform `Canvas` bitmap readback (`to_blob` / `encode`) types, backend seam, and
//! pure-Rust software [`DrawList`] RGBA8888 rasterizer fallback.

use core::fmt;

use nativeview_abi::{ColorRgba, NodeId};

use crate::draw_list::DrawList;
use crate::painter::{CanvasSink, GuardedPainter};
use crate::polyline::PolylinePoints;

/// Output image format for [`CanvasReadbackOptions`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CanvasReadbackFormat {
    /// Lossless PNG (`image/png`).
    #[default]
    Png,
    /// Lossy JPEG (`image/jpeg`).
    Jpeg,
    /// WebP (`image/webp`).
    Webp,
}

impl CanvasReadbackFormat {
    /// Canonical MIME type string.
    #[inline]
    #[must_use]
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
}

/// Options controlling [`Canvas`] bitmap readback and encoding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasReadbackOptions {
    /// Target encoded format (`Png`, `Jpeg`, or `Webp`).
    pub format: CanvasReadbackFormat,
    /// Encoder quality (`1..=100`, default `90`; ignored for PNG).
    pub quality: u8,
    /// Pixel scale multiplier (`>= 0.25`, default `1.0`).
    pub scale: f32,
    /// Optional hard byte ceiling enforced by quality search / downscaling.
    pub max_bytes: Option<usize>,
    /// Minimum lossy quality during `max_bytes` search (default `25`).
    pub min_quality: u8,
    /// Background clear color before painting canvas ops (default transparent).
    pub background: ColorRgba,
}

impl CanvasReadbackOptions {
    /// Background actually cleared beneath canvas content: JPEG has no alpha channel, so a
    /// translucent [`Self::background`] is flattened onto opaque white before painting.
    #[must_use]
    pub const fn effective_background(&self) -> ColorRgba {
        match self.format {
            CanvasReadbackFormat::Jpeg if self.background.a < 255 => {
                self.background.flatten_onto(ColorRgba::WHITE)
            }
            _ => self.background,
        }
    }
}

impl Default for CanvasReadbackOptions {
    fn default() -> Self {
        Self {
            format: CanvasReadbackFormat::Png,
            quality: 90,
            scale: 1.0,
            max_bytes: None,
            min_quality: 25,
            background: ColorRgba::TRANSPARENT,
        }
    }
}

/// Encoded bitmap output returned by `Canvas` readback (`to_blob`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasReadbackResult {
    /// Physical pixel width of the encoded bitmap.
    pub width: u32,
    /// Physical pixel height of the encoded bitmap.
    pub height: u32,
    /// Output format.
    pub format: CanvasReadbackFormat,
    /// Canonical MIME type.
    pub mime_type: &'static str,
    /// Effective quality used (`1..=100`).
    pub quality: u8,
    /// Encoded file bytes.
    pub bytes: Vec<u8>,
}

/// Errors produced by `Canvas` bitmap readback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasReadbackError {
    /// Target canvas node does not exist or has no `nv.canvas` row.
    NodeNotFound(NodeId),
    /// Requested canvas readback dimensions are zero or exceed bounds (`<= 8192` per axis and
    /// [`MAX_CANVAS_READBACK_BYTES`] total RGBA8888).
    InvalidDimensions {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// Encoded output exceeded `max_bytes` even at minimum quality.
    SizeBoundExceeded {
        /// Smallest achieved size in bytes.
        actual: usize,
        /// Configured ceiling in bytes.
        limit: usize,
    },
    /// Platform encoder or surface readback error.
    EncodeFailed(String),
}

impl fmt::Display for CanvasReadbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeNotFound(id) => write!(f, "canvas node {:?} not found", id),
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid canvas readback dimensions {width}x{height}")
            }
            Self::SizeBoundExceeded { actual, limit } => {
                write!(f, "canvas readback size {actual} exceeds limit {limit}")
            }
            Self::EncodeFailed(msg) => write!(f, "canvas readback failed: {msg}"),
        }
    }
}

impl std::error::Error for CanvasReadbackError {}

/// Platform-neutral seam implemented by Skia (`CanvasSkiaSystem`), Web (`CanvasWebSystem`), and
/// native hosts to read back a [`crate::Canvas`] node as encoded image bytes (`to_blob`).
pub trait CanvasReadbackBackend {
    /// Captures and encodes `node` at logical `(width, height)` according to `options`.
    fn to_blob(
        &self,
        node: NodeId,
        width: u32,
        height: u32,
        options: CanvasReadbackOptions,
    ) -> Result<CanvasReadbackResult, CanvasReadbackError>;
}

/// Maximum readback physical dimension along either axis (`8192`).
pub const MAX_CANVAS_READBACK_DIM: u32 = 8_192;

/// Maximum total RGBA8888 readback buffer size in bytes (64 MiB).
pub const MAX_CANVAS_READBACK_BYTES: u64 = 64 * 1024 * 1024;

/// Resolves physical readback dimensions from logical `(width, height)` and `scale`, rejecting
/// sizes beyond [`MAX_CANVAS_READBACK_DIM`] per axis or [`MAX_CANVAS_READBACK_BYTES`] in total.
pub fn resolve_readback_size(
    width: u32,
    height: u32,
    scale: f32,
) -> Result<(u32, u32, f32), CanvasReadbackError> {
    if width == 0 || height == 0 {
        return Err(CanvasReadbackError::InvalidDimensions { width, height });
    }
    let s = if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.25, 8.0)
    } else {
        1.0
    };
    let pw = ((width as f32) * s).round() as u32;
    let ph = ((height as f32) * s).round() as u32;
    let within_budget = u64::from(pw)
        .checked_mul(u64::from(ph))
        .and_then(|p| p.checked_mul(4))
        .is_some_and(|bytes| bytes <= MAX_CANVAS_READBACK_BYTES);
    if pw == 0
        || ph == 0
        || pw > MAX_CANVAS_READBACK_DIM
        || ph > MAX_CANVAS_READBACK_DIM
        || !within_budget
    {
        return Err(CanvasReadbackError::InvalidDimensions {
            width: pw,
            height: ph,
        });
    }
    Ok((pw, ph, s))
}

/// Shared size-bounded quality-search helper used by Skia, Web, and native canvas readback
/// adapters (zero candidate buffer cloning, reports the encoder's actual returned format/MIME).
pub fn encode_bounded_canvas_blob(
    width: u32,
    height: u32,
    options: CanvasReadbackOptions,
    mut encode_at: impl FnMut(u8) -> Result<(CanvasReadbackFormat, Vec<u8>), CanvasReadbackError>,
) -> Result<CanvasReadbackResult, CanvasReadbackError> {
    if width == 0 || height == 0 {
        return Err(CanvasReadbackError::InvalidDimensions { width, height });
    }
    let init_q = options.quality.clamp(1, 100);
    let (actual_fmt, first) = encode_at(init_q)?;
    let Some(limit) = options.max_bytes else {
        return Ok(CanvasReadbackResult {
            width,
            height,
            format: actual_fmt,
            mime_type: actual_fmt.mime_type(),
            quality: init_q,
            bytes: first,
        });
    };
    if first.len() <= limit {
        return Ok(CanvasReadbackResult {
            width,
            height,
            format: actual_fmt,
            mime_type: actual_fmt.mime_type(),
            quality: init_q,
            bytes: first,
        });
    }
    let mut smallest_len = first.len();
    drop(first);
    if actual_fmt != CanvasReadbackFormat::Png {
        let min_q = options.min_quality.clamp(1, init_q);
        let mut lo = min_q;
        let mut hi = init_q.saturating_sub(1);
        let mut best: Option<(u8, CanvasReadbackFormat, Vec<u8>)> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let (cand_fmt, cand) = encode_at(mid)?;
            smallest_len = smallest_len.min(cand.len());
            if cand.len() <= limit {
                best = Some((mid, cand_fmt, cand));
                if mid == hi {
                    break;
                }
                lo = mid + 1;
            } else {
                if mid == 0 || mid == lo {
                    break;
                }
                hi = mid - 1;
            }
        }
        if let Some((q, fmt, bytes)) = best {
            return Ok(CanvasReadbackResult {
                width,
                height,
                format: fmt,
                mime_type: fmt.mime_type(),
                quality: q,
                bytes,
            });
        }
    }
    Err(CanvasReadbackError::SizeBoundExceeded {
        actual: smallest_len,
        limit,
    })
}

/// Pure-Rust software rasterizer for recorded [`DrawList`] streams returning straight-alpha
/// RGBA8888 pixels (`pw * ph * 4`), usable on headless / non-Skia hosts.
pub fn rasterize_draw_list_rgba(
    draw_list: &DrawList,
    width: u32,
    height: u32,
    scale: f32,
    background: ColorRgba,
) -> Result<(u32, u32, Vec<u8>), CanvasReadbackError> {
    let (pw, ph, s) = resolve_readback_size(width, height, scale)?;
    let mut sink = SoftwareCanvasSink::new(pw, ph, s, background);
    {
        let mut painter = GuardedPainter::new(&mut sink);
        draw_list.replay(&mut painter);
    }
    Ok((pw, ph, sink.rgba))
}

struct SoftwareCanvasSink {
    width: u32,
    height: u32,
    scale: f32,
    rgba: Vec<u8>,
    clip_stack: Vec<(i32, i32, i32, i32)>,
}

impl SoftwareCanvasSink {
    fn new(width: u32, height: u32, scale: f32, background: ColorRgba) -> Self {
        let len = (width as usize) * (height as usize) * 4;
        let mut rgba = vec![0u8; len];
        if background.a > 0 {
            for px in rgba.as_chunks_mut::<4>().0 {
                px[0] = background.r;
                px[1] = background.g;
                px[2] = background.b;
                px[3] = background.a;
            }
        }
        Self {
            width,
            height,
            scale,
            rgba,
            clip_stack: vec![(0, 0, width as i32, height as i32)],
        }
    }

    #[inline]
    fn active_clip(&self) -> (i32, i32, i32, i32) {
        self.clip_stack
            .last()
            .copied()
            .unwrap_or((0, 0, self.width as i32, self.height as i32))
    }

    #[inline]
    fn blend_pixel(&mut self, x: i32, y: i32, color: ColorRgba) {
        let (cx0, cy0, cx1, cy1) = self.active_clip();
        if x < cx0 || x >= cx1 || y < cy0 || y >= cy1 || color.a == 0 {
            return;
        }
        let off = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if color.a == 255 {
            self.rgba[off] = color.r;
            self.rgba[off + 1] = color.g;
            self.rgba[off + 2] = color.b;
            self.rgba[off + 3] = 255;
            return;
        }
        let sa = f32::from(color.a) / 255.0;
        let da = f32::from(self.rgba[off + 3]) / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 1e-6 {
            return;
        }
        let inv = 1.0 / out_a;
        self.rgba[off] = ((f32::from(color.r) * sa + f32::from(self.rgba[off]) * da * (1.0 - sa)) * inv)
            .round()
            .clamp(0.0, 255.0) as u8;
        self.rgba[off + 1] = ((f32::from(color.g) * sa + f32::from(self.rgba[off + 1]) * da * (1.0 - sa)) * inv)
            .round()
            .clamp(0.0, 255.0) as u8;
        self.rgba[off + 2] = ((f32::from(color.b) * sa + f32::from(self.rgba[off + 2]) * da * (1.0 - sa)) * inv)
            .round()
            .clamp(0.0, 255.0) as u8;
        self.rgba[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    fn draw_segment(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        let s = self.scale;
        let (ax, ay, bx, by) = (x0 * s, y0 * s, x1 * s, y1 * s);
        let rad = (width * s * 0.5).max(0.5);
        let (cx0, cy0, cx1, cy1) = self.active_clip();
        let min_x = (ax.min(bx) - rad).floor().max(cx0 as f32) as i32;
        let max_x = (ax.max(bx) + rad).ceil().min(cx1 as f32) as i32;
        let min_y = (ay.min(by) - rad).floor().max(cy0 as f32) as i32;
        let max_y = (ay.max(by) + rad).ceil().min(cy1 as f32) as i32;
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let rad_sq = rad * rad;
        for py in min_y..max_y {
            let fy = py as f32 + 0.5;
            for px in min_x..max_x {
                let fx = px as f32 + 0.5;
                let t = if len_sq > 1e-6 {
                    (((fx - ax) * dx + (fy - ay) * dy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let proj_x = ax + dx * t;
                let proj_y = ay + dy * t;
                let dist_sq = (fx - proj_x) * (fx - proj_x) + (fy - proj_y) * (fy - proj_y);
                if dist_sq <= rad_sq {
                    self.blend_pixel(px, py, color);
                }
            }
        }
    }
}

impl CanvasSink for SoftwareCanvasSink {
    fn clear(&mut self, color: ColorRgba) {
        let (cx0, cy0, cx1, cy1) = self.active_clip();
        let w = self.width as usize;
        for py in cy0.max(0)..cy1.min(self.height as i32) {
            let row = (py as usize) * w;
            for px in cx0.max(0)..cx1.min(self.width as i32) {
                let off = (row + (px as usize)) * 4;
                self.rgba[off] = color.r;
                self.rgba[off + 1] = color.g;
                self.rgba[off + 2] = color.b;
                self.rgba[off + 3] = color.a;
            }
        }
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        let s = self.scale;
        let (cx0, cy0, cx1, cy1) = self.active_clip();
        let x0 = (x * s).floor().max(cx0 as f32) as i32;
        let y0 = (y * s).floor().max(cy0 as f32) as i32;
        let x1 = ((x + w) * s).ceil().min(cx1 as f32) as i32;
        let y1 = ((y + h) * s).ceil().min(cy1 as f32) as i32;
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel(px, py, color);
            }
        }
    }

    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: ColorRgba) {
        if radius <= 0.0 {
            self.fill_rect(x, y, w, h, color);
            return;
        }
        let s = self.scale;
        let (rx, ry, rw, rh) = (x * s, y * s, w * s, h * s);
        let r = (radius * s).min(rw * 0.5).min(rh * 0.5);
        let (cx0, cy0, cx1, cy1) = self.active_clip();
        let x0 = rx.floor().max(cx0 as f32) as i32;
        let y0 = ry.floor().max(cy0 as f32) as i32;
        let x1 = (rx + rw).ceil().min(cx1 as f32) as i32;
        let y1 = (ry + rh).ceil().min(cy1 as f32) as i32;
        let ix0 = rx + r;
        let iy0 = ry + r;
        let ix1 = rx + rw - r;
        let iy1 = ry + rh - r;
        let r_sq = r * r;
        for py in y0..y1 {
            let fy = py as f32 + 0.5;
            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let dx = if fx < ix0 {
                    ix0 - fx
                } else if fx > ix1 {
                    fx - ix1
                } else {
                    0.0
                };
                let dy = if fy < iy0 {
                    iy0 - fy
                } else if fy > iy1 {
                    fy - iy1
                } else {
                    0.0
                };
                if dx * dx + dy * dy <= r_sq {
                    self.blend_pixel(px, py, color);
                }
            }
        }
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        let s = self.scale;
        let (fcx, fcy, fr) = (cx * s, cy * s, radius * s);
        let (cx0, cy0, cx1, cy1) = self.active_clip();
        let x0 = (fcx - fr).floor().max(cx0 as f32) as i32;
        let y0 = (fcy - fr).floor().max(cy0 as f32) as i32;
        let x1 = (fcx + fr).ceil().min(cx1 as f32) as i32;
        let y1 = (fcy + fr).ceil().min(cy1 as f32) as i32;
        let r_sq = fr * fr;
        for py in y0..y1 {
            let dy = py as f32 + 0.5 - fcy;
            for px in x0..x1 {
                let dx = px as f32 + 0.5 - fcx;
                if dx * dx + dy * dy <= r_sq {
                    self.blend_pixel(px, py, color);
                }
            }
        }
    }

    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: ColorRgba) {
        self.draw_segment(x0, y0, x1, y1, width, color);
    }

    fn stroke_polyline(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
        if points.len() == 1 {
            if let Some((px, py)) = points.get(0) {
                self.fill_circle(px, py, (width * 0.5).max(0.5), color);
            }
            return;
        }
        let mut iter = points.iter();
        if let Some(mut prev) = iter.next() {
            for cur in iter {
                self.draw_segment(prev.0, prev.1, cur.0, cur.1, width, color);
                prev = cur;
            }
        }
    }

    fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let s = self.scale;
        let (px0, py0, px1, py1) = self.active_clip();
        let nx0 = ((x * s).floor() as i32).max(px0);
        let ny0 = ((y * s).floor() as i32).max(py0);
        let nx1 = (((x + w) * s).ceil() as i32).min(px1).max(nx0);
        let ny1 = (((y + h) * s).ceil() as i32).min(py1).max(ny0);
        self.clip_stack.push((nx0, ny0, nx1, ny1));
    }

    fn pop_clip(&mut self) {
        if self.clip_stack.len() > 1 {
            self.clip_stack.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readback_size_enforces_total_byte_budget_with_checked_math() {
        assert_eq!(resolve_readback_size(4096, 4096, 1.0), Ok((4096, 4096, 1.0)));
        for (w, h, s) in [(4097, 4096, 1.0), (8192, 8192, 1.0), (2048, 2048, 4.0), (8192, 2049, 1.0)] {
            assert!(
                matches!(resolve_readback_size(w, h, s), Err(CanvasReadbackError::InvalidDimensions { .. })),
                "{w}x{h}@{s} must exceed the 64 MiB budget"
            );
        }
        assert!(matches!(resolve_readback_size(u32::MAX, u32::MAX, 8.0), Err(CanvasReadbackError::InvalidDimensions { .. })));
        assert!(matches!(resolve_readback_size(0, 16, 1.0), Err(CanvasReadbackError::InvalidDimensions { .. })));
    }

    #[test]
    fn jpeg_effective_background_flattens_translucent_onto_white() {
        let jpeg = |background| CanvasReadbackOptions { format: CanvasReadbackFormat::Jpeg, background, ..CanvasReadbackOptions::default() };
        assert_eq!(jpeg(ColorRgba::TRANSPARENT).effective_background(), ColorRgba::WHITE);
        assert_eq!(jpeg(ColorRgba::rgba(255, 0, 0, 128)).effective_background(), ColorRgba::rgb(255, 127, 127));
        assert_eq!(jpeg(ColorRgba::rgb(1, 2, 3)).effective_background(), ColorRgba::rgb(1, 2, 3));
        let png = CanvasReadbackOptions { background: ColorRgba::rgba(1, 2, 3, 4), ..CanvasReadbackOptions::default() };
        assert_eq!(png.effective_background(), ColorRgba::rgba(1, 2, 3, 4));
    }
}
