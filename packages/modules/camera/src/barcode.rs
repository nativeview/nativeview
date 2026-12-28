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

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct BarcodeThrottleMs(u64);

/// Per-session deduplication throttle suppressing repeated detections of the same
/// `(format, value)` pair within `throttle_ms`.
#[derive(Debug, Clone)]
pub struct BarcodeThrottle {
    throttle_ms: BarcodeThrottleMs,
    recent: Vec<(BarcodeFormat, String, u64)>,
}

impl BarcodeThrottle {
    /// Creates a throttle with an exact minimum interval in milliseconds (`0` disables throttling).
    #[must_use]
    #[inline]
    pub const fn new(throttle_ms: u32) -> Self {
        Self {
            throttle_ms: BarcodeThrottleMs(throttle_ms as u64),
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
        self.throttle_ms.0
    }

    /// Returns `true` if `(format, value)` should be emitted at monotonic timestamp `now_ms`,
    /// recording the emission timestamp when accepted.
    pub fn should_emit(&mut self, format: BarcodeFormat, value: &str, now_ms: u64) -> bool {
        if self.throttle_ms.0 == 0 {
            return true;
        }
        if let Some(entry) = self
            .recent
            .iter_mut()
            .find(|(f, v, _)| *f == format && v == value)
        {
            if now_ms.saturating_sub(entry.2) < self.throttle_ms.0 {
                return false;
            }
            entry.2 = now_ms;
            return true;
        }
        if self.recent.len() >= MAX_THROTTLE_ENTRIES
            && let Some((oldest_idx, _)) = self
                .recent
                .iter()
                .enumerate()
                .min_by_key(|(_, (_, _, ts))| *ts)
        {
            self.recent.swap_remove(oldest_idx);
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

/// Status returned by [`nv_camera_decode_qr_luma_strided_into`] when `out_cap` is smaller than
/// the encoded wire payload (`*out_written` receives the exact required byte count).
pub const NV_CAMERA_BARCODE_BUFFER_TOO_SMALL: i32 = 2;

#[cfg(not(target_arch = "wasm32"))]
fn decode_qr_with_pixel_fn(
    width: u32,
    height: u32,
    pixel_at: impl FnMut(usize, usize) -> u8,
) -> Vec<DecodedBarcode> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return Vec::new();
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut img = rqrr::PreparedImage::prepare_from_greyscale(w, h, pixel_at);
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

/// Decodes all QR codes present in an 8-bit grayscale (`Y` / luma) plane with arbitrary
/// `row_stride` and `pixel_stride` (`>= 1`) directly from `luma` with zero intermediate copy.
///
/// Returns an empty vector if the dimensions, strides, or buffer length are invalid, or if no
/// valid UTF-8 QR codes are detected.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn decode_qr_luma_strided(
    width: u32,
    height: u32,
    row_stride: u32,
    pixel_stride: u32,
    luma: &[u8],
) -> Vec<DecodedBarcode> {
    let w = width as usize;
    let h = height as usize;
    let s = row_stride as usize;
    let ps = pixel_stride as usize;
    if w == 0 || h == 0 || ps == 0 {
        return Vec::new();
    }
    let Some(min_row_bytes) = (w - 1).checked_mul(ps).and_then(|n| n.checked_add(1)) else {
        return Vec::new();
    };
    if s < min_row_bytes {
        return Vec::new();
    }
    let Some(required) = (h - 1)
        .checked_mul(s)
        .and_then(|n| n.checked_add(min_row_bytes))
    else {
        return Vec::new();
    };
    if luma.len() < required {
        return Vec::new();
    }

    if ps == 1 {
        decode_qr_with_pixel_fn(width, height, |x, y| luma[y * s + x])
    } else {
        decode_qr_with_pixel_fn(width, height, |x, y| luma[y * s + x * ps])
    }
}

/// Decodes all QR codes present in an 8-bit grayscale (`Y` / luma) plane using `rqrr`.
///
/// `stride` is the row stride in bytes and must be `>= width`. Returns an empty vector if the
/// dimensions or buffer slice are invalid, or if no valid UTF-8 QR codes are detected.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn decode_qr_luma(width: u32, height: u32, stride: u32, luma: &[u8]) -> Vec<DecodedBarcode> {
    decode_qr_luma_strided(width, height, stride, 1, luma)
}

/// Decodes QR codes directly from a CPU-mappable [`FrameLease`] with zero intermediate luma
/// scratch copy across all supported pixel formats (`Nv12`, `Yuv420_888` with any `pixel_stride`,
/// `P010`, `Bgra8`, and `Rgba8`).
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn decode_frame_qr(frame: &FrameLease, _scratch: &mut Vec<u8>) -> Vec<DecodedBarcode> {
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
            .max(1);
        decode_qr_luma_strided(width, height, stride, u32::from(pixel_stride), plane0)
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
        // Little-endian 16-bit P010 sample: top 8 bits live in the odd byte.
        decode_qr_with_pixel_fn(width, height, |x, y| plane0[y * s + x * 2 + 1])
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
        if pix_fmt == FramePixelFormat::Bgra8 as u8 {
            decode_qr_with_pixel_fn(width, height, |x, y| {
                let o = y * s + x * 4;
                let b = u32::from(plane0[o]);
                let g = u32::from(plane0[o + 1]);
                let r = u32::from(plane0[o + 2]);
                ((77 * r + 150 * g + 29 * b) >> 8) as u8
            })
        } else {
            decode_qr_with_pixel_fn(width, height, |x, y| {
                let o = y * s + x * 4;
                let r = u32::from(plane0[o]);
                let g = u32::from(plane0[o + 1]);
                let b = u32::from(plane0[o + 2]);
                ((77 * r + 150 * g + 29 * b) >> 8) as u8
            })
        }
    } else {
        Vec::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct SizingSink(usize);

#[cfg(not(target_arch = "wasm32"))]
impl nativeview_abi::codec::ByteSink for SizingSink {
    #[inline]
    fn put_raw(&mut self, bytes: &[u8]) -> Result<(), nativeview_abi::codec::CodecError> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(())
    }

    #[inline]
    fn put_zeroes(&mut self, count: usize) -> Result<(), nativeview_abi::codec::CodecError> {
        self.0 = self.0.saturating_add(count);
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn encode_decoded_barcodes_to_sink<W: nativeview_abi::codec::ByteSink + ?Sized>(
    session_id: u32,
    decoded: &[DecodedBarcode],
    w: &mut W,
) -> Result<(), nativeview_abi::codec::CodecError> {
    use nativeview_abi::codec::NvEncode;
    w.put_len(decoded.len())?;
    for d in decoded {
        session_id.encode(w)?;
        d.format.encode(w)?;
        d.value.as_str().encode(w)?;
        d.x.encode(w)?;
        d.y.encode(w)?;
        d.width.encode(w)?;
        d.height.encode(w)?;
    }
    Ok(())
}

/// Encodes `decoded` into caller-provided `out` (`u32` count followed by `count` wire-encoded
/// [`BarcodeDetected`] records) with zero heap allocations.
///
/// Returns `Ok(written)` when the payload fits in `out`, or `Err(required_len)` when `out` is
/// too small.
#[cfg(not(target_arch = "wasm32"))]
pub fn encode_decoded_barcodes_wire_into(
    session_id: u32,
    decoded: &[DecodedBarcode],
    out: &mut [u8],
) -> Result<usize, usize> {
    use nativeview_abi::codec::SliceWriter;
    if decoded.is_empty() {
        return Ok(0);
    }
    let mut writer = SliceWriter::new(out);
    match encode_decoded_barcodes_to_sink(session_id, decoded, &mut writer) {
        Ok(()) => Ok(writer.pos()),
        Err(_) => {
            let mut sizer = SizingSink(0);
            let _ = encode_decoded_barcodes_to_sink(session_id, decoded, &mut sizer);
            Err(sizer.0)
        }
    }
}

/// Decodes QR codes from a strided 8-bit luma plane and encodes wire bytes directly into
/// caller-provided `out` (`u32` count followed by `count` wire-encoded [`BarcodeDetected`]
/// records) with zero intermediate pixel copy and zero wire heap allocation.
///
/// Returns `Ok(0)` when no QR codes were found, `Ok(written)` on success, or `Err(required_len)`
/// when `out` is too small.
#[cfg(not(target_arch = "wasm32"))]
pub fn decode_qr_luma_wire_into(
    session_id: u32,
    width: u32,
    height: u32,
    row_stride: u32,
    pixel_stride: u32,
    luma: &[u8],
    out: &mut [u8],
) -> Result<usize, usize> {
    let decoded = decode_qr_luma_strided(width, height, row_stride, pixel_stride, luma);
    encode_decoded_barcodes_wire_into(session_id, &decoded, out)
}

/// C ABI helper decoding QR codes from a strided 8-bit luma buffer directly into caller-provided
/// `out_buf` (`out_cap` bytes), performing zero pixel copies and zero output heap allocations.
///
/// Returns:
/// - `0` (`NV_MOD_OK`): success (`*out_written == 0` if no QR codes were found).
/// - `2` ([`NV_CAMERA_BARCODE_BUFFER_TOO_SMALL`]): `out_cap` is too small (`*out_written` holds
///   the exact required byte length).
/// - `-4` (`NV_MOD_INVALID_ARG`): `out_written` is null.
///
/// # Safety
///
/// - When non-null, `luma_ptr` must be valid for reads of `luma_len` bytes.
/// - When non-null, `out_buf` must be valid for writes of `out_cap` bytes.
/// - `out_written` must be non-null and valid for writing a `usize`.
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_camera_decode_qr_luma_strided_into(
    session_id: u32,
    width: u32,
    height: u32,
    row_stride: u32,
    pixel_stride: u32,
    luma_ptr: *const u8,
    luma_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    out_written: *mut usize,
) -> i32 {
    if out_written.is_null() {
        return nativeview_abi::NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: Caller guarantees `out_written` is a valid writable pointer.
    unsafe {
        *out_written = 0;
    }
    if luma_ptr.is_null() || luma_len == 0 || width == 0 || height == 0 || pixel_stride == 0 {
        return nativeview_abi::NvModStatus::Ok.as_i32();
    }
    // SAFETY: Caller guarantees `luma_ptr` is valid for `luma_len` readable bytes.
    let luma = unsafe { std::slice::from_raw_parts(luma_ptr, luma_len) };
    let out_slice = if out_buf.is_null() || out_cap == 0 {
        &mut [][..]
    } else {
        // SAFETY: Caller guarantees `out_buf` is valid for `out_cap` writable bytes.
        unsafe { std::slice::from_raw_parts_mut(out_buf, out_cap) }
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_qr_luma_wire_into(
            session_id,
            width,
            height,
            row_stride,
            pixel_stride,
            luma,
            out_slice,
        )
    }));
    match outcome {
        Ok(Ok(written)) => {
            // SAFETY: `out_written` was checked non-null above.
            unsafe {
                *out_written = written;
            }
            nativeview_abi::NvModStatus::Ok.as_i32()
        }
        Ok(Err(required)) => {
            // SAFETY: `out_written` was checked non-null above.
            unsafe {
                *out_written = required;
            }
            NV_CAMERA_BARCODE_BUFFER_TOO_SMALL
        }
        Err(_) => nativeview_abi::NvModStatus::InternalError.as_i32(),
    }
}
