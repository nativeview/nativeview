//! Thread-safe quantized bounded LRU image cache backed by [`nativeview_store::lru::SlabLru`] with
//! O(1) zero-allocation touch, lock-free per-slot handle validation, CLOCK second-chance recency,
//! bounded lazy async decoding ([`nativeview_resources::pipeline::ResourceWorkerPool`]),
//! pluggable [`AssetSourceChain`](nativeview_resources::AssetSourceChain) /
//! [`DecoderChain`](nativeview_resources::DecoderChain), and generation-fenced memory pressure
//! trimming.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::MemoryPressureLevel;
use nativeview_media_fit::ImageFit;
use nativeview_abi::DurationMs;
use nativeview_resources::{
    AssetSource, AssetSourceChain, AsyncResourceState, DecoderChain, MemoryPressureHub,
    MemoryTrimOutcome, MemoryTrimParticipant, ResourceClock, ResourceGeneration,
};
use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};

use crate::loader::{builtin_sources, ImageDecoder, ImageDecoderChain, ImagePipeline, RegisteredBytesAssetSource, RegisteredSources};
use crate::policy::{bucket_from_bit_index, FAILED_DECODE_RETRY_MS};
use super::state::{
    BestBucketLookup, CacheState, ImageCacheCore, RegisteredSource, META_MAX_BYTES,
    META_MAX_ENTRIES, REGISTERED_SOURCE_MAX_BYTES, REGISTERED_SOURCE_MAX_ENTRIES,
};
use super::png::decode_png;
use super::worker::new_decoder_pool;
use super::{
    image_key_hash_from_src_hash, image_src_hash, DecodeMode, DecodedImage,
    ImageDecodeError, ImageSlot, ImageSlotHandle, DEFAULT_MAX_CACHE_BYTES,
    DEFAULT_MAX_CACHE_ENTRIES, MAX_IMAGE_CACHE_SLOTS,
};

/// Thread-safe bounded quantized LRU cache for decoded images with lazy async worker pool.
#[derive(Debug)]
pub struct ImageCache {
    pub(super) core: Arc<ImageCacheCore>,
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
    /// Returns the process-wide shared [`ImageCache`], automatically registered as a weak
    /// participant on [`MemoryPressureHub::global`].
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<ImageCache>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| {
            let cache = Arc::new(Self::default());
            cache.core.hub_registered.store(true, Ordering::Release);
            MemoryPressureHub::global().register_weak(
                Arc::downgrade(&cache) as std::sync::Weak<dyn MemoryTrimParticipant>,
            );
            cache
        }))
    }

    /// Returns `true` if this cache is automatically registered on [`MemoryPressureHub::global`].
    #[inline]
    pub fn is_hub_registered(&self) -> bool {
        self.core.hub_registered.load(Ordering::Acquire)
    }

    /// Creates a new [`ImageCache`] bounded by both `max_entries` (clamped to
    /// [`MAX_IMAGE_CACHE_SLOTS`]) and `max_bytes`. Sources resolve through
    /// `[RegisteredBytesAssetSource, DataUriAssetSource, FileAssetSource]`, then
    /// [`AssetSourceChain::global`]; decoders through [`crate::image_decoders`].
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self::with_extra_sources(max_entries, max_bytes, std::iter::empty())
    }

    /// Creates an [`ImageCache`] prepending `extra_sources` (for example a disk-cached
    /// [`crate::HttpImageAssetSource`]) ahead of the built-in `data:`/`file://` sources and
    /// process-wide [`AssetSourceChain::global`].
    pub fn with_extra_sources(
        max_entries: usize,
        max_bytes: usize,
        extra_sources: impl IntoIterator<Item = Arc<dyn AssetSource>>,
    ) -> Self {
        let extra: Vec<Arc<dyn AssetSource>> = extra_sources.into_iter().collect();
        Self::build(max_entries, max_bytes, |registered| {
            let own = Arc::new(RegisteredBytesAssetSource::new(registered)) as Arc<dyn AssetSource>;
            let chain = builtin_sources(std::iter::once(own).chain(extra));
            ImagePipeline::with_globals(chain, DecoderChain::new())
        })
    }

    /// Creates an [`ImageCache`] that resolves only through `sources` and `decoders` (no
    /// built-in or process-wide chains), for isolated or custom codec pipelines.
    pub fn isolated(
        max_entries: usize,
        max_bytes: usize,
        sources: AssetSourceChain,
        decoders: ImageDecoderChain,
    ) -> Self {
        Self::build(max_entries, max_bytes, |_| ImagePipeline::isolated(sources, decoders))
    }

    fn build(max_entries: usize, max_bytes: usize, pipeline: impl FnOnce(RegisteredSources) -> ImagePipeline) -> Self {
        let clamped_entries = max_entries.min(MAX_IMAGE_CACHE_SLOTS);
        let res = AsyncResourceState::with_hasher(
            clamped_entries,
            max_bytes,
            clamped_entries.min(64),
            DurationMs(FAILED_DECODE_RETRY_MS),
            IdentityU64BuildHasher,
        );
        let slot_cap = res.lru().max_entries();
        let state = Mutex::new(CacheState {
            res,
            by_src: HashMap::with_capacity_and_hasher(clamped_entries.min(64), IdentityU64BuildHasher),
            dimensions: SlabLru::with_initial_capacity_and_hasher(
                META_MAX_ENTRIES,
                META_MAX_BYTES,
                32,
                IdentityU64BuildHasher,
            ),
        });
        let registered_sources: RegisteredSources = Arc::new(Mutex::new(SlabLru::with_initial_capacity_and_hasher(
            REGISTERED_SOURCE_MAX_ENTRIES,
            REGISTERED_SOURCE_MAX_BYTES,
            8,
            IdentityU64BuildHasher,
        )));
        let pipeline = pipeline(Arc::clone(&registered_sources));
        let slot_decoded_ids = (0..slot_cap)
            .map(|_| AtomicU64::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let slot_referenced = (0..slot_cap)
            .map(|_| AtomicBool::new(false))
            .collect::<Vec<_>>()
            .into_boxed_slice();

        let core = Arc::new_cyclic(|weak| ImageCacheCore {
            state,
            registered_sources,
            pipeline,
            slot_decoded_ids,
            slot_referenced,
            // The one clock of the failure backoff and of the scheduled retry wakes.
            pool: new_decoder_pool(weak.clone(), ResourceClock::default_clock()),
            decode_mode: AtomicU8::new(DecodeMode::Auto as u8),
            decode_count: AtomicU64::new(0),
            frame_epoch: AtomicU64::new(1),
            hub_registered: AtomicBool::new(false),
        });
        Self { core }
    }

    /// Registers a per-cache [`ResourceDecoder`](nativeview_resources::ResourceDecoder) at the
    /// highest priority, ahead of the process-wide decoders (replacing one with the same name).
    pub fn register_decoder(&self, decoder: Arc<ImageDecoder>) {
        self.core.pipeline.decoders.register(decoder);
    }

    /// Registers a per-cache [`AssetSource`] at the highest priority, ahead of the built-in and
    /// process-wide sources (replacing one with the same name).
    pub fn register_asset_source(&self, source: Arc<dyn AssetSource>) {
        self.core.pipeline.sources.register(source);
    }

    /// Replaces the clock of the failed-decode backoff ([`crate::policy::FAILED_DECODE_RETRY_MS`])
    /// and of the wake that retries a failed image when it ends; tests inject
    /// [`ResourceClock::manual`], advance it, then call [`Self::notify_clock_advanced`].
    pub fn set_clock(&self, clock: ResourceClock) {
        self.core.pool.set_clock(clock);
    }

    /// Lets the decode workers observe a manual clock that was advanced (scheduled wakes now due).
    pub fn notify_clock_advanced(&self) {
        self.core.pool.notify_time_advanced();
    }

    /// Holds (`true`) or releases (`false`) the decode workers: queued jobs are not started while
    /// held, so tests can observe coalescing and fences deterministically. Running jobs finish.
    /// [`Self::drain_workers`] panics at once while held with queued jobs (they could never start).
    pub fn hold_workers(&self, held: bool) {
        self.core.pool.hold(held);
    }

    /// Configures sync/async decode behavior for draw-time lookups.
    pub fn set_decode_mode(&self, mode: DecodeMode) {
        self.core.decode_mode.store(mode as u8, Ordering::Release);
    }

    /// Returns the active [`DecodeMode`] governing draw-time cold misses.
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

    /// Returns the current purge [`ResourceGeneration`] used to fence in-flight decodes.
    pub fn generation(&self) -> ResourceGeneration {
        self.core.state.lock().unwrap_or_else(|e| e.into_inner()).res.generation()
    }

    /// Returns the number of currently queued or in-flight background decode jobs.
    pub fn in_flight_count(&self) -> usize {
        self.core.pool.in_flight_count()
    }

    /// Decodes running plus wakes being delivered (diagnostic).
    pub fn active_decode_count(&self) -> usize {
        self.core.pool.active_count()
    }

    /// Waits until every queued and active decode has finished and its wake has been delivered,
    /// and every scheduled wake that is due has been delivered.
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
        {
            let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
            if let BestBucketLookup::Hit { handle, image, .. } =
                ImageCacheCore::lookup_best_locked(&mut guard, src, src_hash, 0)
            {
                return Ok((Some(handle), image));
            }
        }
        let (img, _) = self.core.decode_job(None, src, 0.0, 0.0, ImageFit::Contain, None)?;
        let decoded = Arc::new(img);
        let arc_key: Arc<str> = Arc::from(src);
        let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((h, img)) = ImageCacheCore::lookup_exact_locked(&mut guard, src, src_hash, 0) {
            return Ok((Some(h), img));
        }
        let handle_opt = self.core.insert_locked(&mut guard, arc_key, src_hash, 0, &decoded);
        Ok((handle_opt, decoded))
    }

    /// Synchronous full-resolution lookup or decode returning `(Option<ImageSlot>, Arc<DecodedImage>)`.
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
        let (slot, entry) = guard.res.lru().peek_slot_and_value(&key_hash)?;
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

    /// Synchronous full-resolution lookup or decode returning the resident [`DecodedImage`].
    pub fn get_or_decode(&self, src: &str) -> Result<Arc<DecodedImage>, ImageDecodeError> {
        self.get_or_decode_with_handle(src).map(|(_, img)| img)
    }

    /// Registers raw PNG bytes under a deterministic content-addressed key, retaining the compact
    /// encoded bytes inside a bounded LRU (64 entries / 16 MiB) for re-hydration after eviction.
    pub fn register_png_bytes(&self, png_bytes: &[u8]) -> Result<String, ImageDecodeError> {
        let key = format!(
            "nv-mem://png/{:016x}-{}",
            nativeview_abi::xxh64(png_bytes, 0),
            png_bytes.len()
        );
        let _ = self.get_or_decode_png_bytes(&key, png_bytes)?;
        let src_hash = image_src_hash(&key);
        let arc_key: Arc<str> = Arc::from(key.as_str());
        let arc_bytes: Arc<[u8]> = Arc::from(png_bytes);
        let mut guard = self
            .core
            .registered_sources
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.insert(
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
    /// - `Critical`: purges `100%`, bumps [`ResourceGeneration`], and discards queued jobs.
    pub fn trim_memory(&self, level: MemoryPressureLevel) {
        let _ = self.trim_memory_with_outcome(level);
    }

    /// Trims resident decoded RGBA buffers under `level` and returns exact `(bytes_freed, entries_evicted)`.
    pub fn trim_memory_with_outcome(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        match level {
            MemoryPressureLevel::Moderate | MemoryPressureLevel::Background => {
                let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
                let bytes_before = guard.res.lru().live_bytes();
                let entries_before = guard.res.lru().len();
                let target = level.trim_target_bytes(guard.res.lru().max_bytes());
                self.trim_locked_to_bytes(&mut guard, target);
                MemoryTrimOutcome {
                    bytes_freed: bytes_before.saturating_sub(guard.res.lru().live_bytes()),
                    entries_evicted: entries_before.saturating_sub(guard.res.lru().len()),
                }
            }
            MemoryPressureLevel::Critical => self.purge(false),
        }
    }

    fn purge(&self, with_metadata: bool) -> MemoryTrimOutcome {
        let (new_gen, outcome) = {
            let mut guard = self.core.state.lock().unwrap_or_else(|e| e.into_inner());
            let outcome = guard.res.purge(|_, _, _| {});
            guard.by_src.clear();
            if with_metadata {
                guard.dimensions.clear();
            }
            for cell in &self.core.slot_decoded_ids {
                cell.store(0, Ordering::Release);
            }
            for flag in &self.core.slot_referenced {
                flag.store(false, Ordering::Release);
            }
            (guard.res.generation(), outcome)
        };
        if with_metadata {
            self.core
                .registered_sources
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
        }
        self.core.pool.clear_older_than(new_gen);
        self.core.pool.notify_wake_coalesced();
        outcome
    }

    fn trim_locked_to_bytes(&self, guard: &mut CacheState, target_bytes: usize) {
        let mut evicted_bits: Vec<(u64, u16)> = Vec::new();
        guard.res.lru_mut().evict_where_until_bytes(
            target_bytes,
            |_, entry| entry.oversized,
            |slot, _, entry| {
                self.core.store_slot_id(slot, 0);
                evicted_bits.push((entry.src_hash, entry.bucket_px));
            },
        );
        guard.res.lru_mut().trim_to_bytes_with_evict(target_bytes, |slot, _, entry| {
            self.core.store_slot_id(slot, 0);
            evicted_bits.push((entry.src_hash, entry.bucket_px));
        });
        for (src_hash, bucket_px) in evicted_bits {
            guard.clear_bucket_bit(src_hash, bucket_px);
        }
    }

    /// Returns the number of resident decoded image entries currently in the cache.
    pub fn len(&self) -> usize {
        self.core
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .res
            .lru()
            .len()
    }

    /// Returns `true` if the cache currently holds no resident decoded images.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the total resident RGBA byte footprint currently tracked by the cache.
    pub fn total_bytes(&self) -> usize {
        self.core
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .res
            .lru()
            .live_bytes()
    }

    /// Purges all resident decoded images, cached dimensions, and registered byte sources.
    pub fn clear(&self) {
        let _ = self.purge(true);
    }
}

impl MemoryTrimParticipant for ImageCache {
    fn name(&self) -> &'static str {
        "image-cache"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        self.trim_memory_with_outcome(level)
    }
}
