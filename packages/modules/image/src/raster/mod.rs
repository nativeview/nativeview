//! Cross-platform client raster operations: crop (rectangular + anti-aliased circular mask),
//! premultiplied resize (`Nearest` / `Bilinear` / `BoxAverage`), EXIF orientation (`1..=8`),
//! pluggable PNG/JPEG/WebP encoders, and size-bounded encoding (`max_bytes`).

pub mod exif;
pub mod jpeg;
pub mod ops;
#[cfg(test)]
mod tests;
pub mod webp;

use core::fmt;
use std::sync::{Arc, OnceLock, RwLock};

use crate::cache::{
    decode_encoded_bytes_scaled, encode_rgba_png, DecodedImage, ImageDecodeError,
};

pub use exif::{apply_exif_orientation, parse_exif_orientation, parse_tiff_orientation, ExifOrientation};
pub use jpeg::encode_rgba_jpeg;
pub use ops::{crop_image, fit_within, resize_image};
pub use webp::encode_rgba_webp;

/// Supported encoded raster output formats.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ImageEncodeFormat {
    /// Lossless RFC 2083 PNG (`image/png`).
    #[default]
    Png,
    /// Lossy JFIF Baseline JPEG (`image/jpeg`).
    Jpeg,
    /// WebP (`image/webp`; lossy when backed by Skia/Web native encoders, lossless VP8L pure-Rust fallback).
    Webp,
}

impl ImageEncodeFormat {
    /// Canonical MIME type for this format.
    #[inline]
    #[must_use]
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }

    /// Returns `true` when quality (`1..=100`) affects output byte size.
    #[inline]
    #[must_use]
    pub const fn is_lossy(self) -> bool {
        matches!(self, Self::Jpeg | Self::Webp)
    }
}

/// Resampling filter used by [`resize_image`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ResizeFilter {
    /// Nearest-neighbor pixel sampling (crisp pixel art / QR codes).
    Nearest,
    /// Premultiplied bilinear interpolation (smooth upscaling and moderate downscaling).
    #[default]
    Bilinear,
    /// Premultiplied area-averaged box filter (anti-aliased downscaling without alpha fringes).
    BoxAverage,
}

/// Pixel-space crop rectangle (`width > 0`, `height > 0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CropRect {
    /// Left pixel coordinate.
    pub x: u32,
    /// Top pixel coordinate.
    pub y: u32,
    /// Crop width in pixels.
    pub width: u32,
    /// Crop height in pixels.
    pub height: u32,
}

impl CropRect {
    /// Creates a new pixel crop rectangle.
    #[inline]
    #[must_use]
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Normalized `[0.0, 1.0]` crop region convertible to [`CropRect`] for any source dimensions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedCrop {
    /// Normalized left edge `[0, 1]`.
    pub x: f32,
    /// Normalized top edge `[0, 1]`.
    pub y: f32,
    /// Normalized width `[0, 1]`.
    pub width: f32,
    /// Normalized height `[0, 1]`.
    pub height: f32,
}

impl NormalizedCrop {
    /// Converts to integer pixel [`CropRect`] for `(img_w, img_h)`, returning `Err(EmptyCrop)`
    /// when the region is empty, non-finite, or entirely outside `[0, 1]^2`.
    pub fn to_pixel_rect(self, img_w: u32, img_h: u32) -> Result<CropRect, ImageRasterError> {
        if img_w == 0 || img_h == 0 {
            return Err(ImageRasterError::EmptyImage);
        }
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
            || self.x >= 1.0
            || self.y >= 1.0
            || self.x + self.width <= 0.0
            || self.y + self.height <= 0.0
        {
            return Err(ImageRasterError::EmptyCrop);
        }
        let x0 = (self.x.clamp(0.0, 1.0) * img_w as f32).round() as u32;
        let y0 = (self.y.clamp(0.0, 1.0) * img_h as f32).round() as u32;
        let x1 = ((self.x + self.width).clamp(0.0, 1.0) * img_w as f32).round() as u32;
        let y1 = ((self.y + self.height).clamp(0.0, 1.0) * img_h as f32).round() as u32;
        let x = x0.min(img_w.saturating_sub(1));
        let y = y0.min(img_h.saturating_sub(1));
        let w = x1.saturating_sub(x).max(1).min(img_w - x);
        let h = y1.saturating_sub(y).max(1).min(img_h - y);
        Ok(CropRect::new(x, y, w, h))
    }
}

/// Encoding and size-bounding options for [`encode_image_bounded`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageEncodeOptions {
    /// Target output format (`Png`, `Jpeg`, or `Webp`).
    pub format: ImageEncodeFormat,
    /// Initial quality (`1..=100`, default `85`; ignored for lossless PNG).
    pub quality: u8,
    /// Optional hard output byte ceiling (triggers quality search and/or downscaling).
    pub max_bytes: Option<usize>,
    /// Lowest lossy quality permitted during `max_bytes` search (default `25`).
    pub min_quality: u8,
    /// Permit progressive downscaling if quality reduction alone cannot meet `max_bytes`.
    pub allow_downscale: bool,
    /// Background RGB color used when flattening alpha for opaque formats like JPEG (default white).
    pub background_rgb: [u8; 3],
}

impl Default for ImageEncodeOptions {
    fn default() -> Self {
        Self {
            format: ImageEncodeFormat::Png,
            quality: 85,
            max_bytes: None,
            min_quality: 25,
            allow_downscale: true,
            background_rgb: [255, 255, 255],
        }
    }
}

/// Complete client raster processing pipeline options (EXIF -> crop -> resize -> encode).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ImagePipelineOptions {
    /// Explicit EXIF orientation override (`None` auto-detects from input bytes when decoding).
    pub orientation: Option<ExifOrientation>,
    /// Optional pixel crop rectangle applied after EXIF orientation.
    pub crop: Option<CropRect>,
    /// Optional normalized crop applied after EXIF orientation (used if `crop` is `None`).
    pub normalized_crop: Option<NormalizedCrop>,
    /// Apply an anti-aliased inscribed circular alpha mask after cropping.
    pub circular_mask: bool,
    /// Optional maximum output `(width, height)` bounding box preserving aspect ratio.
    pub max_dimensions: Option<(u32, u32)>,
    /// Resampling filter used when resizing (default `BoxAverage` when downscaling, else `Bilinear`).
    pub filter: ResizeFilter,
    /// Output format, quality, and optional byte ceiling.
    pub encode: ImageEncodeOptions,
}

/// Encoded output returned by [`encode_image`], [`encode_image_bounded`], and
/// [`process_image_pipeline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedImage {
    /// Encoded image width in pixels.
    pub width: u32,
    /// Encoded image height in pixels.
    pub height: u32,
    /// Encoded format.
    pub format: ImageEncodeFormat,
    /// Canonical MIME type.
    pub mime_type: &'static str,
    /// Effective quality used (`1..=100`).
    pub quality: u8,
    /// Whether the image was downscaled to satisfy `max_bytes`.
    pub downscaled: bool,
    /// Encoded file bytes.
    pub bytes: Vec<u8>,
}

/// Errors produced by client raster operations and encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageRasterError {
    /// Source image has zero width or height.
    EmptyImage,
    /// Crop rectangle is empty (`0x0`) or lies entirely outside the source image.
    EmptyCrop,
    /// Invalid target dimensions (`0` or exceeding format limits).
    InvalidDimensions {
        /// Requested width.
        width: u32,
        /// Requested height.
        height: u32,
    },
    /// RGBA buffer byte length did not match `width * height * 4`.
    InvalidBufferLength {
        /// Expected byte length.
        expected: usize,
        /// Actual byte length.
        actual: usize,
    },
    /// Output could not fit within `max_bytes` even at minimum quality / resolution.
    SizeBoundExceeded {
        /// Smallest achieved byte size.
        actual: usize,
        /// Requested byte ceiling.
        limit: usize,
    },
    /// Underlying encoder error.
    EncodeFailed(String),
    /// Underlying decode error.
    Decode(ImageDecodeError),
}

impl fmt::Display for ImageRasterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => f.write_str("source image is empty"),
            Self::EmptyCrop => f.write_str("crop region is empty or outside image bounds"),
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid image dimensions {width}x{height}")
            }
            Self::InvalidBufferLength { expected, actual } => {
                write!(f, "RGBA buffer length {actual} does not match expected {expected}")
            }
            Self::SizeBoundExceeded { actual, limit } => {
                write!(f, "encoded size {actual} bytes exceeds limit {limit} bytes")
            }
            Self::EncodeFailed(msg) => write!(f, "image encode failed: {msg}"),
            Self::Decode(err) => write!(f, "image decode failed: {err}"),
        }
    }
}

impl std::error::Error for ImageRasterError {}

/// Minimum target dimension (in pixels) reached before bounded downscaling terminates.
pub const MIN_BOUNDED_DOWNSCALE_DIM: u32 = 8;

/// Pluggable host encoder seam (e.g. `SkiaImageEncoder` using native `libwebp`/`libjpeg-turbo`).
pub trait ImageEncoder: Send + Sync {
    /// Human-readable encoder name (for diagnostics).
    fn name(&self) -> &'static str;

    /// Returns `true` when this encoder honors lossy quality (`1..=100`) for `format`.
    fn supports_lossy_quality(&self, format: ImageEncodeFormat) -> bool {
        format.is_lossy()
    }

    /// Attempts to encode `width × height` straight-alpha `rgba` bytes in `format` at `quality`
    /// (`1..=100`). Returning `None` falls through to the next encoder or the pure-Rust fallback.
    fn encode(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
        format: ImageEncodeFormat,
        quality: u8,
        bg_rgb: [u8; 3],
    ) -> Option<Result<Vec<u8>, ImageRasterError>>;
}

static IMAGE_ENCODERS: OnceLock<RwLock<Vec<Arc<dyn ImageEncoder>>>> = OnceLock::new();

fn encoder_registry() -> &'static RwLock<Vec<Arc<dyn ImageEncoder>>> {
    IMAGE_ENCODERS.get_or_init(|| RwLock::new(Vec::new()))
}

/// Registers a native platform [`ImageEncoder`] (e.g. `SkiaImageEncoder`) ahead of the pure-Rust
/// fallback encoders.
pub fn register_image_encoder(encoder: Arc<dyn ImageEncoder>) {
    if let Ok(mut list) = encoder_registry().write()
        && !list.iter().any(|e| e.name() == encoder.name())
    {
        list.push(encoder);
    }
}

/// Encodes `width × height` straight-alpha RGBA8888 bytes into `format` using registered native
/// encoders first (e.g. `SkiaImageEncoder`), falling back to built-in pure-Rust PNG/JPEG/WebP.
pub fn encode_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    format: ImageEncodeFormat,
    quality: u8,
    bg_rgb: [u8; 3],
) -> Result<Vec<u8>, ImageRasterError> {
    let q = quality.clamp(1, 100);
    if let Ok(list) = encoder_registry().read() {
        for enc in list.iter() {
            if let Some(res) = enc.encode(width, height, rgba, format, q, bg_rgb) {
                return res;
            }
        }
    }
    match format {
        ImageEncodeFormat::Png => {
            encode_rgba_png(width, height, rgba).map_err(|e| ImageRasterError::EncodeFailed(e.to_string()))
        }
        ImageEncodeFormat::Jpeg => encode_rgba_jpeg(width, height, rgba, q, bg_rgb),
        ImageEncodeFormat::Webp => encode_rgba_webp(width, height, rgba),
    }
}

/// Returns `true` when encoding `format` with the currently registered encoders responds to
/// lossy quality changes (pure-Rust WebP fallback is lossless VP8L and skips quality search).
fn format_supports_lossy_quality(format: ImageEncodeFormat) -> bool {
    match format {
        ImageEncodeFormat::Png => false,
        ImageEncodeFormat::Jpeg => true,
        ImageEncodeFormat::Webp => encoder_registry()
            .read()
            .map(|list| list.iter().any(|e| e.supports_lossy_quality(format)))
            .unwrap_or(false),
    }
}

/// Encodes `img` with `opts`, enforcing `opts.max_bytes` via binary quality search and optional
/// progressive area-averaged downscaling.
pub fn encode_image_bounded(
    img: &DecodedImage,
    opts: ImageEncodeOptions,
) -> Result<EncodedImage, ImageRasterError> {
    if img.width() == 0 || img.height() == 0 {
        return Err(ImageRasterError::EmptyImage);
    }
    let init_q = opts.quality.clamp(1, 100);
    let min_q = opts.min_quality.clamp(1, init_q);

    let first = encode_rgba(
        img.width(),
        img.height(),
        img.rgba(),
        opts.format,
        init_q,
        opts.background_rgb,
    )?;
    let Some(limit) = opts.max_bytes else {
        return Ok(EncodedImage {
            width: img.width(),
            height: img.height(),
            format: opts.format,
            mime_type: opts.format.mime_type(),
            quality: init_q,
            downscaled: false,
            bytes: first,
        });
    };
    if first.len() <= limit {
        return Ok(EncodedImage {
            width: img.width(),
            height: img.height(),
            format: opts.format,
            mime_type: opts.format.mime_type(),
            quality: init_q,
            downscaled: false,
            bytes: first,
        });
    }

    // Step 1: binary search quality when an active encoder supports lossy quality for `format`.
    let lossy = format_supports_lossy_quality(opts.format);
    let mut smallest_len = first.len();
    drop(first);
    if lossy && min_q < init_q {
        let mut lo = min_q;
        let mut hi = init_q.saturating_sub(1);
        let mut best_fit: Option<(u8, Vec<u8>)> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let cand = encode_rgba(
                img.width(),
                img.height(),
                img.rgba(),
                opts.format,
                mid,
                opts.background_rgb,
            )?;
            smallest_len = smallest_len.min(cand.len());
            if cand.len() <= limit {
                best_fit = Some((mid, cand));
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
        if let Some((q, bytes)) = best_fit {
            return Ok(EncodedImage {
                width: img.width(),
                height: img.height(),
                format: opts.format,
                mime_type: opts.format.mime_type(),
                quality: q,
                downscaled: false,
                bytes,
            });
        }
    }

    // Step 2: progressive downscale if permitted, stopping at `MIN_BOUNDED_DOWNSCALE_DIM`.
    if opts.allow_downscale {
        let mut cur = img.clone();
        let target_q = if lossy { min_q } else { init_q };
        let floor_w = cur.width().clamp(1, MIN_BOUNDED_DOWNSCALE_DIM);
        let floor_h = cur.height().clamp(1, MIN_BOUNDED_DOWNSCALE_DIM);
        while cur.width() > floor_w || cur.height() > floor_h {
            let nw = ((cur.width() as f32) * 0.75).floor().max(floor_w as f32) as u32;
            let nh = ((cur.height() as f32) * 0.75).floor().max(floor_h as f32) as u32;
            let nw = if nw == cur.width() && cur.width() > floor_w {
                cur.width() - 1
            } else {
                nw
            };
            let nh = if nh == cur.height() && cur.height() > floor_h {
                cur.height() - 1
            } else {
                nh
            };
            if nw == cur.width() && nh == cur.height() {
                break;
            }
            cur = resize_image(&cur, nw, nh, ResizeFilter::BoxAverage)?;
            let cand = encode_rgba(
                cur.width(),
                cur.height(),
                cur.rgba(),
                opts.format,
                target_q,
                opts.background_rgb,
            )?;
            smallest_len = smallest_len.min(cand.len());
            if cand.len() <= limit {
                return Ok(EncodedImage {
                    width: cur.width(),
                    height: cur.height(),
                    format: opts.format,
                    mime_type: opts.format.mime_type(),
                    quality: target_q,
                    downscaled: true,
                    bytes: cand,
                });
            }
        }
    }

    Err(ImageRasterError::SizeBoundExceeded {
        actual: smallest_len,
        limit,
    })
}

/// Runs the complete client raster pipeline on an already-decoded [`DecodedImage`]:
/// EXIF orientation -> crop (+ optional circular mask) -> fit resize -> bounded encode.
pub fn process_decoded_image(
    img: &DecodedImage,
    opts: ImagePipelineOptions,
) -> Result<EncodedImage, ImageRasterError> {
    let mut cur = if let Some(ori) = opts.orientation {
        apply_exif_orientation(img, ori)?
    } else {
        img.clone()
    };
    let crop_rect = match (opts.crop, opts.normalized_crop) {
        (Some(r), _) => Some(r),
        (None, Some(norm)) => Some(norm.to_pixel_rect(cur.width(), cur.height())?),
        (None, None) => None,
    };
    if let Some(rect) = crop_rect {
        cur = crop_image(&cur, rect, opts.circular_mask)?;
    } else if opts.circular_mask {
        let full = CropRect::new(0, 0, cur.width(), cur.height());
        cur = crop_image(&cur, full, true)?;
    }
    if let Some((max_w, max_h)) = opts.max_dimensions {
        cur = fit_within(&cur, max_w, max_h, opts.filter)?;
    }
    encode_image_bounded(&cur, opts.encode)
}

/// Runs the complete client raster pipeline directly from raw encoded image bytes (PNG, JPEG, WebP,
/// etc.), automatically detecting and applying EXIF orientation (`1..=8`) unless overridden.
pub fn process_image_pipeline(
    encoded_bytes: &[u8],
    mut opts: ImagePipelineOptions,
) -> Result<EncodedImage, ImageRasterError> {
    if opts.orientation.is_none() {
        opts.orientation = parse_exif_orientation(encoded_bytes);
    }
    let decoded =
        decode_encoded_bytes_scaled(encoded_bytes, None).map_err(ImageRasterError::Decode)?;
    process_decoded_image(&decoded, opts)
}
