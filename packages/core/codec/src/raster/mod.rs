//! Single-source zero-dependency pure-Rust raster image codecs (hardened PNG decode/encode,
//! Baseline SOF0 JPEG decode/encode with EXIF orientation, premultiplied BoxAverage downscaling,
//! and bounded RFC 1950/1951 zlib inflate/deflate) shared by `nativeview-web-pack`,
//! `nativeview-server`, and `nativeview-image`.

mod inflate;
mod jpeg;
mod jpeg_dec;
mod png;

pub use inflate::{adler32, deflate_zlib_fixed_lz77, inflate_zlib_bounded};
pub use jpeg::{encode_jpeg, encode_jpeg_with_bg};
pub use jpeg_dec::decode_jpeg;
pub use png::{
    checked_png_rgba_len, crc32_png_chunk, decode_png, encode_png, encode_png_rgba, resize_rgba,
};

/// Decoded straight-alpha RGBA8888 pixel frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaFrame {
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// Tightly packed `width * height * 4` RGBA8888 pixels.
    pub rgba: Vec<u8>,
}

/// Hard safety limits enforced before decoding or allocating any raster image frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageDecodeLimits {
    /// Maximum encoded source payload bytes.
    pub max_source_bytes: usize,
    /// Maximum single-axis image dimension (width or height).
    pub max_dimension: u32,
    /// Maximum total decoded pixel count (`width * height`).
    pub max_pixels: u64,
}

impl Default for ImageDecodeLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 32 * 1024 * 1024,
            max_dimension: 16_384,
            max_pixels: 64_000_000,
        }
    }
}

pub(crate) fn check_dimensions(
    width: u32,
    height: u32,
    limits: ImageDecodeLimits,
) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err(format!("invalid zero image dimension {width}x{height}"));
    }
    if width > limits.max_dimension || height > limits.max_dimension {
        return Err(format!(
            "image dimensions {width}x{height} exceed max dimension {}",
            limits.max_dimension
        ));
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > limits.max_pixels {
        return Err(format!(
            "image pixel count {pixels} exceeds max pixels {}",
            limits.max_pixels
        ));
    }
    usize::try_from(pixels)
        .ok()
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| format!("image buffer size overflow for {width}x{height}"))
}
