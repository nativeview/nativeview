//! Per-presenter bounded `SlabLru` Skia image texture cache (`ImagePresenterCache`) implementing
//! [`nve_backend_skia::DirectPluginCache`] so GPU textures drop strictly before native devices
//! (`[INV:gpu-context-loss-drop-order]`) and warm hits execute with zero Rust heap allocations.

use std::any::Any;
use std::hash::{BuildHasher, Hasher};

use nve_backend_skia::{DirectPaintGpu, DirectPluginCache, MemoryPressureLevel};
use nve_image::{DecodedImage, ImageSlot, ImageSlotHandle};
use nve_store::lru::SlabLru;
use nve_store::{NodeId, ResourceId};
use skia_safe::{images, AlphaType, ColorType, Data, Image, ImageInfo};

pub const MAX_SKIA_IMAGES: usize = 256;
pub const MAX_SKIA_IMAGE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
pub(crate) struct FastBuildHasher;

pub(crate) struct FastHasher(u64);

impl BuildHasher for FastBuildHasher {
    type Hasher = FastHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        FastHasher(0x517c_c1b7_2722_0a95)
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0 ^ u64::from(i)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0 ^ i).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    #[inline]
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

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
