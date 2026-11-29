//! Cached quantized image drawing with lock-free handle fast path, placeholder fallback +
//! async bucket upgrade, `ImageSrc::EncodedBytes` re-hydration, and `MipmapMode::Linear`
//! minification (`--features skia`).

use nve_engine::LayoutRect;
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
