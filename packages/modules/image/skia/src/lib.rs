//! Skia direct-paint leaf adapter for `nv.image` (`ImageSkiaSystem`).
//!
//! Connects [`nativeview_image::Image`] and [`nativeview_image::ImageCache`] to `nativeview-backend-skia` through the
//! generic `SkiaTableSystem::draw_direct` + `DirectPluginCache` extension point.

mod cache;
pub mod capture;
mod codec;
pub mod encode;
mod error_queue;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use nativeview_backend_skia::{
    rect_is_valid, CompositorTableSystem, DirectPaintCtx, MemoryPressureLevel, PluginCanvas,
    SkiaPaintPhase, SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_engine::LayoutRect;
use nativeview_image::{
    compute_decode_bucket, compute_matrix_sampling_flags, compute_placement_scaled,
    format_encoded_bytes_key, read_image_src, read_image_src_shared,
    resolve_sampling_mode, Framing, ImageCache, ImageFlags, ImageLookup, ImageSampling,
    ImageSlotHandle, ImageSrcView, InlineImageBytes, ResolvedSampling,
};
use nativeview_store::{EventBatchBuf, NodeId, NodeStore, NvTable, Rgba, SurfaceId, TableSlot};
use skia_safe::canvas::SrcRectConstraint;
use skia_safe::{
    color_filters, paint, BlendMode, Canvas, Color, CubicResampler, FilterMode, ImageFilter,
    MipmapMode, Paint, Rect, SamplingOptions,
};

use cache::PlaceholderSnapshot;
use error_queue::ImageErrorQueue;
pub use cache::{ImageCacheStats, ImagePresenterCache, MAX_SKIA_IMAGES, MAX_SKIA_IMAGE_BYTES};
pub use capture::{capture_subtree, capture_viewport, SkiaCaptureBackend};
pub use codec::{register_skia_image_decoder, SkiaImageResourceDecoder};
pub use encode::{register_skia_image_encoder, SkiaImageEncoder};
pub use nativeview_image::{
    register_image_drag_contributor, Image, ImageDragContributor, ImageMeasureHook,
};

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Direct-paint [`SkiaTableSystem`] for [`Image`] (`nv.image`).
///
/// Paints in [`SkiaPaintPhase::BeforeBorders`] (after background fill, strictly before inset
/// shadows, borders, text, and children) with a lock-free, zero-allocation warm fast path.
#[derive(Clone)]
pub struct ImageSkiaSystem {
    cache: Arc<ImageCache>,
    reduced_motion: Arc<AtomicBool>,
    wake_sink: Arc<Mutex<Option<WakeCallback>>>,
    errors: Arc<ImageErrorQueue>,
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
        register_skia_image_encoder();
        Self {
            cache,
            reduced_motion: Arc::new(AtomicBool::new(false)),
            wake_sink: Arc::new(Mutex::new(None)),
            errors: Arc::new(ImageErrorQueue::default()),
        }
    }

    #[inline]
    fn request_wake(&self) {
        let cb = self.wake_sink.lock().ok().and_then(|g| g.clone());
        if let Some(f) = cb {
            f();
        }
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

impl CompositorTableSystem for ImageSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Image::slot()
    }

    #[inline]
    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::BeforeBorders
    }

    #[inline]
    fn may_handle_remove_node(&self) -> bool {
        true
    }

    #[inline]
    fn remove_node(&self, node: NodeId) {
        self.errors.clear_node(node);
    }

    fn reset(&self) {
        self.errors.reset();
    }
}

impl SkiaTableSystem for ImageSkiaSystem {

    #[inline]
    fn paints_directly(&self) -> bool {
        true
    }

    #[inline]
    fn emits_events(&self) -> bool {
        true
    }

    #[inline]
    fn drain_events(&self, surface: SurfaceId, out: &mut EventBatchBuf) {
        self.errors.drain(surface, out);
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
        if let Ok(mut g) = self.wake_sink.lock() {
            *g = sink.clone();
        }
        self.cache().set_wake_sink(sink);
    }

    fn clear_wake_pending(&self) {
        self.cache().clear_wake_pending();
    }

    fn set_reduce_animations(&self, reduced: bool) {
        self.reduced_motion.store(reduced, Ordering::Relaxed);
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
            self.errors.clear_node(node);
            ctx.with_cache::<ImagePresenterCache, ()>(|presenter, _| {
                let (responsive, _) = presenter.split_mut();
                responsive.clear_node_placeholder(node);
            });
            return;
        }

        let framing = row.framing();
        let fit = framing.fit;
        let sampling = row.sampling();
        let tint = row.tint();
        let flags = row.image_flags();
        let scale = ctx.scale_factor();
        let base_w = ctx.target().base_layer_size().width;
        let viewport_w = if base_w > 0 {
            (base_w as f32 / scale.max(0.5)).max(1.0)
        } else {
            rect.width.max(1.0)
        };
        let reduced_motion = self.reduced_motion.load(Ordering::Relaxed);
        // A zoomed-in view box is shown larger than the box: decode for its displayed size.
        let (dst_w_px, dst_h_px) = framing
            .view_box
            .decode_target((rect.width * scale).max(1.0), (rect.height * scale).max(1.0));
        let plugin_epoch = ctx.plugin_epoch();
        let shared_cache = self.cache();
        let store_id = store.instance_id();
        let now = Instant::now();
        let has_srcset = !row.srcset().is_empty();

        enum ResolvedDraw {
            Ready {
                img: skia_safe::Image,
                dec_w: u32,
                dec_h: u32,
                nat_w: u32,
                nat_h: u32,
                blur_filter: Option<ImageFilter>,
                underlay: Option<(PlaceholderSnapshot, f32, Option<ImageFilter>)>,
            },
            Failed(u64),
            Skip,
        }

        let resolved = ctx.with_cache::<ImagePresenterCache, ResolvedDraw>(|presenter, gpu| {
            let (responsive, textures) = presenter.split_mut();
            let context_tag = gpu.context_tag();
            let Some(view) = read_image_src(store, src_res) else {
                responsive.clear_node_placeholder(node);
                return ResolvedDraw::Skip;
            };
            let mut key_buf = [0u8; 48];
            let (selected_url, encoded_slice, variant_hash): (Option<&str>, Option<&[u8]>, u64) =
                match view {
                    ImageSrcView::Url(url) => {
                        if has_srcset {
                            let sizes = (!row.sizes().is_empty()).then_some(row.sizes());
                            let Some((chosen, chosen_hash)) = responsive.select_url_with_hash(
                                store_id, node, src_res, plugin_epoch, url, row.srcset(), sizes, viewport_w, scale,
                            ) else {
                                responsive.clear_node_placeholder(node);
                                return ResolvedDraw::Skip;
                            };
                            (Some(chosen), None, chosen_hash)
                        } else {
                            if url.is_empty() {
                                responsive.clear_node_placeholder(node);
                                return ResolvedDraw::Skip;
                            }
                            (Some(url), None, 0)
                        }
                    }
                    ImageSrcView::EncodedBytes(bytes) => {
                        if bytes.is_empty() {
                            responsive.clear_node_placeholder(node);
                            return ResolvedDraw::Skip;
                        }
                        (None, Some(bytes), 0)
                    }
                };

            let cached_handle =
                textures.lookup_node_handle(node, src_res, variant_hash, plugin_epoch);
            let mut placeholder_gpu: Option<(
                skia_safe::Image,
                u32,
                u32,
                u32,
                u32,
                ImageSlotHandle,
            )> = None;
            // Lock-free, 0-alloc, 0-hash warm fast path (disjoint borrows across responsive & textures).
            if let Some(handle) = cached_handle
                && shared_cache.is_handle_live(handle)
                && let Some((sk_img, dec_w, dec_h, nat_w, nat_h)) =
                    textures.get_cached_image_by_slot(handle.slot(), handle.decoded_id(), context_tag)
            {
                let needed_bucket = compute_decode_bucket(nat_w, nat_h, dst_w_px, dst_h_px, fit);
                if handle.satisfies(needed_bucket) {
                    let underlay = if flags.contains(ImageFlags::BLUR_UP) {
                        responsive
                            .advance_reveal_loaded(
                                store_id, node, src_res, variant_hash, true, reduced_motion, now,
                            )
                            .map(|(ph, alpha)| (ph, alpha, textures.blur_filter()))
                    } else {
                        responsive.clear_node_placeholder(node);
                        None
                    };
                    return ResolvedDraw::Ready {
                        img: sk_img,
                        dec_w,
                        dec_h,
                        nat_w,
                        nat_h,
                        blur_filter: None,
                        underlay,
                    };
                }
                placeholder_gpu = Some((sk_img, dec_w, dec_h, nat_w, nat_h, handle));
            }

            // Cold/miss path: compute key & acquire retainable inline bytes only on miss.
            let (src_key, inline_bytes): (&str, Option<InlineImageBytes<'_>>) =
                match (selected_url, encoded_slice) {
                    (Some(url), _) => (url, None),
                    (None, Some(bytes)) => {
                        let shared = read_image_src_shared(store, src_res)
                            .unwrap_or(InlineImageBytes::Borrowed(bytes));
                        let key = format_encoded_bytes_key(bytes, &mut key_buf);
                        (key, Some(shared))
                    }
                    _ => return ResolvedDraw::Skip,
                };

            let lookup = shared_cache.lookup_or_enqueue_for_draw_shared(
                src_key,
                dst_w_px,
                dst_h_px,
                fit,
                || inline_bytes,
            );
            let mut blur_filter: Option<ImageFilter> = None;
            let mut underlay: Option<(PlaceholderSnapshot, f32, Option<ImageFilter>)> = None;
            let (sk_img, dec_w, dec_h, nat_w, nat_h, effective_handle) = match lookup {
                ImageLookup::Hit { handle, image, .. } => {
                    let Some(sk_img) = textures.get_or_upload_image_for_slot(
                        handle.map(ImageSlotHandle::slot),
                        &image,
                        gpu,
                    ) else {
                        textures.store_node_handle(node, src_res, variant_hash, plugin_epoch, handle);
                        return ResolvedDraw::Skip;
                    };
                    if flags.contains(ImageFlags::BLUR_UP) {
                        underlay = responsive
                            .advance_reveal_loaded(
                                store_id, node, src_res, variant_hash, true, reduced_motion, now,
                            )
                            .map(|(ph, alpha)| (ph, alpha, textures.blur_filter()));
                    } else {
                        responsive.clear_node_placeholder(node);
                    }
                    (sk_img, image.width(), image.height(), image.natural_width(), image.natural_height(), handle)
                }
                ImageLookup::Pending { placeholder } => {
                    if let Some((sk_img, dw, dh, nw, nh, h)) = placeholder_gpu {
                        (sk_img, dw, dh, nw, nh, Some(h))
                    } else if let Some((ph_handle, ph_img)) = placeholder {
                        let Some(sk_img) = textures.get_or_upload_image_for_slot(
                            ph_handle.map(ImageSlotHandle::slot),
                            &ph_img,
                            gpu,
                        ) else {
                            textures.store_node_handle(node, src_res, variant_hash, plugin_epoch, ph_handle);
                            return ResolvedDraw::Skip;
                        };
                        (sk_img, ph_img.width(), ph_img.height(), ph_img.natural_width(), ph_img.natural_height(), ph_handle)
                    } else if flags.contains(ImageFlags::BLUR_UP)
                        && let Some(ph_uri) = row.validated_placeholder_uri()
                        && let ImageLookup::Hit { handle, image, .. } =
                            shared_cache.lookup_or_enqueue_for_draw_shared(ph_uri, dst_w_px, dst_h_px, fit, || None)
                        && let Some(sk_img) = textures.get_or_upload_image_for_slot(
                            handle.map(ImageSlotHandle::slot),
                            &image,
                            gpu,
                        )
                    {
                        let snap = PlaceholderSnapshot {
                            image: sk_img.clone(),
                            dec_w: image.width(),
                            dec_h: image.height(),
                            nat_w: image.natural_width(),
                            nat_h: image.natural_height(),
                        };
                        if responsive.sync_reveal_pending(
                            store_id, node, src_res, variant_hash, true, reduced_motion, snap,
                        ) {
                            blur_filter = textures.blur_filter();
                        }
                        (sk_img, image.width(), image.height(), image.natural_width(), image.natural_height(), None)
                    } else {
                        responsive.clear_node_placeholder(node);
                        return ResolvedDraw::Skip;
                    }
                }
                ImageLookup::Failed => {
                    responsive.sync_reveal_error(store_id, node, src_res, variant_hash);
                    responsive.clear_node_placeholder(node);
                    textures.store_node_handle(node, src_res, variant_hash, plugin_epoch, None);
                    return ResolvedDraw::Failed(variant_hash);
                }
            };
            if blur_filter.is_none() {
                textures.store_node_handle(node, src_res, variant_hash, plugin_epoch, effective_handle);
            }
            ResolvedDraw::Ready { img: sk_img, dec_w, dec_h, nat_w, nat_h, blur_filter, underlay }
        });

        match resolved {
            ResolvedDraw::Ready {
                img,
                dec_w,
                dec_h,
                nat_w,
                nat_h,
                blur_filter,
                underlay,
            } => {
                self.errors.clear_node(node);
                if let Some((ph, alpha, ph_blur)) = underlay {
                    // Complementary crossfade (`1.0 - alpha`) prevents transparent primary pixels from
                    // snapping against an opaque placeholder when the reveal settles.
                    draw_resolved_skia_image(
                        ctx, rect, framing, sampling, tint, ImageFlags::NONE, ph_blur, (1.0 - alpha).clamp(0.0, 1.0),
                        &ph.image, ph.nat_w, ph.nat_h, ph.dec_w, ph.dec_h,
                    );
                    draw_resolved_skia_image(
                        ctx, rect, framing, sampling, tint, flags, None, alpha,
                        &img, nat_w, nat_h, dec_w, dec_h,
                    );
                    self.request_wake();
                } else {
                    draw_resolved_skia_image(
                        ctx, rect, framing, sampling, tint, flags, blur_filter, 1.0,
                        &img, nat_w, nat_h, dec_w, dec_h,
                    );
                }
            }
            ResolvedDraw::Failed(variant_hash) => {
                if self.errors.record_failure(node, src_res, variant_hash) {
                    self.request_wake();
                }
            }
            ResolvedDraw::Skip => {}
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
    flags: ImageFlags,
    blur_filter: Option<ImageFilter>,
    alpha: f32,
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
    let alpha_clamped = alpha.clamp(0.0, 1.0);
    if tint.is_some() || blur_filter.is_some() || alpha_clamped < 1.0 {
        let mut paint: Paint = ctx.draw_paint().clone();
        if alpha_clamped < 1.0 {
            paint.set_alpha_f(paint.alpha_f() * alpha_clamped);
        }
        if let Some(c) = tint {
            let sk_color = Color::from_argb(c.a(), c.r(), c.g(), c.b());
            paint.set_color_filter(color_filters::blend(sk_color, BlendMode::SrcIn));
        }
        if let Some(blur) = blur_filter {
            paint.set_image_filter(blur);
        }
        canvas.draw_image_rect_with_sampling_options(
            sk_img,
            Some((&src_r, SrcRectConstraint::Strict)),
            dst_r,
            opts,
            &paint,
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
    if flags.contains(ImageFlags::INSET_RING) && rect.width >= 2.0 && rect.height >= 2.0 {
        let mut ring = Paint::default();
        ring.set_anti_alias(true);
        ring.set_style(paint::Style::Stroke);
        ring.set_stroke_width(1.0);
        ring.set_color(Color::from_argb(28, 128, 128, 128));
        let inset = Rect::from_xywh(rect.x + 0.5, rect.y + 0.5, rect.width - 1.0, rect.height - 1.0);
        canvas.draw_rect(inset, &ring);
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
            let n = resolve_skia_sampling(ImageSampling::Nearest, ex, min);
            assert!(!n.use_cubic && n.filter == FilterMode::Nearest && n.mipmap == MipmapMode::None);
            let l = resolve_skia_sampling(ImageSampling::Linear, ex, min);
            assert!(!l.use_cubic && l.filter == FilterMode::Linear && l.mipmap == MipmapMode::None);
        }
        let auto_ex = resolve_skia_sampling(ImageSampling::Auto, true, false);
        assert!(!auto_ex.use_cubic && auto_ex.filter == FilterMode::Nearest);
        let auto_min = resolve_skia_sampling(ImageSampling::Auto, false, true);
        assert!(!auto_min.use_cubic && auto_min.mipmap == MipmapMode::Linear);
        let hi_mag = resolve_skia_sampling(ImageSampling::High, false, false);
        assert!(hi_mag.use_cubic && hi_mag.cubic == CubicResampler::mitchell());
    }

    #[test]
    fn ctm_sampling_flags_respect_transform_scale_and_rotation() {
        let mut surface = surfaces::raster_n32_premul((256, 256)).expect("raster surface");
        let c = surface.canvas();
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (true, false));
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, false), (false, false));
        c.save(); c.scale((0.25, 0.25));
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, true));
        c.restore();
        c.save(); c.rotate(45.0, None);
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, false));
        c.restore();
        c.save();
        let shear = skia_safe::Matrix::new_all(1.0, 1.0, 0.0, 0.99, 1.0, 0.0, 0.0, 0.0, 1.0);
        c.concat(&shear);
        assert_eq!(compute_ctm_sampling_flags(c, 100.0, 100.0, 100.0, 100.0, true), (false, true));
        c.restore();
    }
}
