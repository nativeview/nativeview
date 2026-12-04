//! Skia native `skia_safe::Codec` decoder registration for `nativeview-image` (JPEG, WebP, GIF, etc.).

use std::sync::Once;

use nativeview_image::cache::checked_rgba_len;
use nativeview_image::{compute_scaled_dimensions, DecodedImage, ImageDecodeError};

static SKIA_CODEC_REGISTERED: Once = Once::new();

/// Registers Skia's native `skia_safe::Codec` decoder (JPEG, WebP, GIF, etc.) with `nativeview-image`.
/// Idempotent and zero-allocation after the first call.
#[inline]
pub fn register_skia_image_decoder() {
    SKIA_CODEC_REGISTERED.call_once(|| {
        nativeview_image::register_image_decoder(decode_via_skia_codec);
    });
}

fn decode_via_skia_codec(
    bytes: &[u8],
    max_edge: Option<u32>,
) -> Option<Result<DecodedImage, ImageDecodeError>> {
    use skia_safe::{codec, AlphaType, Codec, ColorType, Data, ImageInfo};

    let data = Data::new_copy(bytes);
    let mut codec = Codec::from_data(data)?;
    let nat = codec.dimensions();
    if nat.width <= 0 || nat.height <= 0 {
        return Some(Err(ImageDecodeError::DimensionsOutOfBounds {
            width: nat.width.max(0) as u32,
            height: nat.height.max(0) as u32,
        }));
    }
    let nat_w = nat.width as u32;
    let nat_h = nat.height as u32;
    let max_dim = max_edge.unwrap_or(0);
    let (target_w, target_h) = if max_dim > 0 && nat_w.max(nat_h) > max_dim {
        let desired_scale = (max_dim as f32 / nat_w.max(nat_h) as f32).clamp(0.01, 1.0);
        let scaled = codec.get_scaled_dimensions(desired_scale);
        if scaled.width > 0 && scaled.height > 0 {
            (scaled.width as u32, scaled.height as u32)
        } else {
            compute_scaled_dimensions(nat_w, nat_h, max_dim)
        }
    } else {
        (nat_w, nat_h)
    };
    let out_len = match checked_rgba_len(target_w, target_h) {
        Ok(len) => len,
        Err(e) => return Some(Err(e)),
    };
    let info = ImageInfo::new(
        (target_w as i32, target_h as i32),
        ColorType::RGBA8888,
        AlphaType::Unpremul,
        None,
    );
    let row_bytes = (target_w as usize) * 4;
    let mut rgba = vec![0u8; out_len];
    match codec.get_pixels_with_options(&info, &mut rgba, row_bytes, None) {
        codec::Result::Success | codec::Result::IncompleteInput => {
            Some(DecodedImage::from_scaled_rgba(target_w, target_h, nat_w, nat_h, rgba))
        }
        other => Some(Err(ImageDecodeError::UnsupportedFormat(format!(
            "skia codec decode failed: {other:?}"
        )))),
    }
}
