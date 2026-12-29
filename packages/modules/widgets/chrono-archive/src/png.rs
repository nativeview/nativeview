//! RGBA PNG encoding helpers for `VariableBlurStyle` alpha masks and embedded raster image
//! attachments inside `.chrono-timeline` archives, delegating to `nativeview-codec`.

use nativeview_codec::raster::{RgbaFrame, encode_png};

/// Encodes an `RGBA8` (`4 * width * height` bytes) image into a valid PNG byte stream
/// via [`nativeview_codec::raster::encode_png`], zero-padding short input slices.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let w = width.max(1);
    let h = height.max(1);
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    let mut buf = vec![0u8; expected];
    let copy_len = rgba.len().min(expected);
    buf[..copy_len].copy_from_slice(&rgba[..copy_len]);
    encode_png(&RgbaFrame {
        width: w,
        height: h,
        rgba: buf,
    })
    .unwrap_or_default()
}

/// Generates a vertical alpha-gradient RGBA PNG mask for `VariableBlurStyle` (Filter tag 18).
///
/// Alpha ramps smoothly from `top_alpha` (`0.0..=1.0`) at `y = 0` to `bottom_alpha` at `y = height-1`.
pub fn generate_vertical_alpha_mask_png(
    width: u32,
    height: u32,
    top_alpha: f32,
    bottom_alpha: f32,
) -> Vec<u8> {
    let w = width.max(1);
    let h = height.max(2);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let denom = (h - 1) as f32;
    for y in 0..h {
        let t = (y as f32) / denom;
        let smooth = t * t * (3.0 - 2.0 * t);
        let a = (top_alpha + (bottom_alpha - top_alpha) * smooth).clamp(0.0, 1.0);
        let a_byte = (a * 255.0).round() as u8;
        for _ in 0..w {
            rgba.extend_from_slice(&[255, 255, 255, a_byte]);
        }
    }
    encode_rgba_png(w, h, &rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_png_header_and_iend() {
        let png = generate_vertical_alpha_mask_png(4, 16, 0.0, 1.0);
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }
}
