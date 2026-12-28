//! Cached streaming-downscale quantized PNG/RGBA/codec image decoder with bounded O(1) `SlabLru`
//! eviction, lazy off-thread worker decoding, generation-fenced memory pressure trimming, and
//! cross-backend `ImageFit` placement math.

pub(crate) mod state;
pub(crate) mod data_uri;
mod lookup;
mod lru;
mod png;
#[cfg(test)]
mod tests;
mod worker;

use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use nativeview_abi::{xxh64, ColorRgba, Xxh64Hasher};
use nativeview_resources::AssetError;

pub use data_uri::{
    decode_base64, decode_encoded_bytes_scaled, decode_image_uri, decode_image_uri_scaled,
    peek_image_dimensions, sniff_image_mime,
};
pub use lookup::InlineImageBytes;
pub use lru::ImageCache;
pub use crate::policy::{
    clamp_decode_bucket_to_budget, compute_decode_bucket, quantize_decode_bucket,
    FAILED_DECODE_RETRY_MS, IMAGE_DECODE_BUCKETS, SMALL_ICON_NATURAL_THRESHOLD_PX,
    SYNC_INLINE_DECODE_MAX_BYTES,
};
pub use nativeview_media_fit::{
    compute_placement, compute_placement_scaled, compute_scaled_dimensions, ImagePlacement,
};
pub use png::{decode_png, decode_png_scaled, encode_rgb_png, encode_rgba_png, peek_png_dimensions};

/// Default maximum number of decoded images retained in [`ImageCache`].
pub const DEFAULT_MAX_CACHE_ENTRIES: usize = 256;
/// Upper bound on `ImageCache::new(max_entries, ...)` slot count so the eager per-slot atomic
/// liveness/CLOCK tables remain bounded even if a caller passes `usize::MAX`.
pub const MAX_IMAGE_CACHE_SLOTS: usize = 65_536;
/// Default maximum total RGBA byte footprint retained in [`ImageCache`] (64 MiB).
pub const DEFAULT_MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum supported image dimension in pixels along either axis.
pub const MAX_IMAGE_DIMENSION: u32 = 16_384;
/// Maximum decoded RGBA byte length for a single image (64 MiB).
pub const MAX_DECODED_IMAGE_BYTES: usize = 64 * 1024 * 1024;
/// `ImageSlotHandle::flags` bit 0: decoded buffer already matches full natural image dimensions.
pub const IMAGE_HANDLE_FLAG_NATURAL_SIZE: u16 = 1 << 0;

static NEXT_DECODED_IMAGE_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
pub(crate) fn next_decoded_image_id() -> u64 {
    nativeview_store::next_nonzero_u64(&NEXT_DECODED_IMAGE_ID)
}

/// Request-key bucket for a source whose natural dimensions are still unknown: every such request
/// shares one in-flight decode (which reveals the dimensions) instead of guessing an aspect-blind
/// bucket that the decoder would not insert.
pub(crate) const UNKNOWN_DIMENSIONS_BUCKET: u16 = u16::MAX;

/// Sealed hash key combining a source identifier and quantized decode bucket (`u16`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageKeyHash(pub u64);

/// Controls whether cold `draw_image_cached` misses decode off-thread or synchronously.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum DecodeMode {
    /// Off-thread async decode whenever a wake sink is installed; synchronous streaming-downscale
    /// decode for headless / 1-frame screenshot callers without a wake sink.
    Auto = 0,
    /// Always dispatch cold decodes (`> 4 KiB` or `file://`) onto the bounded worker pool.
    Async = 1,
    /// Always decode synchronously with streaming downscale (deterministic screenshot/test mode).
    Sync = 2,
}

/// Outcome of a quantized [`ImageCache`] lookup/enqueue operation.
#[derive(Debug, Clone)]
pub enum ImageLookup {
    /// A live resident image satisfying the request (exact or within hysteresis window).
    Hit {
        /// Dense cache slot handle for lock-free warm-frame liveness checks, if cached in a slot.
        handle: Option<ImageSlotHandle>,
        /// Resident decoded RGBA image buffer.
        image: Arc<DecodedImage>,
        /// `true` when the resident bucket matches the requested bucket exactly (vs hysteresis reuse).
        exact: bool,
    },
    /// An off-thread decode was enqueued (or is already in-flight); `placeholder` holds any
    /// smaller resident bucket that can be drawn immediately without a blank flash.
    Pending {
        /// Optional lower-resolution resident bucket to draw while the target decode finishes.
        placeholder: Option<(Option<ImageSlotHandle>, Arc<DecodedImage>)>,
    },
    /// Source is empty, malformed, or unsupported.
    Failed,
}

/// Sealed dense slot index inside [`ImageCache`] (`[INV:typed-domain-handles]`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageSlot(u32);

impl ImageSlot {
    #[inline]
    pub(self) const fn new(raw: u32) -> Self {
        Self(raw)
    }

    #[inline]
    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct DecodedImageId(u64);

/// Compact 16-byte `Copy` handle referencing a quantized decoded image slot in [`ImageCache`]
/// without pinning `Arc<DecodedImage>`. Warm frames validate liveness in one lock-free `Acquire`
/// load on the per-slot atomic `decoded_id` table plus an inline [`Self::satisfies`] bucket check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageSlotHandle {
    slot: ImageSlot,
    bucket_px: u16,
    flags: u16,
    decoded_id: DecodedImageId,
}

const _: () = assert!(std::mem::size_of::<ImageSlotHandle>() == 16);

impl ImageSlotHandle {
    #[inline]
    pub(self) const fn new(
        slot: ImageSlot,
        bucket_px: u16,
        is_natural_size: bool,
        decoded_id: u64,
    ) -> Self {
        Self {
            slot,
            bucket_px,
            flags: if is_natural_size {
                IMAGE_HANDLE_FLAG_NATURAL_SIZE
            } else {
                0
            },
            decoded_id: DecodedImageId(decoded_id),
        }
    }

    /// Returns the dense [`ImageSlot`] index inside [`ImageCache`].
    #[inline]
    pub const fn slot(self) -> ImageSlot {
        self.slot
    }

    /// Returns the quantized bucket edge in pixels (`0` for natural resolution).
    #[inline]
    pub const fn bucket_px(self) -> u16 {
        self.bucket_px
    }

    /// Returns raw handle flags (e.g. [`IMAGE_HANDLE_FLAG_NATURAL_SIZE`]).
    #[inline]
    pub const fn flags(self) -> u16 {
        self.flags
    }

    /// Returns `true` if the referenced decoded image is at full natural resolution.
    #[inline]
    pub const fn is_natural_size(self) -> bool {
        (self.flags & IMAGE_HANDLE_FLAG_NATURAL_SIZE) != 0
    }

    /// Returns the unique monotonic decoded-image generation ID validated by
    /// [`ImageCache::is_handle_live`].
    #[inline]
    pub const fn decoded_id(self) -> u64 {
        self.decoded_id.0
    }

    /// Returns `true` iff this handle satisfies `needed_bucket` without re-decoding (natural-size
    /// handles always satisfy; otherwise `bucket_px ∈ [needed_bucket, needed_bucket * 2]`).
    #[inline]
    pub const fn satisfies(self, needed_bucket: u16) -> bool {
        if self.is_natural_size() {
            return true;
        }
        if needed_bucket == 0 {
            return false;
        }
        self.bucket_px >= needed_bucket && self.bucket_px <= needed_bucket.saturating_mul(2)
    }
}

/// Hashes a source key string (`xxh64`).
#[inline]
pub fn image_src_hash(src: &str) -> u64 {
    xxh64(src.as_bytes(), 0)
}

/// Hashes `(src_hash, bucket_px)` into a compact [`ImageKeyHash`] with zero heap allocation.
#[inline]
pub fn image_key_hash_from_src_hash(src_hash: u64, bucket_px: u16) -> ImageKeyHash {
    let mut h = Xxh64Hasher::new(0x9E37_79B9_7F4A_7C15);
    h.update_u64(src_hash);
    h.update_u32(u32::from(bucket_px));
    ImageKeyHash(h.digest())
}

/// Hashes `(src, bucket_px)` into a compact [`ImageKeyHash`] with zero heap allocation.
#[inline]
pub fn image_key_hash(src: &str, bucket_px: u16) -> ImageKeyHash {
    image_key_hash_from_src_hash(image_src_hash(src), bucket_px)
}

/// Formats a zero-allocation deterministic content-addressed key for inline `ImageSrc::EncodedBytes`
/// into caller-provided stack buffer `buf` (`"nv-res://enc/<16-hex>-<len>"`).
pub fn format_encoded_bytes_key<'a>(bytes: &[u8], buf: &'a mut [u8; 48]) -> &'a str {
    use std::io::Write;
    let hash = xxh64(bytes, 0);
    let mut cur = std::io::Cursor::new(&mut buf[..]);
    let _ = write!(cur, "nv-res://enc/{hash:016x}-{}", bytes.len());
    let len = cur.position() as usize;
    std::str::from_utf8(&buf[..len]).unwrap_or("nv-res://enc/0")
}

static SHARED_IMAGE_CACHE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Acquires a process-wide mutex to serialize tests that mutate [`ImageCache::shared`].
pub fn lock_shared_image_cache() -> std::sync::MutexGuard<'static, ()> {
    SHARED_IMAGE_CACHE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Decoded straight-alpha (unpremultiplied) RGBA8888 image buffer, carrying both decoded pixel
/// dimensions (`width`, `height`) and original source dimensions (`natural_width`,
/// `natural_height`) so `ImageFit::{ScaleDown, None}` evaluate accurately after downscaling.
#[derive(Debug)]
pub struct DecodedImage {
    id: u64,
    width: u32,
    height: u32,
    natural_width: u32,
    natural_height: u32,
    rgba: Vec<u8>,
}

impl Clone for DecodedImage {
    fn clone(&self) -> Self {
        Self {
            id: next_decoded_image_id(),
            width: self.width,
            height: self.height,
            natural_width: self.natural_width,
            natural_height: self.natural_height,
            rgba: self.rgba.clone(),
        }
    }
}

impl PartialEq for DecodedImage {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.natural_width == other.natural_width
            && self.natural_height == other.natural_height
            && self.rgba == other.rgba
    }
}

impl Eq for DecodedImage {}

impl DecodedImage {
    /// Returns the unique process-wide non-zero identifier of this decoded image instance.
    #[inline]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Returns the decoded buffer width in pixels.
    #[inline]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Returns the decoded buffer height in pixels.
    #[inline]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Returns the original source image width in pixels prior to any streaming downscale.
    #[inline]
    pub const fn natural_width(&self) -> u32 {
        self.natural_width
    }

    /// Returns the original source image height in pixels prior to any streaming downscale.
    #[inline]
    pub const fn natural_height(&self) -> u32 {
        self.natural_height
    }

    /// Returns `true` when the decoded buffer dimensions equal `(natural_width, natural_height)`.
    #[inline]
    pub const fn is_natural_size(&self) -> bool {
        self.width == self.natural_width && self.height == self.natural_height
    }

    /// Returns the tightly packed straight-alpha RGBA8888 pixel buffer (`width * height * 4` bytes).
    #[inline]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Consumes the image, handing its straight-alpha RGBA storage to the caller.
    #[inline]
    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// Creates a validated natural-size [`DecodedImage`] from raw straight-alpha RGBA8888 bytes.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, ImageDecodeError> {
        Self::from_scaled_rgba(width, height, width, height, rgba)
    }

    /// Creates a validated downscaled [`DecodedImage`] preserving `(natural_width, natural_height)`.
    pub fn from_scaled_rgba(
        width: u32,
        height: u32,
        natural_width: u32,
        natural_height: u32,
        rgba: Vec<u8>,
    ) -> Result<Self, ImageDecodeError> {
        if natural_width == 0
            || natural_height == 0
            || natural_width > MAX_IMAGE_DIMENSION
            || natural_height > MAX_IMAGE_DIMENSION
        {
            return Err(ImageDecodeError::DimensionsOutOfBounds {
                width: natural_width,
                height: natural_height,
            });
        }
        let expected = checked_rgba_len(width, height)?;
        if rgba.len() != expected {
            return Err(ImageDecodeError::RawBufferLengthMismatch {
                expected,
                actual: rgba.len(),
            });
        }
        Ok(Self {
            id: next_decoded_image_id(),
            width,
            height,
            natural_width,
            natural_height,
            rgba,
        })
    }

    /// Returns the decoded RGBA byte length (`width * height * 4`).
    #[inline]
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }

    /// Reads the pixel at `(x, y)`, clamping coordinates to `[0, width - 1] × [0, height - 1]`.
    #[inline]
    pub fn pixel_clamped(&self, x: i32, y: i32) -> ColorRgba {
        if self.width == 0 || self.height == 0 {
            return ColorRgba::TRANSPARENT;
        }
        let cx = x.clamp(0, (self.width - 1).min(i32::MAX as u32) as i32) as usize;
        let cy = y.clamp(0, (self.height - 1).min(i32::MAX as u32) as i32) as usize;
        let Some(idx) = cy
            .checked_mul(self.width as usize)
            .and_then(|row| row.checked_add(cx))
            .and_then(|px| px.checked_mul(4))
        else {
            return ColorRgba::TRANSPARENT;
        };
        let Some(end) = idx.checked_add(4) else {
            return ColorRgba::TRANSPARENT;
        };
        let Some(px) = self.rgba.get(idx..end) else {
            return ColorRgba::TRANSPARENT;
        };
        ColorRgba::rgba(px[0], px[1], px[2], px[3])
    }

    /// Samples the image at continuous pixel coordinates `(sx, sy)` using nearest-neighbor filtering.
    #[inline]
    pub fn sample_nearest(&self, sx: f32, sy: f32) -> ColorRgba {
        self.pixel_clamped(sx.floor() as i32, sy.floor() as i32)
    }

    /// Samples the image at continuous pixel coordinates `(sx, sy)` using premultiplied-alpha
    /// bilinear filtering.
    #[inline]
    pub fn sample_bilinear(&self, sx: f32, sy: f32) -> ColorRgba {
        let px = sx - 0.5;
        let py = sy - 0.5;
        let x0 = px.floor() as i32;
        let y0 = py.floor() as i32;
        let fx = (px - x0 as f32).clamp(0.0, 1.0);
        let fy = (py - y0 as f32).clamp(0.0, 1.0);

        let c00 = self.pixel_clamped(x0, y0);
        let c10 = self.pixel_clamped(x0 + 1, y0);
        let c01 = self.pixel_clamped(x0, y0 + 1);
        let c11 = self.pixel_clamped(x0 + 1, y0 + 1);

        let w00 = (1.0 - fx) * (1.0 - fy);
        let w10 = fx * (1.0 - fy);
        let w01 = (1.0 - fx) * fy;
        let w11 = fx * fy;

        let a00 = c00.a as f32;
        let a10 = c10.a as f32;
        let a01 = c01.a as f32;
        let a11 = c11.a as f32;

        let a = a00 * w00 + a10 * w10 + a01 * w01 + a11 * w11;
        if a <= 0.5 {
            return ColorRgba::TRANSPARENT;
        }

        let inv_a = 1.0 / a;
        let r = ((c00.r as f32 * a00 * w00
            + c10.r as f32 * a10 * w10
            + c01.r as f32 * a01 * w01
            + c11.r as f32 * a11 * w11)
            * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        let g = ((c00.g as f32 * a00 * w00
            + c10.g as f32 * a10 * w10
            + c01.g as f32 * a01 * w01
            + c11.g as f32 * a11 * w11)
            * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        let b = ((c00.b as f32 * a00 * w00
            + c10.b as f32 * a10 * w10
            + c01.b as f32 * a01 * w01
            + c11.b as f32 * a11 * w11)
            * inv_a)
            .round()
            .clamp(0.0, 255.0) as u8;

        ColorRgba::rgba(r, g, b, a.round().clamp(0.0, 255.0) as u8)
    }
}

/// Errors returned while decoding or registering an image in [`ImageCache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageDecodeError {
    /// Input `data:` URI is missing its separator or required metadata.
    InvalidDataUri,
    /// Base64 payload could not be decoded.
    InvalidBase64,
    /// No registered asset source or decoder supports the image format/scheme.
    UnsupportedFormat(String),
    /// PNG stream violated RFC 2083 framing, CRC, zlib, or filter invariants.
    InvalidPng(String),
    /// Image dimensions are zero, exceed [`MAX_IMAGE_DIMENSION`], or exceed [`MAX_DECODED_IMAGE_BYTES`].
    DimensionsOutOfBounds {
        /// Reported or requested width in pixels.
        width: u32,
        /// Reported or requested height in pixels.
        height: u32,
    },
    /// Raw RGBA buffer length did not match `width * height * 4`.
    RawBufferLengthMismatch {
        /// Expected byte length (`width * height * 4`).
        expected: usize,
        /// Actual byte length supplied.
        actual: usize,
    },
    /// An [`nativeview_resources::AssetSource`] failed to load the source bytes.
    Asset(AssetError),
    /// A registered decoder panicked (contained; the source enters the failure backoff).
    DecoderPanicked,
}

impl From<AssetError> for ImageDecodeError {
    fn from(err: AssetError) -> Self {
        Self::Asset(err)
    }
}

impl fmt::Display for ImageDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDataUri => write!(f, "malformed data: URI"),
            Self::InvalidBase64 => write!(f, "invalid base64 payload"),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported image format: {msg}"),
            Self::InvalidPng(msg) => write!(f, "invalid PNG image: {msg}"),
            Self::Asset(err) => write!(f, "image source: {err}"),
            Self::DecoderPanicked => write!(f, "image decoder panicked"),
            Self::DimensionsOutOfBounds { width, height } => {
                write!(f, "image dimensions {width}x{height} out of bounds")
            }
            Self::RawBufferLengthMismatch { expected, actual } => write!(
                f,
                "raw RGBA buffer length mismatch: expected {expected} bytes, got {actual}"
            ),
        }
    }
}

impl std::error::Error for ImageDecodeError {}

/// Validates `(width, height)` against [`MAX_IMAGE_DIMENSION`] and [`MAX_DECODED_IMAGE_BYTES`],
/// returning the exact RGBA8888 byte length (`width * height * 4`).
pub fn checked_rgba_len(width: u32, height: u32) -> Result<usize, ImageDecodeError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(ImageDecodeError::DimensionsOutOfBounds { width, height });
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or(ImageDecodeError::DimensionsOutOfBounds { width, height })?;
    let bytes = pixels
        .checked_mul(4)
        .ok_or(ImageDecodeError::DimensionsOutOfBounds { width, height })?;
    if bytes > MAX_DECODED_IMAGE_BYTES {
        return Err(ImageDecodeError::DimensionsOutOfBounds { width, height });
    }
    Ok(bytes)
}
