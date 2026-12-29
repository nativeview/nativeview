//! Cross-target Web DOM viewport & subtree capture ([`WebCaptureBackend`], exclusion-mask
//! RAII guard, XSS-sanitized SVG `<foreignObject>` document builder, origin-clean SVG data-URL
//! encoding, zero-leak async browser DOM capture, and quality + downscale size-bound enforcement).

use nativeview_image::raster::MIN_BOUNDED_DOWNSCALE_DIM;
use nativeview_image::{
    decode_base64, encode_captured_rgba, CaptureBackend, CaptureError, CaptureOptions,
    CaptureResult, CaptureTarget, ImageEncodeFormat, ImageRasterError, MAX_DECODED_IMAGE_BYTES,
};

mod css;
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(test)]
mod tests;

pub use self::css::{
    assemble_cascade_css, assemble_cascade_sheets, build_capture_root_css,
    build_foreign_object_svg, freeze_css_media, freeze_sheet_for_viewport,
    is_inactive_screen_media, strip_capture_excluded_tags, DATA_CAPTURE_EXCLUDE_ATTR,
    DATA_CAPTURE_ROOT_ATTR,
};

#[cfg(target_arch = "wasm32")]
pub use self::dom::{
    capture_dom_async, prepare_dom_capture, with_excluded_elements, ExclusionRestoreGuard,
};

pub(super) const MAX_WEB_CAPTURE_DIM_PX: u32 = 8_192;

/// Raw rasterized frame supplied by a Web DOM / OffscreenCanvas capture hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebCaptureFrame {
    /// Physical pixel width.
    pub width: u32,
    /// Physical pixel height.
    pub height: u32,
    /// Straight-alpha RGBA8888 pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// Resolved target bounds and sanitized `<foreignObject>` SVG payload ready for browser
/// `<canvas>` rasterization via an origin-clean `data:image/svg+xml;base64,...` URL.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedWebCapture {
    /// Logical width in CSS pixels (including `padding_px * 2`).
    pub logical_width: f32,
    /// Logical height in CSS pixels (including `padding_px * 2`).
    pub logical_height: f32,
    /// Physical pixel width (clamped to [`MAX_WEB_CAPTURE_DIM_PX`] and 64 MiB budget).
    pub physical_width: u32,
    /// Physical pixel height (clamped to [`MAX_WEB_CAPTURE_DIM_PX`] and 64 MiB budget).
    pub physical_height: u32,
    /// Effective DPR applied to the raster canvas.
    pub scale: f32,
    /// Sanitized self-contained SVG `<foreignObject>` document.
    pub foreign_object_svg: String,
}

/// Computes proportional Web capture pixel dimensions staying strictly within
/// [`MAX_WEB_CAPTURE_DIM_PX`] and [`MAX_DECODED_IMAGE_BYTES`].
pub fn fit_web_capture_pixels(
    logical_w: f32,
    logical_h: f32,
    requested_scale: f32,
) -> Result<(u32, u32, f32), CaptureError> {
    if !logical_w.is_finite() || !logical_h.is_finite() || logical_w <= 0.0 || logical_h <= 0.0 {
        return Err(CaptureError::EmptyBounds);
    }
    let mut scale = if requested_scale.is_finite() && requested_scale > 0.0 {
        requested_scale.clamp(0.25, 4.0)
    } else {
        1.0
    };
    let max_dim = MAX_WEB_CAPTURE_DIM_PX as f32;
    scale = scale.min(max_dim / logical_w).min(max_dim / logical_h);
    let max_pixels = (MAX_DECODED_IMAGE_BYTES / 4) as f64;
    let est =
        (f64::from(logical_w) * f64::from(scale)) * (f64::from(logical_h) * f64::from(scale));
    if est > max_pixels && est > 0.0 {
        scale *= (max_pixels / est).sqrt() as f32;
    }
    let mut pw = ((logical_w * scale).floor().max(1.0) as u32).min(MAX_WEB_CAPTURE_DIM_PX);
    let mut ph = ((logical_h * scale).floor().max(1.0) as u32).min(MAX_WEB_CAPTURE_DIM_PX);
    while (pw as u64) * (ph as u64) * 4 > (MAX_DECODED_IMAGE_BYTES as u64) {
        if pw >= ph && pw > 1 {
            pw -= 1;
        } else if ph > 1 {
            ph -= 1;
        } else {
            break;
        }
    }
    Ok((pw, ph, (pw as f32 / logical_w).min(ph as f32 / logical_h)))
}

/// Appends standard RFC 4648 base64 for `data` directly into `out` (zero intermediate String).
pub(crate) fn encode_base64_into(data: &[u8], out: &mut String) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b1 & 0xF) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b2 & 0x3F) as usize] as char
        } else {
            '='
        });
    }
}

/// Encodes `data` into standard RFC 4648 base64 (used to produce origin-clean
/// `data:image/svg+xml;base64,...` URLs that do not taint Chromium canvases).
#[must_use]
pub fn encode_base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    encode_base64_into(data, &mut out);
    out
}

/// Builds an origin-clean `data:image/svg+xml;base64,...` URL from an SVG document so Chromium
/// grants the `<foreignObject>` canvas origin-clean exemption for `toDataURL()` readback.
#[must_use]
pub fn svg_to_origin_clean_data_url(svg: &str) -> String {
    format!("data:image/svg+xml;base64,{}", encode_base64(svg.as_bytes()))
}

/// Web [`CaptureBackend`] wiring a rasterizer closure into the shared size-bounded PNG / JPEG /
/// WebP encoding pipeline with exclusion metadata.
pub struct WebCaptureBackend<F>
where
    F: Fn(CaptureTarget, &CaptureOptions) -> Result<WebCaptureFrame, CaptureError>,
{
    rasterize: F,
}

impl<F> WebCaptureBackend<F>
where
    F: Fn(CaptureTarget, &CaptureOptions) -> Result<WebCaptureFrame, CaptureError>,
{
    /// Creates a [`WebCaptureBackend`] backed by `rasterize`.
    #[must_use]
    pub fn new(rasterize: F) -> Self {
        Self { rasterize }
    }
}

impl<F> CaptureBackend for WebCaptureBackend<F>
where
    F: Fn(CaptureTarget, &CaptureOptions) -> Result<WebCaptureFrame, CaptureError>,
{
    fn capture(
        &self,
        target: CaptureTarget,
        options: &CaptureOptions,
    ) -> Result<CaptureResult, CaptureError> {
        let frame = (self.rasterize)(target, options)?;
        if frame.width == 0 || frame.height == 0 {
            return Err(CaptureError::EmptyBounds);
        }
        encode_captured_rgba(frame.width, frame.height, frame.rgba, options)
    }
}

/// Decodes a browser `data:image/<fmt>;base64,<payload>` URL into `(ImageEncodeFormat, bytes)`.
pub fn decode_web_capture_data_url(
    data_url: &str,
) -> Result<(ImageEncodeFormat, Vec<u8>), CaptureError> {
    let rest = data_url
        .strip_prefix("data:")
        .ok_or_else(|| CaptureError::Unsupported("missing data: prefix".to_owned()))?;
    let (meta, payload) = rest
        .split_once(',')
        .ok_or_else(|| CaptureError::Unsupported("missing data URL separator".to_owned()))?;
    let format = if meta.starts_with("image/png") {
        ImageEncodeFormat::Png
    } else if meta.starts_with("image/jpeg") {
        ImageEncodeFormat::Jpeg
    } else if meta.starts_with("image/webp") {
        ImageEncodeFormat::Webp
    } else {
        return Err(CaptureError::Unsupported(format!(
            "unsupported data URL MIME: {meta}"
        )));
    };
    if !meta.ends_with(";base64") {
        return Err(CaptureError::Unsupported(
            "expected base64-encoded image data URL".to_owned(),
        ));
    }
    let bytes =
        decode_base64(payload).map_err(|e| CaptureError::Raster(ImageRasterError::Decode(e)))?;
    Ok((format, bytes))
}

/// Enforces `options.max_bytes` over a Web `data_url` generator callback by quality binary search.
pub fn encode_web_capture_bounded(
    width: u32,
    height: u32,
    options: &CaptureOptions,
    mut encode_at_quality: impl FnMut(ImageEncodeFormat, u8) -> Result<String, CaptureError>,
) -> Result<CaptureResult, CaptureError> {
    encode_web_capture_bounded_with_downscale(
        width,
        height,
        options,
        move |_w, _h, fmt, q| encode_at_quality(fmt, q),
        false,
    )
}

/// Enforces `options.max_bytes` over a Web `(width, height, format, quality) -> data_url`
/// callback, performing binary quality search followed by optional progressive downscaling
/// down to [`MIN_BOUNDED_DOWNSCALE_DIM`].
pub fn encode_web_capture_bounded_with_downscale(
    width: u32,
    height: u32,
    options: &CaptureOptions,
    mut encode_at: impl FnMut(u32, u32, ImageEncodeFormat, u8) -> Result<String, CaptureError>,
    can_downscale: bool,
) -> Result<CaptureResult, CaptureError> {
    if width == 0 || height == 0 {
        return Err(CaptureError::EmptyBounds);
    }
    let init_q = options.quality.clamp(1, 100);
    let min_q = options.min_quality.clamp(1, init_q);
    let (fmt, first_bytes) =
        decode_web_capture_data_url(&encode_at(width, height, options.format, init_q)?)?;
    let mk = |w, h, f: ImageEncodeFormat, q, downscaled, bytes| CaptureResult {
        width: w,
        height: h,
        format: f,
        mime_type: f.mime_type(),
        quality: q,
        downscaled,
        excluded_count: options.exclude_nodes.len(),
        bytes,
    };
    let Some(limit) = options.max_bytes else {
        return Ok(mk(width, height, fmt, init_q, false, first_bytes));
    };
    if first_bytes.len() <= limit {
        return Ok(mk(width, height, fmt, init_q, false, first_bytes));
    }
    let mut smallest_len = first_bytes.len();
    drop(first_bytes);

    if fmt.is_lossy() && min_q < init_q {
        let (mut lo, mut hi) = (min_q, init_q.saturating_sub(1));
        let mut best: Option<(u8, ImageEncodeFormat, Vec<u8>)> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let (cf, cb) =
                decode_web_capture_data_url(&encode_at(width, height, options.format, mid)?)?;
            smallest_len = smallest_len.min(cb.len());
            if cb.len() <= limit {
                best = Some((mid, cf, cb));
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
        if let Some((q, f, bytes)) = best {
            return Ok(mk(width, height, f, q, false, bytes));
        }
    }

    if can_downscale && options.allow_downscale {
        let (mut cw, mut ch) = (width, height);
        let floor_w = width.clamp(1, MIN_BOUNDED_DOWNSCALE_DIM);
        let floor_h = height.clamp(1, MIN_BOUNDED_DOWNSCALE_DIM);
        let target_q = if fmt.is_lossy() { min_q } else { init_q };
        while cw > floor_w || ch > floor_h {
            let nw = ((cw as f32) * 0.75).floor().max(floor_w as f32) as u32;
            let nh = ((ch as f32) * 0.75).floor().max(floor_h as f32) as u32;
            let nw = if nw == cw && cw > floor_w { cw - 1 } else { nw };
            let nh = if nh == ch && ch > floor_h { ch - 1 } else { nh };
            if nw == cw && nh == ch {
                break;
            }
            cw = nw;
            ch = nh;
            let (cf, cb) =
                decode_web_capture_data_url(&encode_at(cw, ch, options.format, target_q)?)?;
            smallest_len = smallest_len.min(cb.len());
            if cb.len() <= limit {
                return Ok(mk(cw, ch, cf, target_q, true, cb));
            }
        }
    }
    Err(CaptureError::Raster(ImageRasterError::SizeBoundExceeded {
        actual: smallest_len,
        limit,
    }))
}
