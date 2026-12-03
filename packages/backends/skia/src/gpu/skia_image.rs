//! Cached quantized image drawing with lock-free handle fast path, placeholder fallback +
//! async bucket upgrade, `ImageSrc::EncodedBytes` re-hydration, and `MipmapMode::Linear`
//! minification.

use std::sync::Once;

use nve_engine::LayoutRect;
use nve_layout::image_place::{
    compute_matrix_sampling_flags, compute_scaled_dimensions, resolve_sampling_mode,
    ResolvedSampling,
};
use nve_resources::image::{checked_rgba_len, DecodedImage, ImageDecodeError};
use nve_store::{NodeStore, ResourceId};
use nve_tables::tables::{ImageFit, ImageSampling, ImageSrc, ImageSrcView};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::{
    canvas::SrcRectConstraint, Canvas, CubicResampler, FilterMode, MipmapMode, Paint, Rect,
    SamplingOptions,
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
    sampling: ImageSampling,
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
                canvas, image_paint, rect, radius, fit, sampling, &sk_img, nat_w, nat_h, dec_w,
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
        canvas, image_paint, rect, radius, fit, sampling, &sk_img, nat_w, nat_h, dec_w, dec_h,
    );
    effective_handle
}

/// Resolves shared [`ImageSampling`] plus physical draw ratio into Skia [`SamplingOptions`].
#[inline]
pub(crate) fn resolve_skia_sampling(
    sampling: ImageSampling, is_exact: bool, is_minifying: bool,
) -> SamplingOptions {
    match resolve_sampling_mode(sampling, is_exact, is_minifying) {
        ResolvedSampling::Nearest => SamplingOptions::new(FilterMode::Nearest, MipmapMode::None),
        ResolvedSampling::Linear => SamplingOptions::new(FilterMode::Linear, MipmapMode::None),
        ResolvedSampling::Trilinear => SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear),
        ResolvedSampling::Cubic => SamplingOptions::from(CubicResampler::mitchell()),
    }
}

/// Computes `(is_exact, is_minifying)` from the canvas's live `local_to_device` CTM.
#[inline]
pub(crate) fn compute_ctm_sampling_flags(
    canvas: &Canvas, dst_w: f32, dst_h: f32, src_w: f32, src_h: f32, allow_exact: bool,
) -> (bool, bool) {
    let m = canvas.local_to_device();
    compute_matrix_sampling_flags(
        m.rc(0, 0), m.rc(1, 0), m.rc(0, 1), m.rc(1, 1),
        m.rc(3, 0), m.rc(3, 1), m.rc(3, 3),
        dst_w, dst_h, src_w, src_h, allow_exact,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_resolved_skia_image(
    canvas: &Canvas, image_paint: &Paint, rect: LayoutRect, radius: f32, fit: ImageFit,
    sampling: ImageSampling, sk_img: &skia_safe::Image, nat_w: u32, nat_h: u32, dec_w: u32, dec_h: u32,
) {
    let Some(p) = compute_image_placement_scaled(rect, nat_w, nat_h, dec_w, dec_h, fit) else { return };
    canvas.save();
    apply_clip(canvas, rect, radius);
    let src_r = Rect::from_xywh(p.src_x, p.src_y, p.src_w, p.src_h);
    let dst_r = Rect::from_xywh(p.dst_x, p.dst_y, p.dst_w, p.dst_h);
    let (is_exact, is_minifying) = compute_ctm_sampling_flags(canvas, p.dst_w, p.dst_h, p.src_w, p.src_h, true);
    let opts = resolve_skia_sampling(sampling, is_exact, is_minifying);
    canvas.draw_image_rect_with_sampling_options(sk_img, Some((&src_r, SrcRectConstraint::Strict)), dst_r, opts, image_paint);
    canvas.restore();
}

#[cfg(test)]
mod sampling_tests {
    use super::*;
    use skia_safe::surfaces;

    #[test]
    fn resolve_skia_sampling_covers_all_modes_and_ratios() {
        // Nearest ignores exact/minify/magnify
        for (ex, min) in [(true, false), (false, true), (false, false)] {
            let s = resolve_skia_sampling(ImageSampling::Nearest, ex, min);
            assert!(!s.use_cubic && s.filter == FilterMode::Nearest && s.mipmap == MipmapMode::None);
        }
        // Linear always bilinear without mipmaps
        for (ex, min) in [(true, false), (false, true), (false, false)] {
            let s = resolve_skia_sampling(ImageSampling::Linear, ex, min);
            assert!(!s.use_cubic && s.filter == FilterMode::Linear && s.mipmap == MipmapMode::None);
        }
        // Auto: exact -> Nearest, minifying -> Linear+MipmapLinear, magnifying -> Linear+None
        let auto_ex = resolve_skia_sampling(ImageSampling::Auto, true, false);
        assert!(!auto_ex.use_cubic && auto_ex.filter == FilterMode::Nearest && auto_ex.mipmap == MipmapMode::None);
        let auto_min = resolve_skia_sampling(ImageSampling::Auto, false, true);
        assert!(!auto_min.use_cubic && auto_min.filter == FilterMode::Linear && auto_min.mipmap == MipmapMode::Linear);
        let auto_mag = resolve_skia_sampling(ImageSampling::Auto, false, false);
        assert!(!auto_mag.use_cubic && auto_mag.filter == FilterMode::Linear && auto_mag.mipmap == MipmapMode::None);
        // High: exact -> Nearest, minifying -> Linear+MipmapLinear, magnifying -> Cubic Mitchell
        let hi_ex = resolve_skia_sampling(ImageSampling::High, true, false);
        assert!(!hi_ex.use_cubic && hi_ex.filter == FilterMode::Nearest && hi_ex.mipmap == MipmapMode::None);
        let hi_min = resolve_skia_sampling(ImageSampling::High, false, true);
        assert!(!hi_min.use_cubic && hi_min.filter == FilterMode::Linear && hi_min.mipmap == MipmapMode::Linear);
        let hi_mag = resolve_skia_sampling(ImageSampling::High, false, false);
        assert!(hi_mag.use_cubic && hi_mag.cubic == CubicResampler::mitchell());
    }

    #[test]
    fn ctm_sampling_flags_respect_transform_scale_and_rotation() {
        let mut surface = surfaces::raster_n32_premul((256, 256)).expect("raster surface");
        let c = surface.canvas();

        // 1:1 identity CTM -> exact, not minifying
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (true, false));
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, false), (false, false));

        // CSS `transform: scale(0.25)` on a 100x100 logical box with 100x100 source -> 25px physical => minifying!
        c.save();
        c.scale((0.25, 0.25));
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, true));
        c.restore();

        // DPR=2 + CSS `transform: scale(0.5)` -> net physical scale 1.0 => exact 1:1!
        c.save();
        c.scale((2.0, 2.0));
        c.scale((0.5, 0.5));
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (true, false));
        c.restore();

        // CSS `transform: scale(2.0)` -> magnifying!
        c.save();
        c.scale((2.0, 2.0));
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, false));
        c.restore();

        // Non-axis-aligned rotation (45 deg) at 1.0 scale -> not exact, not minifying!
        c.save();
        c.rotate(45.0, None);
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, false));
        c.restore();

        // Zero-scale (`transform: scale(0)`) -> never exact, never minifying (no GPU mipgen for 0px draw!)
        c.save();
        c.scale((0.0, 1.0));
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, false));
        c.restore();

        // High-shear matrix `[[1, 1], [0.99, 1]]` -> severe minor-axis compression => minifying!
        c.save();
        let shear = skia_safe::Matrix::new_all(1.0, 1.0, 0.0, 0.99, 1.0, 0.0, 0.0, 0.0, 1.0);
        c.concat(&shear);
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, true));
        c.restore();
    }
}
