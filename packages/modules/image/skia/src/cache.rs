//! Per-presenter bounded `SlabLru` Skia image texture cache (`ImagePresenterCache`) implementing
//! [`nve_backend_skia::DirectPluginCache`] so GPU textures drop strictly before native devices
//! (`[INV:gpu-context-loss-drop-order]`) and warm hits execute with zero Rust heap allocations.

use std::any::Any;

use nve_backend_skia::{DirectPaintGpu, DirectPluginCache, MemoryPressureLevel};
use nve_image::{DecodedImage, ImageSlot, ImageSlotHandle};
use nve_store::lru::{FastBuildHasher, SlabLru};
use nve_store::{NodeId, ResourceId};
use skia_safe::{images, AlphaType, ColorType, Data, Image, ImageInfo};

pub const MAX_SKIA_IMAGES: usize = 256;
pub const MAX_SKIA_IMAGE_BYTES: usize = 64 * 1024 * 1024;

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

/// Per-node cached `ImageSlotHandle` entry stored in a flat `node.index()`-indexed table so warm
/// frames bypass `NodeStore::resource`, URI hashing, and `ImageCache` mutex acquisition.
#[derive(Clone, Copy, Default)]
struct NodeImageHandle {
    node_id: Option<NodeId>,
    src_res: ResourceId,
    plugin_epoch: u64,
    handle: Option<ImageSlotHandle>,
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

/// Presenter-owned GPU/CPU Skia image cache stored inside `SkiaRendererCaches::direct_caches`.
pub struct ImagePresenterCache {
    images: SlabLru<SkiaImageKey, CachedSkiaImage, FastBuildHasher>,
    node_handles: Vec<NodeImageHandle>,
    stats: ImageCacheStats,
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
            images: SlabLru::with_initial_capacity_and_hasher(
                MAX_SKIA_IMAGES,
                MAX_SKIA_IMAGE_BYTES,
                64,
                FastBuildHasher,
            ),
            node_handles: Vec::new(),
            stats: ImageCacheStats::default(),
        }
    }

    /// Returns a snapshot of image cache hit/miss/upload/eviction counters and live byte footprint.
    #[must_use]
    pub fn stats(&self) -> ImageCacheStats {
        let mut s = self.stats;
        s.image_entries = self.images.len();
        s.image_bytes = self.images.live_bytes();
        s.evictions = self.images.evictions();
        s
    }

    /// Resets hit/miss/upload counters without evicting live cached entries.
    pub fn reset_stats(&mut self) {
        self.stats.image_hits = 0;
        self.stats.image_fast_hits = 0;
        self.stats.image_misses = 0;
        self.stats.image_uploads = 0;
    }

    #[inline]
    pub(crate) fn lookup_node_handle(
        &self,
        node: NodeId,
        src_res: ResourceId,
        plugin_epoch: u64,
    ) -> Option<ImageSlotHandle> {
        let entry = self.node_handles.get(node.index())?;
        if entry.node_id == Some(node)
            && entry.src_res == src_res
            && entry.plugin_epoch == plugin_epoch
        {
            entry.handle
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn store_node_handle(
        &mut self,
        node: NodeId,
        src_res: ResourceId,
        plugin_epoch: u64,
        handle: Option<ImageSlotHandle>,
    ) {
        let idx = node.index();
        if idx >= self.node_handles.len() {
            self.node_handles.resize(idx + 1, NodeImageHandle::default());
        }
        self.node_handles[idx] = NodeImageHandle {
            node_id: Some(node),
            src_res,
            plugin_epoch,
            handle,
        };
    }

    /// Lock-free, zero-URI-hashing warm lookup by `(ImageSlot, decoded_id, context_tag)`.
    #[inline]
    pub fn get_cached_image_by_slot(
        &mut self,
        slot: ImageSlot,
        decoded_id: u64,
        context_tag: u32,
    ) -> Option<(Image, u32, u32, u32, u32)> {
        let key = SkiaImageKey { slot, context_tag };
        let entry = self.images.get_mut(&key)?;
        if entry.decoded_id != decoded_id {
            return None;
        }
        self.stats.image_hits = self.stats.image_hits.saturating_add(1);
        self.stats.image_fast_hits = self.stats.image_fast_hits.saturating_add(1);
        Some((
            entry.image.clone(),
            entry.width,
            entry.height,
            entry.natural_width,
            entry.natural_height,
        ))
    }

    /// Looks up or uploads `decoded` into `images` keyed by `(ImageSlot, context_tag)`,
    /// overwriting any prior `decoded_id` for that slot in-place. Oversized uncached images
    /// (`slot == None`) bypass cache insertion without evicting cached entries.
    pub fn get_or_upload_image_for_slot(
        &mut self,
        slot: Option<ImageSlot>,
        decoded: &DecodedImage,
        gpu: &mut DirectPaintGpu<'_>,
    ) -> Option<Image> {
        let context_tag = gpu.context_tag();
        let decoded_id = decoded.id();
        if let Some(slot) = slot {
            let key = SkiaImageKey { slot, context_tag };
            if let Some(entry) = self.images.get_mut(&key)
                && entry.decoded_id == decoded_id
            {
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

impl DirectPluginCache for ImagePresenterCache {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn evict_gpu(&mut self) {
        self.images.retain(|k, v| k.context_tag == 0 && !v.gpu_backed);
    }

    fn trim_memory(&mut self, level: MemoryPressureLevel) {
        match level {
            MemoryPressureLevel::Moderate => {
                self.images.trim_to_bytes(MAX_SKIA_IMAGE_BYTES / 2);
            }
            MemoryPressureLevel::Background => {
                self.images.retain(|k, v| k.context_tag == 0 && !v.gpu_backed);
                self.images.trim_to_bytes(MAX_SKIA_IMAGE_BYTES / 4);
            }
            MemoryPressureLevel::Critical => {
                self.images.clear();
                self.node_handles.clear();
            }
        }
    }

    fn clear(&mut self) {
        self.images.clear();
        self.node_handles.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_skia_image() -> Image {
        let info = ImageInfo::new((2, 2), ColorType::RGBA8888, AlphaType::Unpremul, None);
        images::raster_from_data(&info, Data::new_copy(&[255u8; 16]), 8).expect("2x2 raster")
    }

    fn make_slots(count: usize) -> Vec<ImageSlot> {
        let img_cache = nve_image::ImageCache::new(count.max(4), 1024 * 1024);
        (0..count)
            .map(|i| {
                let key = format!("slot://{i}");
                img_cache
                    .insert_raw_rgba(&key, 2, 2, vec![255u8; 16])
                    .expect("insert");
                img_cache.resolve_cached_handle(&key).expect("handle").slot()
            })
            .collect()
    }

    fn insert_entry(
        cache: &mut ImagePresenterCache,
        slot: ImageSlot,
        decoded_id: u64,
        context_tag: u32,
        gpu_backed: bool,
        bytes: usize,
    ) {
        let key = SkiaImageKey { slot, context_tag };
        cache.images.insert(
            key,
            CachedSkiaImage {
                decoded_id,
                width: 2,
                height: 2,
                natural_width: 2,
                natural_height: 2,
                image: dummy_skia_image(),
                gpu_backed,
            },
            bytes,
        );
    }

    #[test]
    fn trim_memory_moderate_trims_to_half_budget_and_keeps_node_handles() {
        let slots = make_slots(3);
        let mut cache = ImagePresenterCache::new();
        let chunk = MAX_SKIA_IMAGE_BYTES / 4; // 16 MiB each -> 3 entries = 48 MiB (> 32 MiB half cap)
        insert_entry(&mut cache, slots[0], 1, 0, false, chunk);
        insert_entry(&mut cache, slots[1], 2, 0, false, chunk);
        insert_entry(&mut cache, slots[2], 3, 0, false, chunk);
        cache.store_node_handle(NodeId::ROOT, ResourceId::new(1, 1), 1, None);
        assert_eq!(cache.stats().image_entries, 3);
        assert_eq!(cache.stats().image_bytes, 3 * chunk);

        cache.trim_memory(MemoryPressureLevel::Moderate);
        let st = cache.stats();
        assert!(
            st.image_bytes <= MAX_SKIA_IMAGE_BYTES / 2,
            "Moderate trim must cap bytes at MAX/2, got {}",
            st.image_bytes
        );
        assert_eq!(st.image_entries, 2, "Moderate trim keeps the 2 hottest entries");
        assert!(
            !cache.node_handles.is_empty(),
            "Moderate trim must retain node_handles"
        );
    }

    #[test]
    fn trim_memory_background_evicts_all_gpu_and_trims_cpu_to_quarter_budget() {
        let slots = make_slots(5);
        let mut cache = ImagePresenterCache::new();
        let eighth = MAX_SKIA_IMAGE_BYTES / 8; // 8 MiB each
        // 3 CPU entries (24 MiB > 16 MiB quarter cap) + 2 GPU entries (16 MiB).
        insert_entry(&mut cache, slots[0], 1, 0, false, eighth);
        insert_entry(&mut cache, slots[1], 2, 0, false, eighth);
        insert_entry(&mut cache, slots[2], 3, 0, false, eighth);
        insert_entry(&mut cache, slots[3], 4, 1, true, eighth);
        insert_entry(&mut cache, slots[4], 5, 2, false, eighth); // non-zero context_tag must also be evicted
        assert_eq!(cache.stats().image_entries, 5);

        cache.trim_memory(MemoryPressureLevel::Background);
        let st = cache.stats();
        assert!(
            st.image_bytes <= MAX_SKIA_IMAGE_BYTES / 4,
            "Background trim must cap CPU bytes at MAX/4, got {}",
            st.image_bytes
        );
        assert_eq!(st.image_entries, 2, "Background keeps 2 CPU entries fitting in MAX/4");
        assert!(
            cache.get_cached_image_by_slot(slots[3], 4, 1).is_none(),
            "GPU-backed entry must be evicted on Background"
        );
        assert!(
            cache.get_cached_image_by_slot(slots[4], 5, 2).is_none(),
            "Non-zero context_tag entry must be evicted on Background"
        );
        assert!(
            cache.get_cached_image_by_slot(slots[2], 3, 0).is_some(),
            "Hottest CPU entry must survive Background"
        );
    }

    #[test]
    fn trim_memory_critical_clears_all_images_and_node_handles() {
        let slots = make_slots(2);
        let mut cache = ImagePresenterCache::new();
        insert_entry(&mut cache, slots[0], 1, 0, false, 1024);
        insert_entry(&mut cache, slots[1], 2, 1, true, 1024);
        cache.store_node_handle(NodeId::ROOT, ResourceId::new(7, 1), 3, None);
        assert_eq!(cache.stats().image_entries, 2);
        assert!(!cache.node_handles.is_empty());

        cache.trim_memory(MemoryPressureLevel::Critical);
        let st = cache.stats();
        assert_eq!(st.image_entries, 0);
        assert_eq!(st.image_bytes, 0);
        assert!(cache.node_handles.is_empty());
    }
}
