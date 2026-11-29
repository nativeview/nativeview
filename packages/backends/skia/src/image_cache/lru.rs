//! Thread-safe quantized bounded LRU image cache backed by [`crate::slab_lru::SlabLru`] with
//! O(1) zero-allocation touch, lock-free per-slot handle validation, CLOCK second-chance recency,
//! bounded lazy async decoding, generation-fenced memory pressure trimming, and bounded
//! `register_png_bytes` source retention.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nve_tables::tables::ImageFit;

use super::cache_state::{
    BestBucketLookup, CacheState, ImageCacheCore, RegisteredSource, META_MAX_BYTES,
    META_MAX_ENTRIES, REGISTERED_SOURCE_MAX_BYTES, REGISTERED_SOURCE_MAX_ENTRIES,
};
use super::data_uri::{
    decode_bytes_with_fit, decode_image_uri, decode_image_uri_with_fit, is_tiny_inline_source,
};
use super::placement::{bucket_from_bit_index, compute_decode_bucket, quantize_decode_bucket};
use super::png::decode_png;
use super::worker::{DecodeJob, ImageDecoderPool};
use super::{
    image_key_hash_from_src_hash, image_src_hash, DecodeGeneration, DecodeMode, DecodedImage,
    ImageDecodeError, ImageLookup, ImageSlot, ImageSlotHandle, DEFAULT_MAX_CACHE_BYTES,
    DEFAULT_MAX_CACHE_ENTRIES, MAX_IMAGE_CACHE_SLOTS,
};
use crate::gpu::MemoryPressureLevel;
use crate::slab_lru::{IdentityU64BuildHasher, SlabLru};

/// Thread-safe bounded quantized LRU cache for decoded images with lazy async worker pool.
#[derive(Debug)]
pub struct ImageCache {
    core: Arc<ImageCacheCore>,
}

impl Drop for ImageCache {
    fn drop(&mut self) {
        self.core.pool.shutdown();
    }
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_CACHE_ENTRIES, DEFAULT_MAX_CACHE_BYTES)
    }
}

impl ImageCache {
    /// Returns the process-wide shared [`ImageCache`].
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<ImageCache>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::default())))
    }

    /// Creates a new [`ImageCache`] bounded by both `max_entries` (clamped to
    /// [`MAX_IMAGE_CACHE_SLOTS`]) and `max_bytes`.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let clamped_entries = max_entries.min(MAX_IMAGE_CACHE_SLOTS);
        let lru = SlabLru::with_initial_capacity_and_hasher(
            clamped_entries,
            max_bytes,
            clamped_entries.min(64),
            IdentityU64BuildHasher,
        );
        let slot_cap = lru.max_entries();
        let state = Mutex::new(CacheState {
            lru,
            by_src: HashMap::with_capacity_and_hasher(clamped_entries.min(64), IdentityU64BuildHasher),
            dimensions: SlabLru::with_initial_capacity_and_hasher(
                META_MAX_ENTRIES,
                META_MAX_BYTES,
                32,
                IdentityU64BuildHasher,
            ),
            registered_sources: SlabLru::with_initial_capacity_and_hasher(
                REGISTERED_SOURCE_MAX_ENTRIES,
                REGISTERED_SOURCE_MAX_BYTES,
                8,
                IdentityU64BuildHasher,
            ),
            generation: DecodeGeneration(1),
        });
        drop(state.lock());
        let slot_decoded_ids = (0..slot_cap)
            .map(|_| AtomicU64::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let slot_referenced = (0..slot_cap)
            .map(|_| AtomicBool::new(false))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            core: Arc::new(ImageCacheCore {
                state,
                slot_decoded_ids,
                slot_referenced,
                pool: ImageDecoderPool::new(),
                decode_mode: AtomicU8::new(DecodeMode::Auto as u8),
                decode_count: AtomicU64::new(0),
                frame_epoch: AtomicU64::new(1),
            }),
        }
    }

    /// Configures sync/async decode behavior for draw-time lookups.
    pub fn set_decode_mode(&self, mode: DecodeMode) {
        self.core.decode_mode.store(mode as u8, Ordering::Release);
    }

    pub fn decode_mode(&self) -> DecodeMode {
        DecodeMode::try_from_u8(self.core.decode_mode.load(Ordering::Acquire))
            .unwrap_or(DecodeMode::Auto)
    }

    /// Installs (or clears) the coalesced wake callback invoked strictly outside all locks when
    /// an off-thread decode populates the cache.
    pub fn set_wake_sink(&self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.core.pool.set_wake_sink(sink);
    }

    /// Resets the wake coalescing flag after the host event loop consumes a decode wakeup.
    #[inline]
    pub fn clear_wake_pending(&self) {
        self.core.pool.clear_wake_pending();
    }

    /// Advances the visible frame epoch so newly visible images preempt scrolled-past jobs.
    #[inline]
    pub fn advance_frame_epoch(&self) -> u64 {
        self.core.frame_epoch.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Total number of actual image decodes executed by this cache (diagnostic / hysteresis guard).
    #[inline]
    pub fn decode_count(&self) -> u64 {
        self.core.decode_count.load(Ordering::Relaxed)
    }

    pub fn generation(&self) -> DecodeGeneration {
        self.core
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
    }

    pub fn in_flight_count(&self) -> usize {
        self.core.pool.in_flight_count()
    }

    /// Waits for all queued and active background decode workers to finish.
    pub fn drain_workers(&self) {
        self.core.pool.drain();
    }

    /// Shuts down and joins all background decode worker threads cleanly.
    pub fn shutdown(&self) {
        self.core.pool.shutdown();
    }

    /// Lock-free liveness check for an [`ImageSlotHandle`] (`Acquire` load on the handle's slot),
    /// marking the slot referenced for CLOCK second-chance LRU retention on hit.
    #[inline]
    pub fn is_handle_live(&self, handle: ImageSlotHandle) -> bool {
        let idx = handle.slot().index();
        let expected = handle.decoded_id();
        if expected != 0
            && self
                .core
                .slot_decoded_ids
                .get(idx)
                .is_some_and(|cell| cell.load(Ordering::Acquire) == expected)
        {
            if let Some(flag) = self.core.slot_referenced.get(idx) {
                flag.store(true, Ordering::Relaxed);
            }
            true
        } else {
            false
        }
    }

    /// Returns a cached image by key (natural size preferred, else highest resident bucket).
    pub fn get(&self, key: &str) -> Option<Arc<DecodedImage>> {
        let src_hash = image_src_hash(key);
        let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        let mask = guard.by_src.get(&src_hash).copied().unwrap_or(0);
        if mask == 0 {
            return None;
        }
        if (mask & 1) != 0
            && let Some((_, img)) = ImageCacheCore::lookup_exact_locked(&mut guard, key, src_hash, 0)
        {
            return Some(img);
        }
        let highest_bit = 15 - mask.leading_zeros();
        let b = bucket_from_bit_index(highest_bit);
        ImageCacheCore::lookup_exact_locked(&mut guard, key, src_hash, b).map(|(_, img)| img)
    }

    /// Returns cached natural `(width, height)` metadata if previously decoded or peeked.
    pub fn peek_cached_dimensions(&self, key: &str) -> Option<(u32, u32)> {
        let src_hash = image_src_hash(key);
        let guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.dimensions.peek(&src_hash).copied()
    }

    /// Inserts (or unconditionally replaces) a validated raw RGBA8888 buffer under `key`.
    pub fn insert_raw_rgba(
        &self,
        key: impl Into<String>,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        let decoded = Arc::new(DecodedImage::from_rgba(width, height, rgba)?);
        let arc_key: Arc<str> = Arc::from(key.into());
        let src_hash = image_src_hash(&arc_key);
        let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.core.insert_locked(&mut guard, arc_key, src_hash, 0, &decoded);
        Ok(decoded)
    }

    /// Decodes raw PNG bytes at full resolution and caches the resulting image under `key`.
    pub fn get_or_decode_png_bytes(
        &self,
        key: &str,
        png_bytes: &[u8],
    ) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        if let Some(hit) = self.get(key) {
            return Ok(hit);
        }
        let decoded = Arc::new(decode_png(png_bytes)?);
        self.core.record_decode();
        let arc_key: Arc<str> = Arc::from(key);
        let src_hash = image_src_hash(key);
        let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, existing)) = ImageCacheCore::lookup_exact_locked(&mut guard, key, src_hash, 0) {
            return Ok(existing);
        }
        let _ = self.core.insert_locked(&mut guard, arc_key, src_hash, 0, &decoded);
        Ok(decoded)
    }

    /// Synchronous full-resolution lookup or decode returning `(Option<ImageSlotHandle>, Arc<DecodedImage>)`.
    pub fn get_or_decode_with_handle(
        &self,
        src: &str,
    ) -> Result<(Option<ImageSlotHandle>, Arc<DecodedImage>), ImageDecodeError> {
        if src.is_empty() {
            return Err(ImageDecodeError::InvalidDataUri);
        }
        let src_hash = image_src_hash(src);
        let registered_bytes = {
            let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
            if let BestBucketLookup::Hit { handle, image, .. } =
                ImageCacheCore::lookup_best_locked(&mut guard, src, src_hash, 0)
            {
                return Ok((Some(handle), image));
            }
            guard
                .registered_sources
                .get_mut(&src_hash)
                .filter(|r| r.key.as_ref() == src)
                .map(|r| Arc::clone(&r.bytes))
        };
        let decoded = if let Some(bytes) = registered_bytes {
            Arc::new(decode_png(&bytes)?)
        } else {
            Arc::new(decode_image_uri(src)?)
        };
        self.core.record_decode();
        let arc_key: Arc<str> = Arc::from(src);
        let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((h, img)) = ImageCacheCore::lookup_exact_locked(&mut guard, src, src_hash, 0) {
            return Ok((Some(h), img));
        }
        let handle_opt = self.core.insert_locked(&mut guard, arc_key, src_hash, 0, &decoded);
        Ok((handle_opt, decoded))
    }

    pub fn get_or_decode_with_slot(
        &self,
        src: &str,
    ) -> Result<(Option<ImageSlot>, Arc<DecodedImage>), ImageDecodeError> {
        self.get_or_decode_with_handle(src)
            .map(|(h, img)| (h.map(ImageSlotHandle::slot), img))
    }

    /// Peek-only lookup of an already-cached image into a sealed 16-byte `Copy` [`ImageSlotHandle`]
    /// without pinning `Arc<DecodedImage>` or decoding during commit/emit.
    pub fn resolve_cached_handle(&self, src: &str) -> Option<ImageSlotHandle> {
        if src.is_empty() {
            return None;
        }
        let src_hash = image_src_hash(src);
        let guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        let mask = guard.by_src.get(&src_hash).copied().unwrap_or(0);
        if mask == 0 {
            return None;
        }
        let bucket = if (mask & 1) != 0 {
            0
        } else {
            bucket_from_bit_index(15 - mask.leading_zeros())
        };
        let key_hash = image_key_hash_from_src_hash(src_hash, bucket);
        let (slot, entry) = guard.lru.peek_slot_and_value(&key_hash)?;
        if entry.src.as_ref() != src || entry.bucket_px != bucket {
            return None;
        }
        Some(ImageSlotHandle::new(
            ImageSlot::new(slot),
            entry.bucket_px,
            entry.image.is_natural_size(),
            entry.image.id(),
        ))
    }

    /// Quantized draw-time lookup honoring [`DecodeMode`], aspect-aware [`ImageFit`] buckets,
    /// hysteresis reuse, placeholder retention, and lazy inline `EncodedBytes` re-hydration.
    pub fn lookup_or_enqueue_for_draw<'a>(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        inline_bytes: impl FnOnce() -> Option<&'a [u8]>,
    ) -> ImageLookup {
        let use_async = match self.decode_mode() {
            DecodeMode::Sync => false,
            DecodeMode::Async => true,
            DecodeMode::Auto => self.core.pool.has_wake_sink(),
        };
        self.lookup_or_enqueue_inner(src, dst_w_px, dst_h_px, fit, inline_bytes, use_async)
    }

    /// Explicitly asynchronous quantized lookup/enqueue (always uses the bounded worker pool for
    /// non-tiny / `file://` sources even if no wake sink is installed).
    pub fn lookup_or_enqueue_async<'a>(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        inline_bytes: impl FnOnce() -> Option<&'a [u8]>,
    ) -> ImageLookup {
        self.lookup_or_enqueue_inner(src, dst_w_px, dst_h_px, fit, inline_bytes, true)
    }

    fn lookup_or_enqueue_inner<'a>(
        &self,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        inline_bytes_fn: impl FnOnce() -> Option<&'a [u8]>,
        allow_async: bool,
    ) -> ImageLookup {
        if src.is_empty() {
            return ImageLookup::Failed;
        }
        let src_hash = image_src_hash(src);
        let (needed_bucket, known_dims, placeholder, generation, registered_bytes) = {
            let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
            let dims = guard.dimensions.peek(&src_hash).copied();
            let bucket = if let Some((nw, nh)) = dims {
                compute_decode_bucket(nw, nh, dst_w_px, dst_h_px, fit)
            } else if fit == ImageFit::None {
                0
            } else {
                quantize_decode_bucket(dst_w_px.max(dst_h_px).ceil().max(1.0) as u32)
            };
            match ImageCacheCore::lookup_best_locked(&mut guard, src, src_hash, bucket) {
                BestBucketLookup::Hit {
                    handle,
                    image,
                    exact,
                } => {
                    return ImageLookup::Hit {
                        handle: Some(handle),
                        image,
                        exact,
                    };
                }
                BestBucketLookup::Miss(ph) => {
                    let reg = guard
                        .registered_sources
                        .get_mut(&src_hash)
                        .filter(|r| r.key.as_ref() == src)
                        .map(|r| Arc::clone(&r.bytes));
                    (bucket, dims.is_some(), ph, guard.generation, reg)
                }
            }
        };

        let inline_slice = if registered_bytes.is_none() {
            inline_bytes_fn()
        } else {
            None
        };
        let bytes_for_size = registered_bytes.as_deref().or(inline_slice);
        let run_sync = !allow_async || is_tiny_inline_source(src, bytes_for_size);

        if run_sync {
            let explicit = known_dims.then_some(u32::from(needed_bucket));
            let decoded_res = if let Some(bytes) = bytes_for_size {
                decode_bytes_with_fit(bytes, dst_w_px, dst_h_px, fit, explicit)
            } else {
                decode_image_uri_with_fit(src, dst_w_px, dst_h_px, fit, explicit)
            };
            let Ok((img, eff_bucket)) = decoded_res else {
                return ImageLookup::Failed;
            };
            self.core.record_decode();
            let decoded = Arc::new(img);
            let arc_key: Arc<str> = Arc::from(src);
            let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
            let handle = self
                .core
                .insert_locked(&mut guard, arc_key, src_hash, eff_bucket, &decoded);
            return ImageLookup::Hit {
                handle,
                image: decoded,
                exact: true,
            };
        }

        let owned_bytes = registered_bytes.or_else(|| inline_slice.map(Arc::from));
        let inflight_key = image_key_hash_from_src_hash(src_hash, needed_bucket);
        let frame_epoch = self.core.frame_epoch.load(Ordering::Relaxed);
        let job = DecodeJob {
            src: Arc::from(src),
            src_hash,
            inflight_key,
            inline_bytes: owned_bytes,
            dst_w_px,
            dst_h_px,
            fit,
            explicit_bucket: known_dims.then_some(needed_bucket),
            frame_epoch,
            generation,
        };
        if self.core.pool.enqueue(&self.core, job) {
            ImageLookup::Pending {
                placeholder: placeholder.map(|(h, img)| (Some(h), img)),
            }
        } else {
            ImageLookup::Failed
        }
    }

    pub fn get_or_decode(&self, src: &str) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        self.get_or_decode_with_handle(src).map(|(_, img)| img)
    }

    /// Registers raw PNG bytes under a deterministic content-addressed key, retaining the compact
    /// encoded bytes inside a bounded LRU (64 entries / 16 MiB) for re-hydration after eviction.
    pub fn register_png_bytes(&self, png_bytes: &[u8]) -> Result<String, ImageDecodeError> {
        let key = format!(
            "nve-mem://png/{:016x}-{}",
            nve_abi::xxh64(png_bytes, 0),
            png_bytes.len()
        );
        let _ = self.get_or_decode_png_bytes(&key, png_bytes)?;
        let src_hash = image_src_hash(&key);
        let arc_key: Arc<str> = Arc::from(key.as_str());
        let arc_bytes: Arc<[u8]> = Arc::from(png_bytes);
        let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.registered_sources.insert(
            src_hash,
            RegisteredSource {
                key: arc_key,
                bytes: arc_bytes,
            },
            png_bytes.len().max(1),
        );
        Ok(key)
    }

    /// Trims resident decoded RGBA buffers in response to OS memory pressure:
    /// - `Moderate`: evicts oversized buckets first, then normal LRU tail to `50%` byte cap.
    /// - `Background`: evicts to `25%` byte cap (`0%` on iOS).
    /// - `Critical`: purges `100%`, bumps [`DecodeGeneration`], and discards queued jobs.
    pub fn trim_memory(&self, level: MemoryPressureLevel) {
        match level {
            MemoryPressureLevel::Moderate => {
                let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
                let target = guard.lru.max_bytes() / 2;
                self.trim_locked_to_bytes(&mut guard, target);
            }
            MemoryPressureLevel::Background => {
                let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
                let target = if cfg!(target_os = "ios") {
                    0
                } else {
                    guard.lru.max_bytes() / 4
                };
                self.trim_locked_to_bytes(&mut guard, target);
            }
            MemoryPressureLevel::Critical => {
                {
                    let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.generation = DecodeGeneration(guard.generation.0.wrapping_add(1).max(1));
                    guard.lru.clear();
                    guard.by_src.clear();
                    for cell in &self.core.slot_decoded_ids {
                        cell.store(0, Ordering::Release);
                    }
                    for flag in &self.core.slot_referenced {
                        flag.store(false, Ordering::Release);
                    }
                }
                self.core.pool.clear_queued();
            }
        }
    }

    fn trim_locked_to_bytes(&self, guard: &mut CacheState, target_bytes: usize) {
        let mut evicted_bits: Vec<(u64, u16)> = Vec::new();
        // Pass 1: reclaim oversized buckets first.
        guard.lru.evict_where_until_bytes(
            target_bytes,
            |_, entry| entry.oversized,
            |slot, _, entry| {
                self.core.store_slot_id(slot, 0);
                evicted_bits.push((entry.src_hash, entry.bucket_px));
            },
        );
        // Pass 2: standard LRU tail eviction down to `target_bytes`.
        guard.lru.trim_to_bytes_with_evict(target_bytes, |slot, _, entry| {
            self.core.store_slot_id(slot, 0);
            evicted_bits.push((entry.src_hash, entry.bucket_px));
        });
        for (src_hash, bucket_px) in evicted_bits {
            guard.clear_bucket_bit(src_hash, bucket_px);
        }
    }

    pub fn len(&self) -> usize {
        self.core
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lru
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total_bytes(&self) -> usize {
        self.core
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lru
            .live_bytes()
    }

    pub fn clear(&self) {
        {
            let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.generation = DecodeGeneration(guard.generation.0.wrapping_add(1).max(1));
            guard.lru.clear();
            guard.by_src.clear();
            guard.dimensions.clear();
            guard.registered_sources.clear();
            for cell in &self.core.slot_decoded_ids {
                cell.store(0, Ordering::Release);
            }
            for flag in &self.core.slot_referenced {
                flag.store(false, Ordering::Release);
            }
        }
        self.core.pool.clear_queued();
    }
}
