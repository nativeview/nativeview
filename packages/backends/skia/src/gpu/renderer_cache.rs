//! Per-presenter `!Send` bounded `SlabLru` caches for Skia GPU/CPU rendering:
//! zero-copy mmap base + inline variable-`wght` `Typeface` cache, `SkiaTextBlobCache`,
//! direct-paint plugin caches ([`DirectPluginCache`]), the plugin picture cache
//! ([`super::plugin_pictures`]), and `MaskFilter` blur cache.

use std::sync::Arc;

#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::{DirectContext, DirectContextId};
use skia_safe::{
    surfaces, BlurStyle, Color, FontMgr, Image, ImageFilter, ImageInfo, MaskFilter, Paint,
    PaintStyle, Path, PathBuilder, PathFillType, RRect, Rect, TextBlob,
};
#[cfg(test)]
use skia_safe::Typeface;

use super::external_texture::ExternalTextureCache;
use super::paragraph_blob::{CachedParagraphBlobs, MAX_PARAGRAPH_BLOBS, MAX_PARAGRAPH_BLOB_BYTES};
use super::plugin::direct::{CacheOp, DirectCacheEntry, DirectPluginCache};
use super::plugin_pictures::PluginPictureCache;
use super::shadow_geometry::{InsetShadowPathKey, ShadowNineSliceKey, ShadowNineSlicePlan};
use super::skia::mask::MaskSlotPool;
use super::skia_graphics::GradientScratch;
use super::text_blob::{
    get_or_build_text_blob, BaseTypefaceEntry, CachedTextBlob, TextBlobCacheCtx, TextBlobKey,
    TypefaceBacking, TypefaceResolveCtx,
};
use nativeview_store::lru::{FastBuildHasher, IdentityU64BuildHasher, SlabLru};
use nativeview_store::TableSlot;
use crate::text::{CosmicTextEngine, ShapedRuns};
use crate::text_cache::TextLayoutParams;
use crate::text_paragraph::ShapedParagraph;

pub(crate) const MAX_BASE_TYPEFACES: usize = 128;
/// Heap byte budget for in-memory (`Binary`) typefaces in `base_typefaces`; OS-mmap faces charge
/// `0` bytes toward this cap so large color emoji fonts are never evicted by heap budget.
pub(crate) const MAX_COPIED_TYPEFACE_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_TEXT_BLOBS: usize = 2048;
pub(crate) const MAX_TEXT_BLOB_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_SKIA_PLUGINS: usize = 8192;
pub(crate) const MAX_SKIA_PLUGIN_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_MASK_FILTERS: usize = 64;
pub(crate) const MAX_MASK_FILTER_BYTES: usize = 64 * 1024;
pub(crate) const MAX_SHADOW_TILES: usize = 128;
pub(crate) const MAX_SHADOW_TILE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_INSET_SHADOW_PATHS: usize = 256;
pub(crate) const MAX_INSET_SHADOW_PATH_BYTES: usize = 256 * 1024;
pub(crate) const MAX_FILTER_CHAINS: usize = 128;
pub(crate) const MAX_FILTER_CHAIN_BYTES: usize = 256 * 1024;

/// Cache key for compiled Skia `ImageFilter` chains (stage hash + `TileMode` discriminant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FilterChainKey {
    pub(crate) stage_hash: u64,
    pub(crate) tile: u8,
}

/// Live hit/miss/eviction telemetry snapshot for [`super::SkiaCanvasRenderer`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RendererCacheStats {
    /// Cached `TextBlob` lookup hits.
    pub text_blob_hits: u64,
    /// Cached `TextBlob` lookup misses (requiring shaping + blob construction).
    pub text_blob_misses: u64,
    /// Cached Skia `Typeface` lookup hits.
    pub typeface_hits: u64,
    /// Cached Skia `Typeface` lookup misses.
    pub typeface_misses: u64,
    /// Plugin pictures replayed from the cache.
    pub plugin_hits: u64,
    /// Plugin pictures recorded (every cache miss records once; replays never record).
    pub plugin_recordings: u64,
    /// Cached blur `MaskFilter` lookup hits.
    pub mask_filter_hits: u64,
    /// Cached blur `MaskFilter` lookup misses.
    pub mask_filter_misses: u64,
    /// Cached 9-slice shadow tile lookup hits.
    pub shadow_tile_hits: u64,
    /// Cached 9-slice shadow tile lookup misses.
    pub shadow_tile_misses: u64,
    /// Cached non-volatile inset shadow `Path` lookup hits.
    pub inset_shadow_path_hits: u64,
    /// Cached non-volatile inset shadow `Path` lookup misses.
    pub inset_shadow_path_misses: u64,
    /// Cached `ImageFilter` chain lookup hits (keyed by lowered stage hash + tile mode).
    pub image_filter_hits: u64,
    /// Cached `ImageFilter` chain lookup misses (requiring Skia `ImageFilter` construction).
    pub image_filter_misses: u64,
    /// Cumulative LRU evictions across all renderer caches.
    pub evictions: u64,
    /// Live entries in the `TextBlob` cache.
    pub text_blob_entries: usize,
    /// Live base entries in the `Typeface` cache.
    pub typeface_entries: usize,
    /// Live OS memory-mapped `Typeface` entries (zero heap budget).
    pub typeface_mmap_entries: usize,
    /// Live heap-copied `Typeface` entries.
    pub typeface_copied_entries: usize,
    /// Live variable-weight axis variant `Typeface` entries.
    pub typeface_variant_entries: usize,
    /// Live entries in the plugin `Picture` cache.
    pub plugin_entries: usize,
    /// Live entries in the blur `MaskFilter` cache.
    pub mask_filter_entries: usize,
    /// Live entries in the 9-slice shadow tile cache.
    pub shadow_tile_entries: usize,
    /// Live entries in the inset shadow `Path` cache.
    pub inset_shadow_path_entries: usize,
    /// Live entries in the stage-hash `ImageFilter` cache.
    pub image_filter_entries: usize,
    /// Estimated heap bytes held by cached typefaces.
    pub typeface_bytes: usize,
    /// Estimated heap bytes held by cached text blobs.
    pub text_blob_bytes: usize,
    /// Estimated heap bytes held by cached plugin pictures.
    pub plugin_bytes: usize,
    /// Estimated heap bytes held by cached blur mask filters.
    pub mask_filter_bytes: usize,
    /// Estimated heap bytes held by cached shadow tiles.
    pub shadow_tile_bytes: usize,
    /// Estimated heap bytes held by cached inset shadow paths.
    pub inset_shadow_path_bytes: usize,
    /// Estimated heap bytes held by cached `ImageFilter` chains.
    pub image_filter_bytes: usize,
    /// Total estimated live heap bytes across all renderer caches.
    pub live_bytes: usize,
}

/// All per-presenter Skia caches and reusable scratch buffers. Owned inside a `RefCell` on
/// `!Send` `SkiaCanvasRenderer` so warm frames incur zero locking and zero heap churn.
pub(crate) struct SkiaRendererCaches {
    pub(crate) base_typefaces: SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    pub(super) text_blobs: SlabLru<TextBlobKey, CachedTextBlob, IdentityU64BuildHasher>,
    pub(crate) paragraph_blobs: SlabLru<u64, Arc<CachedParagraphBlobs>, IdentityU64BuildHasher>,
    pub(crate) fallback_highlight_layouts: SlabLru<u64, nativeview_layout::TextLayout, IdentityU64BuildHasher>,
    pub(crate) highlight_rects_scratch: Vec<nativeview_layout::CaretRect>,
    pub(crate) direct_caches: Vec<DirectCacheEntry>,
    pub(crate) last_removed_cursor: crate::table_system::RemovedNodeCursor,
    pub(crate) external_textures: ExternalTextureCache,
    pub(crate) plugins: PluginPictureCache,
    pub(super) mask_filters: SlabLru<u32, MaskFilter, FastBuildHasher>,
    pub(super) shadow_tiles: SlabLru<ShadowNineSliceKey, Image, FastBuildHasher>,
    pub(super) inset_shadow_paths: SlabLru<InsetShadowPathKey, Path, FastBuildHasher>,
    pub(crate) image_filters: SlabLru<FilterChainKey, (nativeview_tables::filter::FilterStages, ImageFilter), FastBuildHasher>,
    pub(crate) shaped_scratch: ShapedRuns,
    pub(crate) para_shaped_scratch: ShapedParagraph,
    pub(crate) grad_scratch: GradientScratch,
    pub(crate) mask_scratch: MaskSlotPool,
    pub(crate) filter_scratch: Vec<Paint>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    active_context_id: Option<DirectContextId>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    active_context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    next_context_tag: u32,
    font_epoch: u64,
    pub(crate) stats: RendererCacheStats,
}

impl SkiaRendererCaches {
    pub(crate) fn new() -> Self {
        Self {
            base_typefaces: SlabLru::with_initial_capacity_and_hasher(MAX_BASE_TYPEFACES, MAX_COPIED_TYPEFACE_BYTES, 16, FastBuildHasher),
            text_blobs: SlabLru::with_initial_capacity_and_hasher(MAX_TEXT_BLOBS, MAX_TEXT_BLOB_BYTES, 64, IdentityU64BuildHasher),
            paragraph_blobs: SlabLru::with_initial_capacity_and_hasher(MAX_PARAGRAPH_BLOBS, MAX_PARAGRAPH_BLOB_BYTES, 16, IdentityU64BuildHasher),
            fallback_highlight_layouts: SlabLru::with_initial_capacity_and_hasher(MAX_PARAGRAPH_BLOBS, 4 * 1024 * 1024, 16, IdentityU64BuildHasher),
            highlight_rects_scratch: Vec::with_capacity(32),
            direct_caches: Vec::new(),
            last_removed_cursor: crate::table_system::RemovedNodeCursor::default(),
            external_textures: ExternalTextureCache::new(),
            plugins: PluginPictureCache::new(),
            mask_filters: SlabLru::with_initial_capacity_and_hasher(MAX_MASK_FILTERS, MAX_MASK_FILTER_BYTES, 16, FastBuildHasher),
            shadow_tiles: SlabLru::with_initial_capacity_and_hasher(MAX_SHADOW_TILES, MAX_SHADOW_TILE_BYTES, 16, FastBuildHasher),
            inset_shadow_paths: SlabLru::with_initial_capacity_and_hasher(MAX_INSET_SHADOW_PATHS, MAX_INSET_SHADOW_PATH_BYTES, 16, FastBuildHasher),
            image_filters: SlabLru::with_initial_capacity_and_hasher(MAX_FILTER_CHAINS, MAX_FILTER_CHAIN_BYTES, 16, FastBuildHasher),
            shaped_scratch: ShapedRuns::default(),
            para_shaped_scratch: ShapedParagraph::default(),
            grad_scratch: GradientScratch::default(),
            mask_scratch: MaskSlotPool::default(),
            filter_scratch: Vec::with_capacity(8),
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            active_context_id: None,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            active_context_tag: 0,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            next_context_tag: 1,
            font_epoch: 0,
            stats: RendererCacheStats::default(),
        }
    }

    /// Evicts cached typefaces, text blobs, paragraph blobs, and plugin pictures whenever
    /// [`CosmicTextEngine::font_epoch`] advances after custom font loading or live OS font-scale
    /// changes (`O(1)` single `u64` compare on steady frames).
    #[inline]
    pub(crate) fn sync_font_epoch(&mut self, epoch: u64) {
        if self.font_epoch != epoch {
            self.font_epoch = epoch;
            self.base_typefaces.clear();
            self.text_blobs.clear();
            self.paragraph_blobs.clear();
            self.fallback_highlight_layouts.clear();
            self.plugins.clear();
            for c in &mut self.direct_caches {
                c.run(CacheOp::Clear);
            }
        }
    }

    pub(crate) fn stats(&self) -> RendererCacheStats {
        let mut s = self.stats;
        s.text_blob_entries = self.text_blobs.len();
        s.typeface_entries = self.base_typefaces.len();
        let (mut mmap_count, mut copied_count, mut variant_count, mut raw_typeface_bytes) =
            (0usize, 0usize, 0usize, 0usize);
        for entry in self.base_typefaces.values() {
            match entry.backing {
                TypefaceBacking::Mmap => mmap_count += 1,
                TypefaceBacking::Heap => copied_count += 1,
                TypefaceBacking::Failed => {}
            }
            variant_count += entry.variants.len();
            raw_typeface_bytes = raw_typeface_bytes.saturating_add(entry.raw_bytes);
        }
        s.typeface_mmap_entries = mmap_count;
        s.typeface_copied_entries = copied_count;
        s.typeface_variant_entries = variant_count;
        (s.plugin_hits, s.plugin_recordings) = self.plugins.counters();
        s.plugin_entries = self.plugins.len();
        s.mask_filter_entries = self.mask_filters.len();
        s.shadow_tile_entries = self.shadow_tiles.len();
        s.inset_shadow_path_entries = self.inset_shadow_paths.len();
        s.image_filter_entries = self.image_filters.len();
        s.evictions = self.base_typefaces.evictions()
            .saturating_add(self.text_blobs.evictions())
            .saturating_add(self.plugins.evictions())
            .saturating_add(self.mask_filters.evictions())
            .saturating_add(self.shadow_tiles.evictions())
            .saturating_add(self.inset_shadow_paths.evictions())
            .saturating_add(self.image_filters.evictions());
        s.typeface_bytes = raw_typeface_bytes;
        s.text_blob_bytes = self.text_blobs.live_bytes();
        s.plugin_bytes = self.plugins.live_bytes();
        s.mask_filter_bytes = self.mask_filters.live_bytes();
        s.shadow_tile_bytes = self.shadow_tiles.live_bytes();
        s.inset_shadow_path_bytes = self.inset_shadow_paths.live_bytes();
        s.image_filter_bytes = self.image_filters.live_bytes();
        s.live_bytes = [
            s.typeface_bytes, s.text_blob_bytes, s.plugin_bytes,
            s.mask_filter_bytes, s.shadow_tile_bytes, s.inset_shadow_path_bytes,
            s.image_filter_bytes,
        ].into_iter().fold(0usize, usize::saturating_add);
        s
    }

    pub(crate) fn reset_stats(&mut self) {
        self.stats = RendererCacheStats::default();
        self.plugins.reset_counters();
    }

    pub(crate) fn inspect_direct_cache<T: DirectPluginCache, R>(&self, slot: TableSlot, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.direct_caches.iter().find(|e| e.slot() == slot).and_then(|e| e.get::<T>()).map(f)
    }

    pub(crate) fn inspect_direct_cache_mut<T: DirectPluginCache, R>(&mut self, slot: TableSlot, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.direct_caches.iter_mut().find(|e| e.slot() == slot).and_then(|e| e.get_mut::<T>()).map(f)
    }

    pub(crate) fn evict_gpu_context_and_external_textures(&mut self) {
        self.external_textures.evict_gpu();
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        {
            self.active_context_id = None;
            self.active_context_tag = 0;
        }
    }

    /// Drops every GPU-backed texture (external textures + direct-paint plugin caches) immediately.
    /// MUST be called before dropping or abandoning the associated Ganesh `DirectContext` / native
    /// GPU device.
    pub(crate) fn evict_gpu_entries(&mut self) {
        self.evict_gpu_context_and_external_textures();
        self.mask_scratch.clear_images();
        for c in &mut self.direct_caches { c.run(CacheOp::EvictGpu); }
    }

    pub(crate) fn trim_memory(&mut self, level: super::MemoryPressureLevel) {
        super::memory_pressure::trim_renderer_caches(self, level);
    }

    pub(crate) fn forget_removed_nodes(&mut self, log: &crate::table_system::RemovedNodeLog) {
        self.last_removed_cursor = log.end();
        self.plugins.forget_removed_nodes(log);
        for c in &mut self.direct_caches { c.run(CacheOp::Forget(log)); }
    }

    pub(crate) fn clear_all(&mut self) {
        self.base_typefaces.clear();
        self.text_blobs.clear();
        self.paragraph_blobs.clear();
        self.fallback_highlight_layouts.clear();
        self.last_removed_cursor = crate::table_system::RemovedNodeCursor::default();
        for c in &mut self.direct_caches { c.run(CacheOp::Clear); }
        self.external_textures.clear();
        self.plugins.clear();
        self.mask_filters.clear();
        self.shadow_tiles.clear();
        self.inset_shadow_paths.clear();
        self.image_filters.clear();
        self.filter_scratch.clear();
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
        let Some(dc) = direct_context.and_then(|dc| (!dc.abandoned()).then_some(dc)) else {
            if self.active_context_id.is_some() { self.evict_gpu_entries(); }
            return 0;
        };
        let id = dc.id();
        if self.active_context_id != Some(id) {
            if self.active_context_id.is_some() { self.evict_gpu_entries(); }
            let tag = self.next_context_tag.max(1);
            self.next_context_tag = tag.wrapping_add(1).max(1);
            self.active_context_id = Some(id);
            self.active_context_tag = tag;
        }
        self.active_context_tag
    }

    pub(crate) fn get_or_build_text_blob(
        &mut self,
        font_mgr: &FontMgr,
        text_engine: &CosmicTextEngine,
        text: &str,
        params: TextLayoutParams,
    ) -> Option<TextBlob> {
        self.sync_font_epoch(text_engine.font_epoch());
        let mut ctx = TextBlobCacheCtx {
            typefaces: TypefaceResolveCtx {
                font_mgr,
                text_engine,
                base_typefaces: &mut self.base_typefaces,
                hits: &mut self.stats.typeface_hits,
                misses: &mut self.stats.typeface_misses,
            },
            text_blobs: &mut self.text_blobs,
            shaped_scratch: &mut self.shaped_scratch,
            blob_hits: &mut self.stats.text_blob_hits,
            blob_misses: &mut self.stats.text_blob_misses,
        };
        get_or_build_text_blob(&mut ctx, text, params)
    }

    /// Returns a cached CTM-respecting Gaussian blur `MaskFilter` for `logical_sigma` (quantized
    /// to `1/64` px so HiDPI fractional sigmas like `0.25`/`0.3` logical px stay accurate without
    /// hitting an artificial `0.5` logical floor).
    pub(crate) fn get_or_create_gaussian_filter(&mut self, logical_sigma: f32) -> Option<MaskFilter> {
        if !logical_sigma.is_finite() || logical_sigma <= 0.0 {
            return None;
        }
        let clamped = logical_sigma.clamp(1.0 / 64.0, 16_384.0);
        let quantized = (clamped * 64.0).round().max(1.0) as u32;
        if let Some(hit) = self.mask_filters.get_mut(&quantized) {
            self.stats.mask_filter_hits = self.stats.mask_filter_hits.saturating_add(1);
            return Some(hit.clone());
        }
        self.stats.mask_filter_misses = self.stats.mask_filter_misses.saturating_add(1);
        let filter = MaskFilter::blur(BlurStyle::Normal, quantized as f32 / 64.0, true)?;
        self.mask_filters.insert(quantized, filter.clone(), 64);
        Some(filter)
    }

    /// Returns a borrowed cached pre-blurred minimal 1-bpp `Alpha8` 9-slice shadow mask (`SkImage`),
    /// rasterizing once on miss onto a CPU `Alpha8` surface tinted at draw time by `shadow_paint`.
    pub(crate) fn get_or_create_shadow_tile(
        &mut self,
        plan: &ShadowNineSlicePlan,
    ) -> Option<&Image> {
        if self.shadow_tiles.get_mut(&plan.key).is_some() {
            self.stats.shadow_tile_hits = self.stats.shadow_tile_hits.saturating_add(1);
            return self.shadow_tiles.get_mut(&plan.key).map(|img| &*img);
        }
        self.stats.shadow_tile_misses = self.stats.shadow_tile_misses.saturating_add(1);
        let info = ImageInfo::new_a8((plan.tile_side, plan.tile_side));
        let mut surface = surfaces::raster(&info, None, None)?;
        let rect_side = (plan.tile_side - 2 * plan.pad) as f32;
        let pad_f = plan.pad as f32;
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_style(PaintStyle::Fill);
        paint.set_color(Color::WHITE);
        paint.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, plan.q_sigma, true));
        let rrect = RRect::new_rect_xy(
            Rect::from_xywh(pad_f, pad_f, rect_side, rect_side),
            plan.q_radius,
            plan.q_radius,
        );
        surface.canvas().draw_rrect(rrect, &paint);
        let img = surface.image_snapshot();
        let bytes = (plan.tile_side as usize)
            .saturating_mul(plan.tile_side as usize)
            .max(64);
        self.shadow_tiles.insert(plan.key, img, bytes);
        self.shadow_tiles.get_mut(&plan.key).map(|img| &*img)
    }

    /// Returns a borrowed cached non-volatile `EvenOdd` `Path` for a blurred inset `box-shadow`.
    ///
    /// Skia Ganesh lowers blurred `draw_drrect` calls into fresh volatile paths that bypass its
    /// GPU blurred-mask cache; reusing a cached non-volatile `Path` lets Ganesh key and reuse the
    /// blurred mask texture across frames and identical-sized cards.
    pub(crate) fn get_or_create_inset_shadow_path(
        &mut self,
        key: InsetShadowPathKey,
        outer_rrect: RRect,
        hole_rect: nativeview_engine::LayoutRect,
        hole_r: f32,
        corner_curve: nativeview_tables::tables::CornerCurve,
    ) -> &Path {
        if self.inset_shadow_paths.get_mut(&key).is_some() {
            self.stats.inset_shadow_path_hits = self.stats.inset_shadow_path_hits.saturating_add(1);
            return self
                .inset_shadow_paths
                .get_mut(&key)
                .expect("cached inset shadow path");
        }
        self.stats.inset_shadow_path_misses = self.stats.inset_shadow_path_misses.saturating_add(1);
        let mut builder = PathBuilder::new();
        builder.set_fill_type(PathFillType::EvenOdd);
        builder.add_rrect(outer_rrect, None, None);
        if corner_curve == nativeview_tables::tables::CornerCurve::Continuous && hole_r > 0.01 {
            super::skia::shapes::append_continuous_rrect(&mut builder, hole_rect, hole_r);
        } else {
            let hole_rrect = RRect::new_rect_xy(
                Rect::from_xywh(hole_rect.x, hole_rect.y, hole_rect.width, hole_rect.height),
                hole_r,
                hole_r,
            );
            builder.add_rrect(hole_rrect, None, None);
        }
        let path = builder.detach();
        self.inset_shadow_paths.insert(key, path, 512);
        self.inset_shadow_paths
            .get_mut(&key)
            .expect("inserted inset shadow path")
    }


    #[cfg(test)]
    pub(crate) fn resolve_typeface_for_test(
        &mut self,
        font_mgr: &FontMgr,
        text_engine: &CosmicTextEngine,
        face_id: cosmic_text::fontdb::ID,
        weight: u16,
    ) -> Option<Typeface> {
        let mut ctx = TypefaceResolveCtx {
            font_mgr,
            text_engine,
            base_typefaces: &mut self.base_typefaces,
            hits: &mut self.stats.typeface_hits,
            misses: &mut self.stats.typeface_misses,
        };
        super::text_blob::resolve_typeface_with_variations(&mut ctx, face_id, nativeview_text::DEFAULT_FONT_SIZE, weight, &[])
            .map(|(tf, _)| tf)
    }

    #[cfg(test)]
    pub(crate) fn set_base_typefaces_cap_for_test(&mut self, max_entries: usize) {
        self.base_typefaces = SlabLru::with_initial_capacity_and_hasher(
            max_entries,
            MAX_COPIED_TYPEFACE_BYTES,
            max_entries.min(16),
            FastBuildHasher,
        );
    }

    #[cfg(test)]
    pub(crate) fn set_base_typefaces_byte_cap_for_test(&mut self, max_bytes: usize) {
        self.base_typefaces = SlabLru::with_initial_capacity_and_hasher(
            MAX_BASE_TYPEFACES,
            max_bytes,
            16,
            FastBuildHasher,
        );
    }
}
