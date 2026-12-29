//! RGBA PNG encoding helpers for `VariableBlurStyle` alpha masks and embedded raster image
//! attachments inside `.chrono-timeline` archives, delegating to `nativeview-codec`.

use nativeview_codec::raster::{checked_png_rgba_len, encode_png_rgba};

/// Encodes an `RGBA8` (`4 * width * height` bytes) image into a valid PNG byte stream via
/// [`nativeview_codec::raster::encode_png_rgba`], borrowing `rgba` without copying when long
/// enough, zero-padding short input slices, and returning an empty `Vec` on zero or overflowing
/// dimensions.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let Some(expected) = checked_png_rgba_len(width, height) else {
        return Vec::new();
    };
    if rgba.len() >= expected {
        return encode_png_rgba(width, height, &rgba[..expected]).unwrap_or_default();
    }
    let mut padded = vec![0u8; expected];
    padded[..rgba.len()].copy_from_slice(rgba);
    encode_png_rgba(width, height, &padded).unwrap_or_default()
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
    let Some(len) = checked_png_rgba_len(w, h) else {
        return Vec::new();
    };
    let mut rgba = Vec::with_capacity(len);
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
    use nativeview_codec::raster::{ImageDecodeLimits, decode_png};

    #[test]
    fn generates_valid_png_header_and_iend() {
        let png = generate_vertical_alpha_mask_png(4, 16, 0.0, 1.0);
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn encodes_wide_20k_by_1_png_and_round_trips() {
        let width = 20_000u32;
        let mut rgba = vec![0u8; (width as usize) * 4];
        rgba[..4].copy_from_slice(&[12, 34, 56, 255]);
        let tail = (width as usize - 1) * 4;
        rgba[tail..tail + 4].copy_from_slice(&[200, 150, 100, 128]);

        let png = encode_rgba_png(width, 1, &rgba);
        assert!(!png.is_empty(), "wide (20_000, 1) PNG must encode non-empty");
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        let decoded = decode_png(
            &png,
            ImageDecodeLimits {
                max_dimension: 32_768,
                ..ImageDecodeLimits::default()
            },
        )
        .expect("decode wide PNG");
        assert_eq!((decoded.width, decoded.height), (width, 1));
        assert_eq!(&decoded.rgba[..4], &[12, 34, 56, 255]);
        assert_eq!(&decoded.rgba[tail..tail + 4], &[200, 150, 100, 128]);
    }

    #[test]
    fn zero_pads_short_rgba_buffer_and_borrows_oversized_slice() {
        let short_png = encode_rgba_png(2, 2, &[10, 20, 30, 255, 40, 50]);
        let decoded = decode_png(&short_png, ImageDecodeLimits::default()).expect("decode short");
        assert_eq!(
            decoded.rgba,
            vec![10, 20, 30, 255, 40, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );

        let oversized = [1, 2, 3, 255, 9, 9, 9, 9];
        let sliced_png = encode_rgba_png(1, 1, &oversized);
        let decoded = decode_png(&sliced_png, ImageDecodeLimits::default()).expect("decode sliced");
        assert_eq!(decoded.rgba, vec![1, 2, 3, 255]);
    }

    #[test]
    fn rejects_zero_and_overflowing_dimensions_without_allocating() {
        for (w, h) in [
            (0, 4),
            (4, 0),
            (536_870_912, 1),
            (1_073_741_824, 1),
            (i32::MAX as u32, 1),
            (i32::MAX as u32, i32::MAX as u32),
            (u32::MAX, 1),
            (u32::MAX, u32::MAX),
        ] {
            assert!(encode_rgba_png(w, h, &[]).is_empty(), "encode_rgba_png must reject {w}x{h}");
        }
        assert!(generate_vertical_alpha_mask_png(i32::MAX as u32, i32::MAX as u32, 0.0, 1.0).is_empty());
        assert!(generate_vertical_alpha_mask_png(536_870_912, 2, 0.0, 1.0).is_empty());
        assert!(generate_vertical_alpha_mask_png(u32::MAX, u32::MAX, 0.0, 1.0).is_empty());
    }
}
