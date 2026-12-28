//! Per-presenter bounded `SlabLru` Skia image texture cache (`ImagePresenterCache`) implementing
//! [`nativeview_backend_skia::DirectPluginCache`] so GPU textures drop strictly before native devices
//! (`[INV:gpu-context-loss-drop-order]`) and warm hits execute with zero Rust heap allocations.

use std::time::{Duration, Instant};

use nativeview_backend_skia::{
    DirectPaintGpu, DirectPluginCache, MemoryPressureLevel, RemovedNodeCursor, RemovedNodeLog,
};
use nativeview_image::{
    image_src_hash, DecodedImage, ImageRevealPhase, ImageRevealState, ImageSlot, ImageSlotHandle,
    PreparedSrcset,
};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, ResourceId};
use skia_safe::{image_filters, images, AlphaType, ColorType, Data, Image, ImageFilter, ImageInfo};

pub const MAX_SKIA_IMAGES: usize = 256;
pub const MAX_SKIA_IMAGE_BYTES: usize = 64 * 1024 * 1024;
/// Duration of the progressive blur-up crossfade after an async image arrives.
pub const BLUR_UP_REVEAL_DURATION: Duration = Duration::from_millis(220);

/// Slot-keyed GPU/CPU `SkImage` cache key: swapping the same URI overwrites its slot in-place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SkiaImageKey {
    pub(crate) slot: ImageSlot,
    pub(crate) context_tag: u32,
}

pub(crate) struct CachedSkiaImage {
    pub(crate) decoded_id: u64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) natural_width: u32,
    pub(crate) natural_height: u32,
    pub(crate) image: Image,
    pub(crate) gpu_backed: bool,
}

#[derive(Clone)]
pub(crate) struct PlaceholderSnapshot {
    pub(crate) image: Image,
    pub(crate) dec_w: u32,
    pub(crate) dec_h: u32,
    pub(crate) nat_w: u32,
    pub(crate) nat_h: u32,
}

#[derive(Clone, Copy, Default)]
struct NodeImageHandle {
    node_id: Option<NodeId>,
    src_res: ResourceId,
    variant_hash: u64,
    plugin_epoch: u64,
    handle: Option<ImageSlotHandle>,
}

/// Per-node cached [`PreparedSrcset`] + [`ImageRevealState`] avoiding per-draw parsing and
/// tracking generation-fenced timed progressive blur-up reveal.
#[derive(Default)]
struct NodeResponsiveState {
    store_id: u64,
    node_id: Option<NodeId>,
    src_res: ResourceId,
    plugin_epoch: u64,
    fallback_hash: u64,
    srcset_hash: u64,
    sizes_hash: u64,
    prepared: Option<PreparedSrcset>,
    reveal: ImageRevealState,
    reveal_sig: (u64, ResourceId, u64),
    reveal_gen: u64,
    reveal_started_at: Option<Instant>,
    placeholder: Option<PlaceholderSnapshot>,
}

/// Split responsive-selection & blur-up reveal state table borrowed independently of GPU textures.
#[derive(Default)]
pub(crate) struct ResponsiveNodeCache {
    entries: Vec<NodeResponsiveState>,
}

impl ResponsiveNodeCache {
    pub(crate) fn clear(&mut self) { self.entries.clear(); }
    pub(crate) fn clear_placeholders(&mut self) { for e in &mut self.entries { e.placeholder = None; } }
    pub(crate) fn clear_node_placeholder(&mut self, node: NodeId) {
        if let Some(e) = self.entries.get_mut(node.index()) && e.node_id == Some(node) {
            e.placeholder = None; e.reveal_started_at = None;
        }
    }
    pub(crate) fn forget_node(&mut self, node: NodeId) {
        if let Some(e) = self.entries.get_mut(node.index()) && e.node_id == Some(node) {
            *e = NodeResponsiveState::default();
        }
    }
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool { self.entries.is_empty() }
    fn entry_mut(&mut self, node: NodeId) -> &mut NodeResponsiveState {
        let idx = node.index();
        if idx >= self.entries.len() { self.entries.resize_with(idx + 1, NodeResponsiveState::default); }
        &mut self.entries[idx]
    }

    /// Selects the winning responsive `(url, precomputed_hash)` borrowing only `&self` after a
    /// one-time cold parse — zero allocations and zero hashing on warm draws.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn select_url_with_hash(
        &mut self,
        store_id: u64,
        node: NodeId,
        src_res: ResourceId,
        plugin_epoch: u64,
        fallback_url: &str,
        srcset: &str,
        sizes: Option<&str>,
        viewport_w: f32,
        dpr: f32,
    ) -> Option<(&str, u64)> {
        let entry = self.entry_mut(node);
        if entry.store_id == store_id
            && entry.node_id == Some(node)
            && entry.src_res == src_res
            && entry.plugin_epoch == plugin_epoch
            && entry.prepared.is_some()
        {
            return entry.prepared.as_ref()?.select_with_hash(viewport_w, dpr);
        }
        let fallback_hash = image_src_hash(fallback_url);
        let srcset_hash = image_src_hash(srcset);
        let sizes_hash = sizes.map_or(0, image_src_hash);
        if entry.store_id != store_id
            || entry.node_id != Some(node)
            || entry.src_res != src_res
            || entry.fallback_hash != fallback_hash
            || entry.srcset_hash != srcset_hash
            || entry.sizes_hash != sizes_hash
            || entry.prepared.is_none()
        {
            entry.store_id = store_id;
            entry.node_id = Some(node);
            entry.src_res = src_res;
            entry.fallback_hash = fallback_hash;
            entry.srcset_hash = srcset_hash;
            entry.sizes_hash = sizes_hash;
            entry.prepared = Some(PreparedSrcset::parse(fallback_url, srcset, sizes));
            entry.placeholder = None;
            entry.reveal_started_at = None;
        }
        entry.plugin_epoch = plugin_epoch;
        entry.prepared.as_ref()?.select_with_hash(viewport_w, dpr)
    }

    /// Records a pending blur-up placeholder; returns `true` when it should render blurred.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_reveal_pending(
        &mut self,
        store_id: u64,
        node: NodeId,
        src_res: ResourceId,
        variant_hash: u64,
        blur_up: bool,
        reduced_motion: bool,
        placeholder: PlaceholderSnapshot,
    ) -> bool {
        let entry = self.entry_mut(node);
        let sig = (store_id, src_res, variant_hash);
        if entry.node_id != Some(node) || entry.reveal_sig != sig {
            entry.store_id = store_id;
            entry.node_id = Some(node);
            entry.reveal_sig = sig;
            entry.reveal_started_at = None;
            entry.reveal_gen = entry.reveal.on_source_changed(blur_up, reduced_motion, false);
        } else {
            entry.reveal.set_reduced_motion(reduced_motion);
        }
        entry.placeholder = Some(placeholder);
        entry.reveal.is_blurred()
    }

    /// Advances timed blur-up reveal when the primary image is ready.
    /// Returns `Some((placeholder, sharp_alpha))` while the timed crossfade is still animating
    /// (caller should schedule a wake), or `None` once settled / cache-hit / reduced-motion.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn advance_reveal_loaded(
        &mut self,
        store_id: u64,
        node: NodeId,
        src_res: ResourceId,
        variant_hash: u64,
        blur_up: bool,
        reduced_motion: bool,
        now: Instant,
    ) -> Option<(PlaceholderSnapshot, f32)> {
        let entry = self.entry_mut(node);
        let sig = (store_id, src_res, variant_hash);
        if entry.node_id != Some(node) || entry.reveal_sig != sig {
            // Warm/initial cache hit: jump straight to Loaded with zero blur flash.
            entry.store_id = store_id;
            entry.node_id = Some(node);
            entry.reveal_sig = sig;
            entry.reveal_started_at = None;
            entry.placeholder = None;
            entry.reveal_gen = entry.reveal.on_source_changed(blur_up, reduced_motion, true);
            return None;
        }
        entry.reveal.set_reduced_motion(reduced_motion);
        if entry.reveal.phase() == ImageRevealPhase::Loaded {
            entry.reveal_started_at = None;
            entry.placeholder = None;
            return None;
        }
        let g = entry.reveal_gen;
        if entry.reveal.phase() == ImageRevealPhase::Placeholder {
            entry.reveal.on_load_complete(g);
            if entry.reveal.phase() == ImageRevealPhase::Revealing {
                entry.reveal_started_at = Some(now);
            } else {
                entry.reveal_started_at = None;
                entry.placeholder = None;
                return None;
            }
        }
        if entry.reveal.phase() == ImageRevealPhase::Revealing {
            let started = *entry.reveal_started_at.get_or_insert(now);
            let elapsed = now.saturating_duration_since(started);
            if reduced_motion || elapsed >= BLUR_UP_REVEAL_DURATION {
                entry.reveal.on_reveal_settled(g);
                entry.reveal_started_at = None;
                entry.placeholder = None;
                return None;
            }
            let t = (elapsed.as_secs_f32() / BLUR_UP_REVEAL_DURATION.as_secs_f32()).clamp(0.0, 1.0);
            if let Some(ph) = entry.placeholder.clone() {
                return Some((ph, t));
            }
            entry.reveal.on_reveal_settled(g);
            entry.reveal_started_at = None;
        } else {
            entry.reveal_started_at = None;
            entry.placeholder = None;
        }
        None
    }

    /// Marks the active source failed so stale placeholders and blur state clear cleanly.
    pub(crate) fn sync_reveal_error(
        &mut self,
        store_id: u64,
        node: NodeId,
        src_res: ResourceId,
        variant_hash: u64,
    ) {
        let Some(entry) = self.entries.get_mut(node.index()) else { return };
        if entry.node_id == Some(node) && entry.reveal_sig == (store_id, src_res, variant_hash) {
            let g = entry.reveal_gen;
            entry.reveal.on_load_error(g);
            entry.reveal_started_at = None;
            entry.placeholder = None;
        }
    }
}

/// Telemetry counters for [`ImagePresenterCache`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImageCacheStats {
    pub image_hits: u64,
    pub image_fast_hits: u64,
    pub image_misses: u64,
    pub image_uploads: u64,
    pub image_entries: usize,
    pub image_bytes: usize,
    pub evictions: u64,
}

/// GPU/CPU `SkImage` texture table + lock-free per-node handle cache (disjoint from responsive state).
pub(crate) struct TextureImageCache {
    pub(crate) images: SlabLru<SkiaImageKey, CachedSkiaImage, FastBuildHasher>,
    node_handles: Vec<NodeImageHandle>,
    blur_filter: Option<ImageFilter>,
    pub(crate) stats: ImageCacheStats,
}

impl TextureImageCache {
    fn new() -> Self {
        Self {
            images: SlabLru::with_initial_capacity_and_hasher(
                MAX_SKIA_IMAGES,
                MAX_SKIA_IMAGE_BYTES,
                64,
                FastBuildHasher,
            ),
            node_handles: Vec::new(),
            blur_filter: image_filters::blur((12.0, 12.0), None, None, None),
            stats: ImageCacheStats::default(),
        }
    }

    pub(crate) fn forget_node(&mut self, node: NodeId) {
        if let Some(entry) = self.node_handles.get_mut(node.index())
            && entry.node_id == Some(node)
        {
            *entry = NodeImageHandle::default();
        }
    }

    #[inline]
    pub(crate) fn blur_filter(&self) -> Option<ImageFilter> {
        self.blur_filter.clone()
    }

    #[inline]
    pub(crate) fn lookup_node_handle(&self, node: NodeId, src_res: ResourceId, variant_hash: u64, plugin_epoch: u64) -> Option<ImageSlotHandle> {
        let e = self.node_handles.get(node.index())?;
        (e.node_id == Some(node) && e.src_res == src_res && e.variant_hash == variant_hash && e.plugin_epoch == plugin_epoch)
            .then_some(e.handle)?
    }

    #[inline]
    pub(crate) fn store_node_handle(&mut self, node: NodeId, src_res: ResourceId, variant_hash: u64, plugin_epoch: u64, handle: Option<ImageSlotHandle>) {
        let idx = node.index();
        if idx >= self.node_handles.len() { self.node_handles.resize(idx + 1, NodeImageHandle::default()); }
        self.node_handles[idx] = NodeImageHandle { node_id: Some(node), src_res, variant_hash, plugin_epoch, handle };
    }

    #[inline]
    pub(crate) fn get_cached_image_by_slot(&mut self, slot: ImageSlot, decoded_id: u64, context_tag: u32) -> Option<(Image, u32, u32, u32, u32)> {
        let entry = self.images.get_mut(&SkiaImageKey { slot, context_tag })?;
        if entry.decoded_id != decoded_id { return None; }
        self.stats.image_hits = self.stats.image_hits.saturating_add(1);
        self.stats.image_fast_hits = self.stats.image_fast_hits.saturating_add(1);
        Some((entry.image.clone(), entry.width, entry.height, entry.natural_width, entry.natural_height))
    }

    pub(crate) fn get_or_upload_image_for_slot(
        &mut self,
        slot: Option<ImageSlot>,
        decoded: &DecodedImage,
        gpu: &mut DirectPaintGpu<'_>,
    ) -> Option<Image> {
        let context_tag = gpu.context_tag();
        let decoded_id = decoded.id();
        if let Some(slot) = slot {
            let key = SkiaImageKey { slot, context_tag };
            if let Some(entry) = self.images.get_mut(&key) && entry.decoded_id == decoded_id {
                self.stats.image_hits = self.stats.image_hits.saturating_add(1);
                return Some(entry.image.clone());
            }
        }
        self.stats.image_misses = self.stats.image_misses.saturating_add(1);
        let info = ImageInfo::new(
            (decoded.width() as i32, decoded.height() as i32),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        );
        let row_bytes = (decoded.width() as usize) * 4;
        let raster = images::raster_from_data(&info, Data::new_copy(decoded.rgba()), row_bytes)?;
        let mipmapped = !decoded.is_natural_size() || decoded.width().max(decoded.height()) > 64;
        let (final_img, gpu_backed) = if let Some(tex) = gpu.upload_texture(&raster, mipmapped) {
            self.stats.image_uploads = self.stats.image_uploads.saturating_add(1);
            (tex, true)
        } else {
            (raster, false)
        };
        if let Some(slot) = slot {
            let bytes = decoded.byte_len().max(64);
            let key = SkiaImageKey { slot, context_tag };
            self.images.insert(
                key,
                CachedSkiaImage {
                    decoded_id,
                    width: decoded.width(),
                    height: decoded.height(),
                    natural_width: decoded.natural_width(),
                    natural_height: decoded.natural_height(),
                    image: final_img.clone(),
                    gpu_backed,
                },
                bytes,
            );
        }
        Some(final_img)
    }
}

/// Presenter-owned GPU/CPU Skia image cache stored inside `SkiaRendererCaches::direct_caches`.
pub struct ImagePresenterCache {
    textures: TextureImageCache,
    responsive: ResponsiveNodeCache,
    removed_cursor: RemovedNodeCursor,
}

impl Default for ImagePresenterCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ImagePresenterCache {
    #[must_use]
    pub fn new() -> Self {
        Self {
            textures: TextureImageCache::new(),
            responsive: ResponsiveNodeCache::default(),
            removed_cursor: RemovedNodeCursor::default(),
        }
    }

    #[inline]
    pub(crate) fn split_mut(&mut self) -> (&mut ResponsiveNodeCache, &mut TextureImageCache) {
        (&mut self.responsive, &mut self.textures)
    }

    /// Returns a snapshot of image cache hit/miss/upload/eviction counters and live byte footprint.
    #[must_use]
    pub fn stats(&self) -> ImageCacheStats {
        let mut s = self.textures.stats;
        s.image_entries = self.textures.images.len();
        s.image_bytes = self.textures.images.live_bytes();
        s.evictions = self.textures.images.evictions();
        s
    }

    /// Resets hit/miss/upload counters without evicting live cached entries.
    pub fn reset_stats(&mut self) {
        self.textures.stats.image_hits = 0;
        self.textures.stats.image_fast_hits = 0;
        self.textures.stats.image_misses = 0;
        self.textures.stats.image_uploads = 0;
    }

    /// Lock-free, zero-URI-hashing warm lookup by `(ImageSlot, decoded_id, context_tag)`.
    #[inline]
    pub fn get_cached_image_by_slot(
        &mut self,
        slot: ImageSlot,
        decoded_id: u64,
        context_tag: u32,
    ) -> Option<(Image, u32, u32, u32, u32)> {
        self.textures.get_cached_image_by_slot(slot, decoded_id, context_tag)
    }

    /// Looks up or uploads `decoded` into `images` keyed by `(ImageSlot, context_tag)`.
    pub fn get_or_upload_image_for_slot(
        &mut self,
        slot: Option<ImageSlot>,
        decoded: &DecodedImage,
        gpu: &mut DirectPaintGpu<'_>,
    ) -> Option<Image> {
        self.textures.get_or_upload_image_for_slot(slot, decoded, gpu)
    }
}

impl DirectPluginCache for ImagePresenterCache {
    fn evict_gpu(&mut self) {
        self.textures.images.retain(|k, v| k.context_tag == 0 && !v.gpu_backed);
        self.responsive.clear_placeholders();
    }

    fn trim_memory(&mut self, level: MemoryPressureLevel) {
        match level {
            MemoryPressureLevel::Moderate => {
                self.textures.images.trim_to_bytes(MAX_SKIA_IMAGE_BYTES / 2);
            }
            MemoryPressureLevel::Background => {
                self.textures.images.retain(|k, v| k.context_tag == 0 && !v.gpu_backed);
                self.textures.images.trim_to_bytes(MAX_SKIA_IMAGE_BYTES / 4);
                self.responsive.clear_placeholders();
            }
            MemoryPressureLevel::Critical => {
                self.textures.images.clear();
                self.textures.node_handles.clear();
                self.responsive.clear();
            }
        }
    }

    fn clear(&mut self) {
        self.textures.images.clear();
        self.textures.node_handles.clear();
        self.responsive.clear();
        self.removed_cursor = RemovedNodeCursor::default();
    }

    fn init_removed_cursor(&mut self, cursor: RemovedNodeCursor) {
        self.removed_cursor = cursor;
    }

    fn forget_removed_nodes(&mut self, log: &RemovedNodeLog) {
        let end = log.end();
        if end == self.removed_cursor {
            return;
        }
        match log.since(self.removed_cursor) {
            Some(nodes) => {
                for &node in nodes {
                    self.responsive.forget_node(node);
                    self.textures.forget_node(node);
                }
            }
            None => {
                self.responsive.clear();
                self.textures.node_handles.clear();
            }
        }
        self.removed_cursor = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_skia_image() -> Image {
        let info = ImageInfo::new((2, 2), ColorType::RGBA8888, AlphaType::Unpremul, None);
        images::raster_from_data(&info, Data::new_copy(&[255u8; 16]), 8).expect("2x2 raster")
    }

    fn make_handles(count: usize) -> Vec<ImageSlotHandle> {
        let img_cache = nativeview_image::ImageCache::new(count.max(4), 1024 * 1024);
        (0..count)
            .map(|i| {
                let key = format!("slot://{i}");
                img_cache.insert_raw_rgba(&key, 2, 2, vec![255u8; 16]).expect("insert");
                img_cache.resolve_cached_handle(&key).expect("handle")
            })
            .collect()
    }

    fn insert_entry(cache: &mut ImagePresenterCache, slot: ImageSlot, decoded_id: u64, context_tag: u32, gpu_backed: bool, bytes: usize) {
        cache.textures.images.insert(
            SkiaImageKey { slot, context_tag },
            CachedSkiaImage { decoded_id, width: 2, height: 2, natural_width: 2, natural_height: 2, image: dummy_skia_image(), gpu_backed },
            bytes,
        );
    }

    #[test]
    fn trim_memory_moderate_background_critical_and_variant_invalidation() {
        let handles = make_handles(5);
        let mut cache = ImagePresenterCache::new();
        let chunk = MAX_SKIA_IMAGE_BYTES / 4;
        insert_entry(&mut cache, handles[0].slot(), 1, 0, false, chunk);
        insert_entry(&mut cache, handles[1].slot(), 2, 0, false, chunk);
        insert_entry(&mut cache, handles[2].slot(), 3, 0, false, chunk);
        let res = ResourceId::new(1, 1);
        cache.textures.store_node_handle(NodeId::ROOT, res, 111, 1, Some(handles[0]));
        assert_eq!(cache.textures.lookup_node_handle(NodeId::ROOT, res, 111, 1), Some(handles[0]));
        assert_eq!(
            cache.textures.lookup_node_handle(NodeId::ROOT, res, 222, 1),
            None,
            "variant_hash change must invalidate cached handle"
        );

        cache.trim_memory(MemoryPressureLevel::Moderate);
        assert!(cache.stats().image_bytes <= MAX_SKIA_IMAGE_BYTES / 2);
        assert_eq!(cache.stats().image_entries, 2);
        assert!(!cache.textures.node_handles.is_empty());

        let eighth = MAX_SKIA_IMAGE_BYTES / 8;
        cache.clear();
        insert_entry(&mut cache, handles[0].slot(), 1, 0, false, eighth);
        insert_entry(&mut cache, handles[1].slot(), 2, 0, false, eighth);
        insert_entry(&mut cache, handles[2].slot(), 3, 0, false, eighth);
        insert_entry(&mut cache, handles[3].slot(), 4, 1, true, eighth);
        insert_entry(&mut cache, handles[4].slot(), 5, 2, false, eighth);
        cache.trim_memory(MemoryPressureLevel::Background);
        assert!(cache.stats().image_bytes <= MAX_SKIA_IMAGE_BYTES / 4);
        assert!(cache.get_cached_image_by_slot(handles[3].slot(), 4, 1).is_none());
        assert!(cache.get_cached_image_by_slot(handles[2].slot(), 3, 0).is_some());

        let _ = cache.responsive.select_url_with_hash(1, NodeId::ROOT, res, 1, "/a.png", "/b.png 2x", None, 400.0, 1.0);
        let ph = PlaceholderSnapshot { image: dummy_skia_image(), dec_w: 2, dec_h: 2, nat_w: 2, nat_h: 2 };
        assert!(cache.responsive.sync_reveal_pending(1, NodeId::ROOT, res, 111, true, false, ph));
        cache.evict_gpu();
        assert!(cache.responsive.entries[NodeId::ROOT.index()].placeholder.is_none(), "evict_gpu must drop placeholder SkImages");
        assert!(!cache.responsive.is_empty());
        cache.trim_memory(MemoryPressureLevel::Critical);
        assert_eq!(cache.stats().image_entries, 0);
        assert!(cache.textures.node_handles.is_empty());
        assert!(cache.responsive.is_empty(), "Critical pressure must clear node_responsive");
    }

    #[test]
    fn responsive_fallback_revision_and_timed_blur_up_reveal() {
        let mut resp = ResponsiveNodeCache::default();
        let res = ResourceId::new(9, 1);
        assert_eq!(
            resp.select_url_with_hash(1, NodeId::ROOT, res, 1, "/base-v1.png", "/retina.png 2x", None, 400.0, 1.0),
            Some(("/base-v1.png", image_src_hash("/base-v1.png")))
        );
        // Same ResourceId + bumped plugin_epoch with rewritten fallback URL invalidates stale 1x candidate.
        assert_eq!(
            resp.select_url_with_hash(1, NodeId::ROOT, res, 2, "/base-v2.png", "/retina.png 2x", None, 400.0, 1.0),
            Some(("/base-v2.png", image_src_hash("/base-v2.png")))
        );

        let ph = PlaceholderSnapshot { image: dummy_skia_image(), dec_w: 2, dec_h: 2, nat_w: 2, nat_h: 2 };
        assert!(resp.sync_reveal_pending(1, NodeId::ROOT, res, 7, true, false, ph.clone()));
        let t0 = Instant::now();
        let first = resp.advance_reveal_loaded(1, NodeId::ROOT, res, 7, true, false, t0);
        assert!(first.is_some(), "async arrival after placeholder must enter timed Revealing");
        let mid = resp.advance_reveal_loaded(1, NodeId::ROOT, res, 7, true, false, t0 + Duration::from_millis(110));
        assert!(mid.is_some_and(|(_, a)| a > 0.4 && a < 0.6));
        // Mid-reveal reduced_motion settles immediately and drops placeholder SkImage.
        let rm = resp.advance_reveal_loaded(1, NodeId::ROOT, res, 7, true, true, t0 + Duration::from_millis(120));
        assert!(rm.is_none(), "reduced_motion mid-reveal must settle immediately");
        assert!(resp.entries[NodeId::ROOT.index()].placeholder.is_none());

        // Error clears placeholder cleanly; cache hit settles immediately with zero blur flash.
        let res2 = ResourceId::new(10, 1);
        assert!(resp.sync_reveal_pending(1, NodeId::ROOT, res2, 1, true, false, ph));
        resp.sync_reveal_error(1, NodeId::ROOT, res2, 1);
        assert!(resp.entries[NodeId::ROOT.index()].placeholder.is_none());
        let res3 = ResourceId::new(11, 1);
        assert!(resp.advance_reveal_loaded(1, NodeId::ROOT, res3, 1, true, false, t0).is_none());
    }
}
