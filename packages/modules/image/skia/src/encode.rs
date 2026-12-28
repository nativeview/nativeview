//! Skia native zero-copy [`ImageEncoder`] (`PNG`, `JPEG`, `WEBP`) registered with
//! `nativeview-image`.

use std::sync::{Arc, Once};

use nativeview_image::{register_image_encoder, ImageEncodeFormat, ImageEncoder, ImageRasterError};
use skia_safe::{jpeg_encoder, png_encoder, webp_encoder, AlphaType, ColorType, Data, ImageInfo};

static SKIA_ENCODER_REGISTERED: Once = Once::new();

/// Skia native [`ImageEncoder`] borrowing straight-alpha RGBA pixels through a zero-copy
/// immutable `skia_safe::Data::new_bytes` raster image + `peek_pixels()` and encoding directly
/// into `Vec<u8>` via `png_encoder`, `jpeg_encoder`, and `webp_encoder`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SkiaImageEncoder;

impl ImageEncoder for SkiaImageEncoder {
    fn name(&self) -> &'static str {
        "skia-encoder"
    }

    fn supports_lossy_quality(&self, format: ImageEncodeFormat) -> bool {
        matches!(format, ImageEncodeFormat::Jpeg | ImageEncodeFormat::Webp)
    }

    fn encode(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
        format: ImageEncodeFormat,
        quality: u8,
        bg_rgb: [u8; 3],
    ) -> Option<Result<Vec<u8>, ImageRasterError>> {
        if width == 0 || height == 0 {
            return Some(Err(ImageRasterError::InvalidDimensions { width, height }));
        }
        let Ok(w_i32) = i32::try_from(width) else {
            return Some(Err(ImageRasterError::InvalidDimensions { width, height }));
        };
        let Ok(h_i32) = i32::try_from(height) else {
            return Some(Err(ImageRasterError::InvalidDimensions { width, height }));
        };
        let expected = match (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
        {
            Some(n) => n,
            None => return Some(Err(ImageRasterError::InvalidDimensions { width, height })),
        };
        if rgba.len() != expected {
            return Some(Err(ImageRasterError::InvalidBufferLength {
                expected,
                actual: rgba.len(),
            }));
        }

        // Only allocate a scratch buffer for JPEG when translucent pixels actually require
        // compositing onto `bg_rgb`; opaque images borrow `rgba` directly with zero copies.
        let needs_flatten = format == ImageEncodeFormat::Jpeg
            && rgba.as_chunks::<4>().0.iter().any(|px| px[3] < 255);
        let owned_flattened;
        let pixels: &[u8] = if needs_flatten {
            let mut buf = Vec::with_capacity(rgba.len());
            for px in rgba.as_chunks::<4>().0 {
                let a = f32::from(px[3]) / 255.0;
                let r = (f32::from(px[0]) * a + f32::from(bg_rgb[0]) * (1.0 - a)).round() as u8;
                let g = (f32::from(px[1]) * a + f32::from(bg_rgb[1]) * (1.0 - a)).round() as u8;
                let b = (f32::from(px[2]) * a + f32::from(bg_rgb[2]) * (1.0 - a)).round() as u8;
                buf.extend_from_slice(&[r, g, b, 255]);
            }
            owned_flattened = buf;
            &owned_flattened
        } else {
            rgba
        };

        let info = ImageInfo::new(
            (w_i32, h_i32),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        );
        let row_bytes = (width as usize) * 4;
        // SAFETY: `pixels` stays alive and immutable across `data`, `sk_img`, and `pixmap`,
        // all of which are explicitly dropped before `pixels` / `owned_flattened` leave scope.
        let data = unsafe { Data::new_bytes(pixels) };
        let sk_img = skia_safe::images::raster_from_data(&info, data, row_bytes)?;
        let q = quality.clamp(1, 100);
        let mut out = Vec::new();
        let ok = {
            let Some(pixmap) = sk_img.peek_pixels() else {
                drop(sk_img);
                return None;
            };
            match format {
                ImageEncodeFormat::Png => {
                    png_encoder::encode(&pixmap, &mut out, &png_encoder::Options::default())
                }
                ImageEncodeFormat::Jpeg => jpeg_encoder::encode(
                    &pixmap,
                    &mut out,
                    &jpeg_encoder::Options {
                        quality: u32::from(q),
                        ..Default::default()
                    },
                ),
                ImageEncodeFormat::Webp => webp_encoder::encode(
                    &pixmap,
                    &mut out,
                    &webp_encoder::Options {
                        compression: webp_encoder::Compression::Lossy,
                        quality: f32::from(q),
                    },
                ),
            }
        };
        drop(sk_img);
        if ok && !out.is_empty() {
            Some(Ok(out))
        } else {
            None
        }
    }
}

/// Registers [`SkiaImageEncoder`] with `nativeview-image` (idempotent).
#[inline]
pub fn register_skia_image_encoder() {
    SKIA_ENCODER_REGISTERED.call_once(|| {
        register_image_encoder(Arc::new(SkiaImageEncoder));
    });
}
