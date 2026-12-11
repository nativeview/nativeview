//! Pure-Rust QR code decoding (`rqrr`), frame luma extraction, and per-code event throttling.
//!
//! Used by `NativeCamera` on Windows, Linux, and Skia desktop (off the UI thread over
//! [`FrameLease::map_cpu`]) and exported via C ABI for Android's CameraX `ImageAnalysis` Y-plane
//! bridge. Apple uses hardware-accelerated `AVCaptureMetadataOutput` directly.

use crate::policy::{CAMERA_DEFAULT_BARCODE_THROTTLE_MS, CAMERA_MAX_BARCODE_VALUE_BYTES};
use crate::spec::{BarcodeDetected, BarcodeFormat, BarcodeScanConfig};

#[cfg(not(target_arch = "wasm32"))]
use crate::frame::{FrameLease, FramePixelFormat};

/// Default minimum interval (in milliseconds) between repeated detections of the same barcode
/// when [`BarcodeScanConfig::throttle_ms`] is `0`.
pub const DEFAULT_BARCODE_THROTTLE_MS: u32 = CAMERA_DEFAULT_BARCODE_THROTTLE_MS;

/// Maximum UTF-8 byte length of a decoded barcode value emitted in [`BarcodeDetected::value`].
pub const MAX_BARCODE_VALUE_BYTES: usize = CAMERA_MAX_BARCODE_VALUE_BYTES as usize;

/// Maximum number of distinct `(format, value)` entries retained by [`BarcodeThrottle`].
const MAX_THROTTLE_ENTRIES: usize = 64;

/// Resolves a requested barcode throttle interval (`0` -> [`DEFAULT_BARCODE_THROTTLE_MS`]).
#[must_use]
#[inline]
pub const fn normalize_barcode_throttle_ms(throttle_ms: u32) -> u32 {
    if throttle_ms == 0 {
        DEFAULT_BARCODE_THROTTLE_MS
    } else {
        throttle_ms
    }
}

/// Returns `true` if `format` is enabled by `config` (an empty `formats` list allows all).
#[must_use]
#[inline]
pub fn barcode_format_allowed(config: &BarcodeScanConfig, format: BarcodeFormat) -> bool {
    config.formats.is_empty() || config.formats.contains(&format)
}

/// Truncates `value` to at most [`MAX_BARCODE_VALUE_BYTES`] bytes on a valid UTF-8 boundary.
#[must_use]
#[inline]
pub fn truncate_barcode_value(value: &str) -> &str {
    if value.len() <= MAX_BARCODE_VALUE_BYTES {
        return value;
    }
    let mut end = MAX_BARCODE_VALUE_BYTES;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

/// A decoded barcode in normalized sensor coordinates (`0.0..=1.0`), prior to attaching a
/// `session_id`.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedBarcode {
    /// Decoded barcode symbology.
    pub format: BarcodeFormat,
    /// Decoded UTF-8 payload (bounded by [`MAX_BARCODE_VALUE_BYTES`]).
    pub value: String,
    /// Normalized left edge (`0.0..=1.0`).
    pub x: f32,
    /// Normalized top edge (`0.0..=1.0`).
    pub y: f32,
    /// Normalized width (`0.0..=1.0`).
    pub width: f32,
    /// Normalized height (`0.0..=1.0`).
    pub height: f32,
}

impl DecodedBarcode {
    /// Converts this detection into a wire-ready [`BarcodeDetected`] event for `session_id`.
    #[must_use]
    #[inline]
    pub fn into_detected(self, session_id: u32) -> BarcodeDetected {
        BarcodeDetected {
            session_id,
            format: self.format,
            value: self.value,
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// Per-session deduplication throttle suppressing repeated detections of the same
/// `(format, value)` pair within `throttle_ms`.
#[derive(Debug, Clone)]
pub struct BarcodeThrottle {
    throttle_ms: u64,
    recent: Vec<(BarcodeFormat, String, u64)>,
}

impl BarcodeThrottle {
    /// Creates a throttle with an exact minimum interval in milliseconds (`0` disables throttling).
    #[must_use]
    #[inline]
    pub const fn new(throttle_ms: u32) -> Self {
        Self {
            throttle_ms: throttle_ms as u64,
            recent: Vec::new(),
        }
    }

    /// Creates a throttle from a [`BarcodeScanConfig`], resolving `throttle_ms == 0` to
    /// [`DEFAULT_BARCODE_THROTTLE_MS`].
    #[must_use]
    #[inline]
    pub const fn from_config(config: &BarcodeScanConfig) -> Self {
        Self::new(normalize_barcode_throttle_ms(config.throttle_ms))
    }

    /// Active throttle interval in milliseconds.
    #[must_use]
    #[inline]
    pub const fn throttle_ms(&self) -> u64 {
        self.throttle_ms
    }

    /// Returns `true` if `(format, value)` should be emitted at monotonic timestamp `now_ms`,
    /// recording the emission timestamp when accepted.
    pub fn should_emit(&mut self, format: BarcodeFormat, value: &str, now_ms: u64) -> bool {
        if self.throttle_ms == 0 {
            return true;
        }
        if let Some(entry) = self
            .recent
            .iter_mut()
            .find(|(f, v, _)| *f == format && v == value)
        {
            if now_ms.saturating_sub(entry.2) < self.throttle_ms {
                return false;
            }
            entry.2 = now_ms;
            return true;
        }
        if self.recent.len() >= MAX_THROTTLE_ENTRIES {
            if let Some((oldest_idx, _)) = self
                .recent
                .iter()
                .enumerate()
                .min_by_key(|(_, (_, _, ts))| *ts)
            {
                self.recent.swap_remove(oldest_idx);
            }
        }
        self.recent.push((format, value.to_owned(), now_ms));
        true
    }

    /// Clears all remembered detection timestamps.
    #[inline]
    pub fn clear(&mut self) {
        self.recent.clear();
    }
}

/// Decodes all QR codes present in an 8-bit grayscale (`Y` / luma) plane using `rqrr`.
///
/// `stride` is the row stride in bytes and must be `>= width`. Returns an empty vector if the
/// dimensions or buffer slice are invalid, or if no valid UTF-8 QR codes are detected.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn decode_qr_luma(width: u32, height: u32, stride: u32, luma: &[u8]) -> Vec<DecodedBarcode> {
    let w = width as usize;
    let h = height as usize;
    let s = stride as usize;
    if w == 0 || h == 0 || s < w {
        return Vec::new();
    }
    let Some(required) = (h - 1).checked_mul(s).and_then(|n| n.checked_add(w)) else {
        return Vec::new();
    };
    if luma.len() < required {
        return Vec::new();
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| luma[y * s + x]);
        let grids = img.detect_grids();
        if grids.is_empty() {
            return Vec::new();
        }

        let inv_w = 1.0f32 / (width as f32);
        let inv_h = 1.0f32 / (height as f32);
        let mut out = Vec::with_capacity(grids.len());

        for grid in grids {
            let Ok((_meta, raw_value)) = grid.decode() else {
                continue;
            };
            let value = truncate_barcode_value(&raw_value);
            if value.is_empty() {
                continue;
            }
            let mut min_x = i32::MAX;
            let mut min_y = i32::MAX;
            let mut max_x = i32::MIN;
            let mut max_y = i32::MIN;
            for pt in grid.bounds {
                min_x = min_x.min(pt.x);
                min_y = min_y.min(pt.y);
                max_x = max_x.max(pt.x);
                max_y = max_y.max(pt.y);
            }
            let x0 = ((min_x as f32) * inv_w).clamp(0.0, 1.0);
            let y0 = ((min_y as f32) * inv_h).clamp(0.0, 1.0);
            let x1 = ((max_x as f32) * inv_w).clamp(x0, 1.0);
            let y1 = ((max_y as f32) * inv_h).clamp(y0, 1.0);
            out.push(DecodedBarcode {
                format: BarcodeFormat::Qr,
                value: value.to_owned(),
                x: x0,
                y: y0,
                width: (x1 - x0).clamp(0.0, 1.0 - x0),
                height: (y1 - y0).clamp(0.0, 1.0 - y0),
            });
        }
        out
    }));
    result.unwrap_or_default()
}

/// Decodes QR codes directly from a CPU-mappable [`FrameLease`].
///
/// - For `Nv12` and `Yuv420_888`, reads the Y plane directly with zero pixel copy.
/// - For `P010`, `Bgra8`, and `Rgba8`, extracts 8-bit luma into the caller's reusable `scratch`
///   buffer so steady-state frames perform zero heap allocations for pixel conversion.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn decode_frame_qr(frame: &FrameLease, scratch: &mut Vec<u8>) -> Vec<DecodedBarcode> {
    let desc = frame.frame();
    let width = desc.width;
    let height = desc.height;
    let pix_fmt = desc.pixel_format;
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let Some(mapped) = frame.map_cpu() else {
        return Vec::new();
    };
    let Some(plane0) = mapped.plane(0) else {
        return Vec::new();
    };
    let stride = mapped.plane_stride(0).unwrap_or(0);
    let w = width as usize;
    let h = height as usize;
    let s = stride as usize;

    if pix_fmt == FramePixelFormat::Nv12 as u8 || pix_fmt == FramePixelFormat::Yuv420_888 as u8 {
        let pixel_stride = mapped
            .plane_pixel_stride(0)
            .filter(|&ps| ps > 0)
            .unwrap_or(desc.planes[0].pixel_stride)
            .max(1) as usize;
        if pix_fmt == FramePixelFormat::Yuv420_888 as u8 && pixel_stride > 1 {
            let Some(min_row_bytes) = (w - 1)
                .checked_mul(pixel_stride)
                .and_then(|n| n.checked_add(1))
            else {
                return Vec::new();
            };
            if s < min_row_bytes
                || (h - 1)
                    .checked_mul(s)
                    .and_then(|n| n.checked_add(min_row_bytes))
                    .is_none_or(|req| plane0.len() < req)
            {
                return Vec::new();
            }
            let Some(total) = w.checked_mul(h) else {
                return Vec::new();
            };
            scratch.clear();
            scratch.reserve(total.saturating_sub(scratch.capacity()));
            for y in 0..h {
                let row_off = y * s;
                for x in 0..w {
                    scratch.push(plane0[row_off + x * pixel_stride]);
                }
            }
            decode_qr_luma(width, height, width, scratch)
        } else {
            decode_qr_luma(width, height, stride, plane0)
        }
    } else if pix_fmt == FramePixelFormat::P010 as u8 {
        let Some(min_stride) = w.checked_mul(2) else {
            return Vec::new();
        };
        if s < min_stride
            || (h - 1)
                .checked_mul(s)
                .and_then(|n| n.checked_add(min_stride))
                .is_none_or(|req| plane0.len() < req)
        {
            return Vec::new();
        }
        let Some(total) = w.checked_mul(h) else {
            return Vec::new();
        };
        scratch.clear();
        scratch.reserve(total.saturating_sub(scratch.capacity()));
        for y in 0..h {
            let row = &plane0[y * s..y * s + min_stride];
            for x in 0..w {
                // Little-endian 16-bit P010 sample: top 8 bits live in the odd byte.
                scratch.push(row[x * 2 + 1]);
            }
        }
        decode_qr_luma(width, height, width, scratch)
    } else if pix_fmt == FramePixelFormat::Bgra8 as u8 || pix_fmt == FramePixelFormat::Rgba8 as u8 {
        let Some(min_stride) = w.checked_mul(4) else {
            return Vec::new();
        };
        if s < min_stride
            || (h - 1)
                .checked_mul(s)
                .and_then(|n| n.checked_add(min_stride))
                .is_none_or(|req| plane0.len() < req)
        {
            return Vec::new();
        }
        let Some(total) = w.checked_mul(h) else {
            return Vec::new();
        };
        scratch.clear();
        scratch.reserve(total.saturating_sub(scratch.capacity()));
        let is_bgra = pix_fmt == FramePixelFormat::Bgra8 as u8;
        for y in 0..h {
            let row = &plane0[y * s..y * s + min_stride];
            for px in row.chunks_exact(4) {
                let (r, g, b) = if is_bgra {
                    (u32::from(px[2]), u32::from(px[1]), u32::from(px[0]))
                } else {
                    (u32::from(px[0]), u32::from(px[1]), u32::from(px[2]))
                };
                let luma = ((77 * r + 150 * g + 29 * b) >> 8) as u8;
                scratch.push(luma);
            }
        }
        decode_qr_luma(width, height, width, scratch)
    } else {
        Vec::new()
    }
}

/// Encodes all QR codes decoded from an 8-bit luma plane into wire bytes (`u32` count followed by
/// `count` wire-encoded [`BarcodeDetected`] records) for cross-language FFI callers such as Android.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn decode_qr_luma_wire(
    session_id: u32,
    width: u32,
    height: u32,
    stride: u32,
    luma: &[u8],
) -> Vec<u8> {
    use nativeview_host_services::{ByteWriter, NvEncode};
    let decoded: Vec<BarcodeDetected> = decode_qr_luma(width, height, stride, luma)
        .into_iter()
        .map(|d| d.into_detected(session_id))
        .collect();
    if decoded.is_empty() {
        return Vec::new();
    }
    let mut out = ByteWriter::with_capacity(64 * decoded.len());
    let _ = decoded.encode(&mut out);
    out.into_bytes()
}

/// C ABI helper decoding QR codes from an 8-bit luma buffer into a newly allocated wire buffer
/// (matching [`decode_qr_luma_wire`]). Callers free non-null outputs via
/// [`nv_camera_barcode_wire_free`].
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_camera_decode_qr_luma_wire(
    session_id: u32,
    width: u32,
    height: u32,
    stride: u32,
    luma_ptr: *const u8,
    luma_len: usize,
    out_ptr: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    if out_ptr.is_null() || out_len.is_null() {
        return nativeview_abi::NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: Caller guarantees `out_ptr` and `out_len` are valid writable pointers.
    unsafe {
        *out_ptr = std::ptr::null_mut();
        *out_len = 0;
    }
    if luma_ptr.is_null() || luma_len == 0 {
        return nativeview_abi::NvModStatus::Ok.as_i32();
    }
    // SAFETY: Caller guarantees `luma_ptr` is valid for `luma_len` readable bytes.
    let luma = unsafe { std::slice::from_raw_parts(luma_ptr, luma_len) };
    let wire = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_qr_luma_wire(session_id, width, height, stride, luma)
    }))
    .unwrap_or_default();
    if wire.is_empty() {
        return nativeview_abi::NvModStatus::Ok.as_i32();
    }
    let boxed = wire.into_boxed_slice();
    let len = boxed.len();
    let ptr = Box::into_raw(boxed) as *mut u8;
    // SAFETY: `out_ptr` and `out_len` checked non-null above.
    unsafe {
        *out_ptr = ptr;
        *out_len = len;
    }
    nativeview_abi::NvModStatus::Ok.as_i32()
}

/// Frees a buffer previously allocated by [`nv_camera_decode_qr_luma_wire`].
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_camera_barcode_wire_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    // SAFETY: `ptr` and `len` came from `Box::into_raw(wire.into_boxed_slice())`.
    let slice_ptr = std::ptr::slice_from_raw_parts_mut(ptr, len);
    unsafe {
        drop(Box::from_raw(slice_ptr));
    }
}
