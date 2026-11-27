//! Per-presenter `!Send` bounded `SlabLru` caches for Skia GPU/CPU rendering (`--features skia`):
//! `TypefaceFontCache`, `SkiaTextBlobCache`, `SkiaImageCache` (with GPU texture upload + `Arc::ptr_eq`
//! invalidation), `SkiaPluginCache` (with per-node `plugin_epoch` invalidation), and `MaskFilter`
//! blur cache.

use std::sync::Arc;

use nve_abi::xxh64;
use nve_engine::LayoutRect;
use nve_store::{NodeId as StoreNodeId, NodeStore, Rgba, TableEventBus};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::{self, DirectContext, DirectContextId};
use skia_safe::{
    images, AlphaType, BlurStyle, ColorType, Data, FontMgr, Image, ImageInfo, MaskFilter,
    TextBlob, Typeface,
};

use super::skia_graphics::GradientScratch;
use super::text_blob::{get_or_build_text_blob, CachedTextBlob, TextBlobKey, TypefaceCacheKey};
use crate::image_cache::DecodedImage;
use crate::raster::PixelBuffer;
use crate::slab_lru::SlabLru;
use crate::table_system::{SkiaSystemPaintCtx, SkiaTableRegistry};
use crate::text::{CosmicTextEngine, SkiaShapedRuns, TextAlign};

const MAX_TYPEFACES: usize = 128;
const MAX_TYPEFACE_BYTES: usize = 16 * 1024 * 1024;
const MAX_TEXT_BLOBS: usize = 2048;
const MAX_TEXT_BLOB_BYTES: usize = 16 * 1024 * 1024;
const MAX_SKIA_IMAGES: usize = 256;
const MAX_SKIA_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_SKIA_PLUGINS: usize = 256;
const MAX_SKIA_PLUGIN_BYTES: usize = 64 * 1024 * 1024;
const MAX_MASK_FILTERS: usize = 64;
const MAX_MASK_FILTER_BYTES: usize = 64 * 1024;

/// Live hit/miss/upload/eviction telemetry snapshot for [`super::SkiaCanvasRenderer`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RendererCacheStats {
    pub text_blob_hits: u64,
    pub text_blob_misses: u64,
    pub typeface_hits: u64,
    pub typeface_misses: u64,
    pub image_hits: u64,
    pub image_misses: u64,
    pub image_uploads: u64,
    pub plugin_hits: u64,
    pub plugin_misses: u64,
    pub plugin_rasterizations: u64,
    pub plugin_uploads: u64,
    pub mask_filter_hits: u64,
    pub mask_filter_misses: u64,
    pub evictions: u64,
    pub text_blob_entries: usize,
    pub typeface_entries: usize,
    pub image_entries: usize,
    pub plugin_entries: usize,
    pub live_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SkiaImageKey {
    src_hash: u64,
    src_len: u32,
    width: u32,
    height: u32,
    context_tag: u32,
}

struct CachedSkiaImage {
    /// Retains the exact `Arc<DecodedImage>` allocation so `Arc::ptr_eq` is immune to ABA address
    /// reuse when `ImageCache` replaces an entry under the same key.
    decoded: Arc<DecodedImage>,
    image: Image,
    gpu_backed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SkiaPluginKey {
    node_id_raw: u32,
    plugin_epoch: u32,
    pw: u32,
    ph: u32,
    inherited_text_color: u32,
    context_tag: u32,
}

struct CachedPluginImage {
    image: Option<Image>,
    gpu_backed: bool,
}

/// All per-presenter Skia caches and reusable scratch buffers. Owned inside a `RefCell` on
/// `!Send` `SkiaCanvasRenderer` so warm frames incur zero locking and zero heap churn.
pub(crate) struct SkiaRendererCaches {
    typefaces: SlabLru<TypefaceCacheKey, Typeface>,
    text_blobs: SlabLru<TextBlobKey, CachedTextBlob>,
    images: SlabLru<SkiaImageKey, CachedSkiaImage>,
    plugins: SlabLru<SkiaPluginKey, CachedPluginImage>,
    mask_filters: SlabLru<u32, MaskFilter>,
    shaped_scratch: SkiaShapedRuns,
    plugin_buf: PixelBuffer,
    plugin_rgba: Vec<u8>,
    pub(crate) grad_scratch: GradientScratch,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    active_context_id: Option<DirectContextId>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    active_context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    next_context_tag: u32,
    stats: RendererCacheStats,
}

impl SkiaRendererCaches {
    pub(crate) fn new() -> Self {
        Self {
            typefaces: SlabLru::with_initial_capacity(MAX_TYPEFACES, MAX_TYPEFACE_BYTES, 16),
            text_blobs: SlabLru::with_initial_capacity(MAX_TEXT_BLOBS, MAX_TEXT_BLOB_BYTES, 64),
            images: SlabLru::with_initial_capacity(MAX_SKIA_IMAGES, MAX_SKIA_IMAGE_BYTES, 32),
            plugins: SlabLru::with_initial_capacity(MAX_SKIA_PLUGINS, MAX_SKIA_PLUGIN_BYTES, 32),
            mask_filters: SlabLru::with_initial_capacity(MAX_MASK_FILTERS, MAX_MASK_FILTER_BYTES, 16),
            shaped_scratch: SkiaShapedRuns::default(),
            plugin_buf: PixelBuffer::new_transparent_rgba(0, 0),
            plugin_rgba: Vec::new(),
            grad_scratch: GradientScratch::default(),
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            active_context_id: None,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            active_context_tag: 0,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            next_context_tag: 1,
            stats: RendererCacheStats::default(),
        }
    }

    pub(crate) fn stats(&self) -> RendererCacheStats {
        let mut s = self.stats;
        s.text_blob_entries = self.text_blobs.len();
        s.typeface_entries = self.typefaces.len();
        s.image_entries = self.images.len();
        s.plugin_entries = self.plugins.len();
        s.evictions = self.typefaces.evictions()
            + self.text_blobs.evictions()
            + self.images.evictions()
            + self.plugins.evictions()
            + self.mask_filters.evictions();
        s.live_bytes = self.typefaces.live_bytes()
            + self.text_blobs.live_bytes()
            + self.images.live_bytes()
            + self.plugins.live_bytes()
            + self.mask_filters.live_bytes();
        s
    }

    pub(crate) fn reset_stats(&mut self) {
        self.stats = RendererCacheStats::default();
    }

    /// Drops every GPU-backed `skia_safe::Image` immediately. MUST be called before dropping or
    /// abandoning the associated Ganesh `DirectContext` / native GPU device.
    pub(crate) fn evict_gpu_entries(&mut self) {
        self.images.retain(|_, v| !v.gpu_backed);
        self.plugins.retain(|_, v| !v.gpu_backed);
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        {
            self.active_context_id = None;
            self.active_context_tag = 0;
        }
    }

    pub(crate) fn clear_all(&mut self) {
        self.typefaces.clear();
        self.text_blobs.clear();
        self.images.clear();
        self.plugins.clear();
        self.mask_filters.clear();
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        {
            self.active_context_id = None;
            self.active_context_tag = 0;
        }
    }

    /// Synchronizes the cache's active Ganesh context tag. If `direct_context` is abandoned or
    /// belongs to a different `DirectContextId`, all stale GPU textures are evicted immediately.
    /// Returns the `context_tag` (`0` for CPU raster / abandoned context, non-zero for live GPU).
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    pub(crate) fn sync_gpu_context(&mut self, direct_context: Option<&mut DirectContext>) -> u32 {
        let Some(dc) = direct_context else {
            return 0;
        };
        if dc.abandoned() {
            if self.active_context_id.is_some() {
                self.evict_gpu_entries();
            }
            return 0;
        }
        let id = dc.id();
        if self.active_context_id != Some(id) {
            if self.active_context_id.is_some() {
                self.evict_gpu_entries();
            }
            let tag = self.next_context_tag.max(1);
            self.next_context_tag = tag.wrapping_add(1).max(1);
            self.active_context_id = Some(id);
            self.active_context_tag = tag;
        }
        self.active_context_tag
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_or_build_text_blob(
        &mut self,
        font_mgr: &FontMgr,
        text_engine: &CosmicTextEngine,
        text: &str,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        wrap_width: Option<f32>,
        align_width: f32,
    ) -> Option<TextBlob> {
        get_or_build_text_blob(
            font_mgr,
            text_engine,
            &mut self.typefaces,
            &mut self.text_blobs,
            &mut self.shaped_scratch,
            text,
            font_size,
            font_weight,
            text_align,
            wrap_width,
            align_width,
            &mut self.stats.text_blob_hits,
            &mut self.stats.text_blob_misses,
            &mut self.stats.typeface_hits,
            &mut self.stats.typeface_misses,
        )
    }

    pub(crate) fn get_or_create_blur_filter(&mut self, sigma: f32) -> Option<MaskFilter> {
        let quantized = (sigma.clamp(0.5, 512.0) * 16.0).round() as u32;
        if let Some(hit) = self.mask_filters.get_mut(&quantized) {
            self.stats.mask_filter_hits = self.stats.mask_filter_hits.saturating_add(1);
            return Some(hit.clone());
        }
        self.stats.mask_filter_misses = self.stats.mask_filter_misses.saturating_add(1);
        let filter = MaskFilter::blur(BlurStyle::Normal, quantized as f32 / 16.0, false)?;
        self.mask_filters.insert(quantized, filter.clone(), 64);
        Some(filter)
    }

    pub(crate) fn get_or_upload_image(
        &mut self,
        src: &str,
        decoded: &Arc<DecodedImage>,
        context_tag: u32,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context: Option<&mut DirectContext>,
    ) -> Option<Image> {
        let key = SkiaImageKey {
            src_hash: xxh64(src.as_bytes(), 0),
            src_len: src.len() as u32,
            width: decoded.width,
            height: decoded.height,
            context_tag,
        };
        if let Some(entry) = self.images.get_mut(&key)
            && Arc::ptr_eq(&entry.decoded, decoded)
        {
            self.stats.image_hits = self.stats.image_hits.saturating_add(1);
            return Some(entry.image.clone());
        }
        self.stats.image_misses = self.stats.image_misses.saturating_add(1);

        let info = ImageInfo::new(
            (decoded.width as i32, decoded.height as i32),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        );
        let row_bytes = (decoded.width as usize) * 4;
        let raster = images::raster_from_data(&info, Data::new_copy(&decoded.rgba), row_bytes)?;

        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        let (final_img, gpu_backed) = if context_tag != 0
            && let Some(dc) = direct_context
            && !dc.abandoned()
        {
            if let Some(tex) =
                gpu::images::texture_from_image(dc, &raster, gpu::Mipmapped::No, gpu::Budgeted::Yes)
            {
                self.stats.image_uploads = self.stats.image_uploads.saturating_add(1);
                (tex, true)
            } else {
                (raster, false)
            }
        } else {
            (raster, false)
        };
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        let (final_img, gpu_backed) = (raster, false);

        let bytes = decoded.rgba.len().max(64);
        self.images.insert(
            key,
            CachedSkiaImage {
                decoded: Arc::clone(decoded),
                image: final_img.clone(),
                gpu_backed,
            },
            bytes,
        );
        Some(final_img)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_or_render_plugin(
        &mut self,
        node_id: StoreNodeId,
        plugin_epoch: u32,
        pw: u32,
        ph: u32,
        eff_scale: f32,
        inherited_text_color: Rgba,
        store: &NodeStore,
        registry: &SkiaTableRegistry,
        events: &mut TableEventBus,
        context_tag: u32,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context: Option<&mut DirectContext>,
    ) -> Option<Image> {
        let key = SkiaPluginKey {
            node_id_raw: node_id.raw(),
            plugin_epoch,
            pw,
            ph,
            inherited_text_color: inherited_text_color.0,
            context_tag,
        };
        if let Some(entry) = self.plugins.get_mut(&key) {
            self.stats.plugin_hits = self.stats.plugin_hits.saturating_add(1);
            return entry.image.clone();
        }
        self.stats.plugin_misses = self.stats.plugin_misses.saturating_add(1);
        self.stats.plugin_rasterizations = self.stats.plugin_rasterizations.saturating_add(1);

        self.plugin_buf.reset_transparent_rgba(pw, ph);
        let mut ctx = SkiaSystemPaintCtx {
            buffer: &mut self.plugin_buf,
            rect: LayoutRect {
                x: 0.0,
                y: 0.0,
                width: pw as f32,
                height: ph as f32,
            },
            clip_rect: None,
            scale_factor: eff_scale,
            opacity: 1.0,
            inherited_text_color,
            events,
        };
        let painted = registry.paint_node(&mut ctx, store, node_id);
        if painted == 0 {
            self.plugins.insert(
                key,
                CachedPluginImage {
                    image: None,
                    gpu_backed: false,
                },
                64,
            );
            return None;
        }

        self.plugin_buf.write_rgba8_into(&mut self.plugin_rgba);
        let info = ImageInfo::new(
            (pw as i32, ph as i32),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        );
        let raster =
            images::raster_from_data(&info, Data::new_copy(&self.plugin_rgba), (pw as usize) * 4)?;

        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        let (final_img, gpu_backed) = if context_tag != 0
            && let Some(dc) = direct_context
            && !dc.abandoned()
        {
            if let Some(tex) =
                gpu::images::texture_from_image(dc, &raster, gpu::Mipmapped::No, gpu::Budgeted::Yes)
            {
                self.stats.plugin_uploads = self.stats.plugin_uploads.saturating_add(1);
                (tex, true)
            } else {
                (raster, false)
            }
        } else {
            (raster, false)
        };
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        let (final_img, gpu_backed) = (raster, false);

        let bytes = ((pw as usize) * (ph as usize) * 4).max(64);
        self.plugins.insert(
            key,
            CachedPluginImage {
                image: Some(final_img.clone()),
                gpu_backed,
            },
            bytes,
        );
        Some(final_img)
    }
}
