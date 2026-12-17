//! Skia direct-paint leaf adapter for `nv.image` (`ImageSkiaSystem`).
//!
//! Connects [`nativeview_image::Image`] and [`nativeview_image::ImageCache`] to `nativeview-backend-skia` through the
//! generic `SkiaTableSystem::draw_direct` + `DirectPluginCache` extension point.

mod cache;
mod codec;

use std::sync::Arc;

use nativeview_backend_skia::{
    rect_is_valid, DirectPaintCtx, MemoryPressureLevel, PluginCanvas, SkiaPaintPhase,
    SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_engine::LayoutRect;
use nativeview_image::{
    compute_decode_bucket, compute_matrix_sampling_flags, compute_placement_scaled,
    format_encoded_bytes_key, read_image_src, resolve_sampling_mode, Framing, ImageCache,
    ImageLookup, ImageSampling, ImageSlotHandle, ImageSrcView, ResolvedSampling,
};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot};
use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{
    color_filters, BlendMode, Canvas, Color, CubicResampler, FilterMode, MipmapMode, Paint, Rect,
    SamplingOptions,
};

pub use cache::{ImageCacheStats, ImagePresenterCache, MAX_SKIA_IMAGES, MAX_SKIA_IMAGE_BYTES};
pub use codec::{register_skia_image_decoder, SkiaImageResourceDecoder};
pub use nativeview_image::{
    register_image_drag_contributor, Image, ImageDragContributor, ImageMeasureHook,
};

/// Direct-paint [`SkiaTableSystem`] for [`Image`] (`nv.image`).
///
/// Paints in [`SkiaPaintPhase::BeforeBorders`] (after background fill, strictly before inset
/// shadows, borders, text, and children) with a lock-free, zero-allocation warm fast path.
#[derive(Clone)]
pub struct ImageSkiaSystem {
    cache: Arc<ImageCache>,
}

impl Default for ImageSkiaSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageSkiaSystem {
    /// Creates an [`ImageSkiaSystem`] backed by [`ImageCache::shared()`] and registers Skia's
    /// native `Codec` decoder with `nativeview-image`.
    ///
    /// **Single-host note:** [`ImageCache::shared()`] holds a single process-wide wake sink, so
    /// this constructor assumes one live desktop host per process. Multi-host or isolated
    /// multi-tenant setups should construct via [`Self::with_cache`] with a per-host [`ImageCache`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache(ImageCache::shared())
    }

    /// Creates an [`ImageSkiaSystem`] backed by an explicit [`ImageCache`] (useful for isolated
    /// tests and multi-tenant hosts).
    #[must_use]
    pub fn with_cache(cache: Arc<ImageCache>) -> Self {
        register_skia_image_decoder();
        Self { cache }
    }

    #[inline]
    fn cache(&self) -> &ImageCache {
        &self.cache
    }
}

/// Registers [`ImageSkiaSystem`] onto `registry`.
pub fn register_image_skia(registry: &mut SkiaTableRegistry) {
    registry.register(ImageSkiaSystem::new());
}

impl SkiaTableSystem for ImageSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Image::slot()
    }

    #[inline]
    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::BeforeBorders
    }

    #[inline]
    fn paints_directly(&self) -> bool {
        true
    }

    #[inline]
    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    #[inline]
    fn begin_frame(&self) {
        self.cache().advance_frame_epoch();
    }

    fn trim_memory(&self, level: MemoryPressureLevel) {
        // Shared caches are trimmed once via `MemoryPressureHub::global()`; only trim private
        // non-hub-registered `ImageCache::new(...)` instances here to prevent N+1 double-trims.
        if !self.cache().is_hub_registered() {
            self.cache().trim_memory(level);
        }
    }

    fn set_wake_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.cache().set_wake_sink(sink);
    }

    fn clear_wake_pending(&self) {
        self.cache().clear_wake_pending();
    }

    fn draw_direct(&self, store: &NodeStore, node: NodeId, ctx: &mut DirectPaintCtx<'_>) {
        let rect = ctx.rect();
        if !rect_is_valid(rect) {
            return;
        }
        let Some(row) = store.try_row::<Image>(node) else {
            return;
        };
        let src_res = row.src();
        if src_res.is_none() {
            return;
        }

        let framing = row.framing();
        let fit = framing.fit;
        let sampling = row.sampling();
        let tint = row.tint();
        let scale = ctx.scale_factor();
        // A zoomed-in view box is shown larger than the box: decode for its displayed size.
        let (dst_w_px, dst_h_px) = framing
            .view_box
            .decode_target((rect.width * scale).max(1.0), (rect.height * scale).max(1.0));
        let plugin_epoch = ctx.plugin_epoch();
        let shared_cache = self.cache();

        enum ResolvedDraw {
            Ready {
                img: skia_safe::Image,
                dec_w: u32,
                dec_h: u32,
                nat_w: u32,
                nat_h: u32,
            },
            Skip,
        }

        let resolved = ctx.with_cache::<ImagePresenterCache, ResolvedDraw>(|presenter, gpu| {
            let context_tag = gpu.context_tag();
            let cached_handle = presenter.lookup_node_handle(node, src_res, plugin_epoch);

            // Lock-free warm fast path: 1 atomic load + SlabLru slot lookup (0 mutex, 0 URI hash, 0 alloc).
            let mut placeholder_gpu: Option<(
                skia_safe::Image,
                u32,
                u32,
                u32,
                u32,
                ImageSlotHandle,
            )> = None;
            if let Some(handle) = cached_handle
                && shared_cache.is_handle_live(handle)
                && let Some((sk_img, dec_w, dec_h, nat_w, nat_h)) =
                    presenter.get_cached_image_by_slot(handle.slot(), handle.decoded_id(), context_tag)
            {
                let needed_bucket = compute_decode_bucket(nat_w, nat_h, dst_w_px, dst_h_px, fit);
                if handle.satisfies(needed_bucket) {
                    return ResolvedDraw::Ready {
                        img: sk_img,
                        dec_w,
                        dec_h,
                        nat_w,
                        nat_h,
                    };
                }
                placeholder_gpu = Some((sk_img, dec_w, dec_h, nat_w, nat_h, handle));
            }

            let Some(view) = read_image_src(store, src_res) else {
                return ResolvedDraw::Skip;
            };
            let mut key_buf = [0u8; 48];
            let (src_key, inline_bytes): (&str, Option<&[u8]>) = match view {
                ImageSrcView::Url(url) => {
                    if url.is_empty() {
                        return ResolvedDraw::Skip;
                    }
                    (url, None)
                }
                ImageSrcView::EncodedBytes(bytes) => {
                    if bytes.is_empty() {
                        return ResolvedDraw::Skip;
                    }
                    (format_encoded_bytes_key(bytes, &mut key_buf), Some(bytes))
                }
            };

            let lookup = shared_cache.lookup_or_enqueue_for_draw(
                src_key,
                dst_w_px,
                dst_h_px,
                fit,
                || inline_bytes,
            );
            let (sk_img, dec_w, dec_h, nat_w, nat_h, effective_handle) = match lookup {
                ImageLookup::Hit { handle, image, .. } => {
                    let Some(sk_img) = presenter.get_or_upload_image_for_slot(
                        handle.map(ImageSlotHandle::slot),
                        &image,
                        gpu,
                    ) else {
                        presenter.store_node_handle(node, src_res, plugin_epoch, handle);
                        return ResolvedDraw::Skip;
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
                        let Some(sk_img) = presenter.get_or_upload_image_for_slot(
                            ph_handle.map(ImageSlotHandle::slot),
                            &ph_img,
                            gpu,
                        ) else {
                            presenter.store_node_handle(node, src_res, plugin_epoch, ph_handle);
                            return ResolvedDraw::Skip;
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
                        return ResolvedDraw::Skip;
                    }
                }
                ImageLookup::Failed => {
                    presenter.store_node_handle(node, src_res, plugin_epoch, None);
                    return ResolvedDraw::Skip;
                }
            };
            presenter.store_node_handle(node, src_res, plugin_epoch, effective_handle);
            ResolvedDraw::Ready {
                img: sk_img,
                dec_w,
                dec_h,
                nat_w,
                nat_h,
            }
        });

        if let ResolvedDraw::Ready {
            img,
            dec_w,
            dec_h,
            nat_w,
            nat_h,
        } = resolved
        {
            draw_resolved_skia_image(
                ctx,
                rect,
                framing,
                sampling,
                tint,
                &img,
                nat_w,
                nat_h,
                dec_w,
                dec_h,
            );
        }
    }
}

/// Resolves shared [`ImageSampling`] plus physical draw ratio into Skia [`SamplingOptions`].
#[inline]
pub fn resolve_skia_sampling(
    sampling: ImageSampling,
    is_exact: bool,
    is_minifying: bool,
) -> SamplingOptions {
    match resolve_sampling_mode(sampling, is_exact, is_minifying) {
        ResolvedSampling::Nearest => SamplingOptions::new(FilterMode::Nearest, MipmapMode::None),
        ResolvedSampling::Linear => SamplingOptions::new(FilterMode::Linear, MipmapMode::None),
        ResolvedSampling::Trilinear => {
            SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
        }
        ResolvedSampling::Cubic => SamplingOptions::from(CubicResampler::mitchell()),
    }
}

/// Computes `(is_exact, is_minifying)` from the canvas's live `local_to_device` CTM.
#[inline]
pub fn compute_ctm_sampling_flags(
    canvas: &Canvas,
    dst_w: f32,
    dst_h: f32,
    src_w: f32,
    src_h: f32,
    allow_exact: bool,
) -> (bool, bool) {
    let m = canvas.local_to_device();
    compute_matrix_sampling_flags(
        m.rc(0, 0),
        m.rc(1, 0),
        m.rc(0, 1),
        m.rc(1, 1),
        m.rc(3, 0),
        m.rc(3, 1),
        m.rc(3, 3),
        dst_w,
        dst_h,
        src_w,
        src_h,
        allow_exact,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_resolved_skia_image(
    ctx: &DirectPaintCtx<'_>,
    rect: LayoutRect,
    framing: Framing,
    sampling: ImageSampling,
    tint: Option<Rgba>,
    sk_img: &skia_safe::Image,
    nat_w: u32,
    nat_h: u32,
    dec_w: u32,
    dec_h: u32,
) {
    let Some(p) = compute_placement_scaled(
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        nat_w,
        nat_h,
        dec_w,
        dec_h,
        framing,
    ) else {
        return;
    };
    let canvas = ctx.target();
    canvas.save();
    ctx.apply_clip();
    let src_r = Rect::from_xywh(p.src_x, p.src_y, p.src_w, p.src_h);
    let dst_r = Rect::from_xywh(p.dst_x, p.dst_y, p.dst_w, p.dst_h);
    let (is_exact, is_minifying) =
        compute_ctm_sampling_flags(canvas, p.dst_w, p.dst_h, p.src_w, p.src_h, true);
    let opts = resolve_skia_sampling(sampling, is_exact, is_minifying);
    if let Some(c) = tint {
        let mut tinted: Paint = ctx.draw_paint().clone();
        let sk_color = Color::from_argb(c.a(), c.r(), c.g(), c.b());
        tinted.set_color_filter(color_filters::blend(sk_color, BlendMode::SrcIn));
        canvas.draw_image_rect_with_sampling_options(
            sk_img,
            Some((&src_r, SrcRectConstraint::Strict)),
            dst_r,
            opts,
            &tinted,
        );
    } else {
        canvas.draw_image_rect_with_sampling_options(
            sk_img,
            Some((&src_r, SrcRectConstraint::Strict)),
            dst_r,
            opts,
            ctx.draw_paint(),
        );
    }
    canvas.restore();
}

#[cfg(test)]
mod sampling_tests {
    use super::*;
    use skia_safe::surfaces;

    #[test]
    fn resolve_skia_sampling_covers_all_modes_and_ratios() {
        for (ex, min) in [(true, false), (false, true), (false, false)] {
            let s = resolve_skia_sampling(ImageSampling::Nearest, ex, min);
            assert!(
                !s.use_cubic && s.filter == FilterMode::Nearest && s.mipmap == MipmapMode::None
            );
        }
        for (ex, min) in [(true, false), (false, true), (false, false)] {
            let s = resolve_skia_sampling(ImageSampling::Linear, ex, min);
            assert!(
                !s.use_cubic && s.filter == FilterMode::Linear && s.mipmap == MipmapMode::None
            );
        }
        let auto_ex = resolve_skia_sampling(ImageSampling::Auto, true, false);
        assert!(
            !auto_ex.use_cubic
                && auto_ex.filter == FilterMode::Nearest
                && auto_ex.mipmap == MipmapMode::None
        );
        let auto_min = resolve_skia_sampling(ImageSampling::Auto, false, true);
        assert!(
            !auto_min.use_cubic
                && auto_min.filter == FilterMode::Linear
                && auto_min.mipmap == MipmapMode::Linear
        );
        let auto_mag = resolve_skia_sampling(ImageSampling::Auto, false, false);
        assert!(
            !auto_mag.use_cubic
                && auto_mag.filter == FilterMode::Linear
                && auto_mag.mipmap == MipmapMode::None
        );
        let hi_ex = resolve_skia_sampling(ImageSampling::High, true, false);
        assert!(
            !hi_ex.use_cubic
                && hi_ex.filter == FilterMode::Nearest
                && hi_ex.mipmap == MipmapMode::None
        );
        let hi_min = resolve_skia_sampling(ImageSampling::High, false, true);
        assert!(
            !hi_min.use_cubic
                && hi_min.filter == FilterMode::Linear
                && hi_min.mipmap == MipmapMode::Linear
        );
        let hi_mag = resolve_skia_sampling(ImageSampling::High, false, false);
        assert!(hi_mag.use_cubic && hi_mag.cubic == CubicResampler::mitchell());
    }

    #[test]
    fn ctm_sampling_flags_respect_transform_scale_and_rotation() {
        let mut surface = surfaces::raster_n32_premul((256, 256)).expect("raster surface");
        let c = surface.canvas();

        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true),
            (true, false)
        );
        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, false),
            (false, false)
        );

        c.save();
        c.scale((0.25, 0.25));
        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true),
            (false, true)
        );
        c.restore();

        c.save();
        c.scale((2.0, 2.0));
        c.scale((0.5, 0.5));
        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true),
            (true, false)
        );
        c.restore();

        c.save();
        c.scale((2.0, 2.0));
        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true),
            (false, false)
        );
        c.restore();

        c.save();
        c.rotate(45.0, None);
        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true),
            (false, false)
        );
        c.restore();

        c.save();
        c.scale((0.0, 1.0));
        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true),
            (false, false)
        );
        c.restore();

        c.save();
        let shear = skia_safe::Matrix::new_all(1.0, 1.0, 0.0, 0.99, 1.0, 0.0, 0.0, 0.0, 1.0);
        c.concat(&shear);
        assert_eq!(
            compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true),
            (false, true)
        );
        c.restore();
    }
}
