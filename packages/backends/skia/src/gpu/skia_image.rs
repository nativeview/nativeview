//! Cached quantized image drawing with lock-free handle fast path, placeholder fallback +
//! async bucket upgrade, `ImageSrc::EncodedBytes` re-hydration, and `MipmapMode::Linear`
//! minification.

use std::sync::Once;

use nve_engine::LayoutRect;
use nve_layout::image_place::compute_scaled_dimensions;
use nve_resources::image::{checked_rgba_len, DecodedImage, ImageDecodeError};
use nve_store::{NodeStore, ResourceId};
use nve_tables::tables::{ImageFit, ImageSrc, ImageSrcView};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::{
    canvas::SrcRectConstraint, Canvas, FilterMode, MipmapMode, Paint, Rect, SamplingOptions,
};

use super::renderer_cache::SkiaRendererCaches;
use super::skia_primitives::{apply_clip, rect_is_valid};
use crate::image_cache::{
    compute_decode_bucket, compute_image_placement_scaled, ImageCache, ImageLookup, ImageSlotHandle,
};

#[inline]
fn lookup_encoded_bytes(
    store: Option<&NodeStore>,
    resource_id: ResourceId,
) -> Option<&[u8]> {
    if resource_id.is_none() {
        return None;
    }
    match store?.resource::<ImageSrc>(resource_id)? {
        ImageSrcView::EncodedBytes(bytes) if !bytes.is_empty() => Some(bytes),
        _ => None,
    }
}

static SKIA_CODEC_REGISTERED: Once = Once::new();

/// Registers Skia's native `skia_safe::Codec` decoder (JPEG, WebP, GIF) with `nve-resources`.
pub fn register_skia_codec_decoder() {
    SKIA_CODEC_REGISTERED.call_once(|| {
        nve_resources::register_image_decoder(decode_via_skia_codec);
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_image_cached(
    canvas: &Canvas,
    caches: &mut SkiaRendererCaches,
    image_paint: &Paint,
    rect: LayoutRect,
    radius: f32,
    src: &str,
    resolved: Option<ImageSlotHandle>,
    fit: ImageFit,
    scale: f32,
    resource_id: ResourceId,
    store: Option<&NodeStore>,
    context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut DirectContext>,
) -> Option<ImageSlotHandle> {
    if !rect_is_valid(rect) {
        return resolved;
    }
    register_skia_codec_decoder();
    let eff_scale = crate::gpu::sanitize_scale_factor(scale);
    let dst_w_px = (rect.width * eff_scale).max(1.0);
    let dst_h_px = (rect.height * eff_scale).max(1.0);
    let shared_cache = ImageCache::shared();

    // Fast path: pre-resolved `ImageSlotHandle` validated by one per-slot atomic `Acquire` load
    // (+ CLOCK second-chance mark) + inline quantized bucket check avoids BOTH the global mutex
    // lock AND URI hashing completely.
    let mut placeholder_gpu: Option<(skia_safe::Image, u32, u32, u32, u32, ImageSlotHandle)> = None;
    if let Some(handle) = resolved
        && shared_cache.is_handle_live(handle)
        && let Some((sk_img, dec_w, dec_h, nat_w, nat_h)) =
            caches.get_cached_image_by_slot(handle.slot(), handle.decoded_id(), context_tag)
    {
        let needed_bucket = compute_decode_bucket(nat_w, nat_h, dst_w_px, dst_h_px, fit);
        if handle.satisfies(needed_bucket) {
            draw_resolved_skia_image(
                canvas, image_paint, rect, radius, eff_scale, fit, &sk_img, nat_w, nat_h, dec_w,
                dec_h,
            );
            return Some(handle);
        }
        placeholder_gpu = Some((sk_img, dec_w, dec_h, nat_w, nat_h, handle));
    }

    let lookup = shared_cache.lookup_or_enqueue_for_draw(src, dst_w_px, dst_h_px, fit, || {
        lookup_encoded_bytes(store, resource_id)
    });
    let (sk_img, dec_w, dec_h, nat_w, nat_h, effective_handle) = match lookup {
        ImageLookup::Hit { handle, image, .. } => {
            let Some(sk_img) = caches.get_or_upload_image_for_slot(
                handle.map(ImageSlotHandle::slot),
                &image,
                context_tag,
                #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
                direct_context,
            ) else {
                return handle;
            };
            (
                sk_img,
                image.width(),
                image.height(),
                image.natural_width(),
                image.natural_height(),
                handle,
            )
        }
        ImageLookup::Pending { placeholder } => {
            if let Some((sk_img, dw, dh, nw, nh, h)) = placeholder_gpu {
                (sk_img, dw, dh, nw, nh, Some(h))
            } else if let Some((ph_handle, ph_img)) = placeholder {
                let Some(sk_img) = caches.get_or_upload_image_for_slot(
                    ph_handle.map(ImageSlotHandle::slot),
                    &ph_img,
                    context_tag,
                    #[cfg(any(
                        feature = "skia-metal",
                        feature = "skia-vulkan",
                        feature = "skia-d3d"
                    ))]
                    direct_context,
                ) else {
                    return ph_handle;
                };
                (
                    sk_img,
                    ph_img.width(),
                    ph_img.height(),
                    ph_img.natural_width(),
                    ph_img.natural_height(),
                    ph_handle,
                )
            } else {
                return resolved;
            }
        }
        ImageLookup::Failed => return None,
    };

    draw_resolved_skia_image(
        canvas, image_paint, rect, radius, eff_scale, fit, &sk_img, nat_w, nat_h, dec_w, dec_h,
    );
    effective_handle
}

#[allow(clippy::too_many_arguments)]
fn draw_resolved_skia_image(
    canvas: &Canvas,
    image_paint: &Paint,
    rect: LayoutRect,
    radius: f32,
    scale: f32,
    fit: ImageFit,
    sk_img: &skia_safe::Image,
    nat_w: u32,
    nat_h: u32,
    dec_w: u32,
    dec_h: u32,
) {
    let Some(placement) = compute_image_placement_scaled(rect, nat_w, nat_h, dec_w, dec_h, fit)
    else {
        return;
    };
    canvas.save();
    apply_clip(canvas, rect, radius);
    let src_r = Rect::from_xywh(
        placement.src_x,
        placement.src_y,
        placement.src_w,
        placement.src_h,
    );
    let dst_r = Rect::from_xywh(
        placement.dst_x,
        placement.dst_y,
        placement.dst_w,
        placement.dst_h,
    );
    let dst_phys_w = placement.dst_w * scale;
    let dst_phys_h = placement.dst_h * scale;
    let is_exact_1_to_1 = (dst_phys_w - placement.src_w).abs() < 0.01
        && (dst_phys_h - placement.src_h).abs() < 0.01;
    let is_minifying = dst_phys_w + 0.5 < placement.src_w || dst_phys_h + 0.5 < placement.src_h;
    let (filter, mipmap) = if is_exact_1_to_1 {
        (FilterMode::Nearest, MipmapMode::None)
    } else if is_minifying {
        (FilterMode::Linear, MipmapMode::Linear)
    } else {
        (FilterMode::Linear, MipmapMode::None)
    };
    canvas.draw_image_rect_with_sampling_options(
        sk_img,
        Some((&src_r, SrcRectConstraint::Strict)),
        dst_r,
        SamplingOptions::new(filter, mipmap),
        image_paint,
    );
    canvas.restore();
}
