//! Thin error-mapping adapter over [`nativeview_codec::raster::encode_jpeg_with_bg`] (Baseline DCT
//! JFIF JPEG encoder, 4:4:4 YCbCr, quality `1..=100`).

use crate::raster::ImageRasterError;

/// Encodes straight-alpha RGBA8888 pixels into a standard Baseline JFIF JPEG (`quality` in
/// `1..=100`, compositing translucent pixels over `bg_rgb`).
pub fn encode_rgba_jpeg(
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
    bg_rgb: [u8; 3],
) -> Result<Vec<u8>, ImageRasterError> {
    if width == 0 || height == 0 || width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
        return Err(ImageRasterError::InvalidDimensions { width, height });
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ImageRasterError::InvalidDimensions { width, height })?;
    if rgba.len() != expected {
        return Err(ImageRasterError::InvalidBufferLength {
            expected,
            actual: rgba.len(),
        });
    }
    nativeview_codec::raster::encode_jpeg_with_bg(width, height, rgba, quality, bg_rgb)
        .map_err(|_| ImageRasterError::InvalidDimensions { width, height })
}
