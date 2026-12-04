//! Internal mutex-guarded state and quantized bucket lookup primitives for [`super::ImageCache`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::policy::{bucket_bit_index, bucket_from_bit_index};
use super::worker::ImageDecoderPool;
use super::{
    image_key_hash_from_src_hash, DecodeGeneration, DecodedImage, ImageKeyHash, ImageSlot,
    ImageSlotHandle,
};
use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};

/// Bounded source retention cap for legacy [`super::ImageCache::register_png_bytes`] (`16 MiB` / `64`).
pub(crate) const REGISTERED_SOURCE_MAX_ENTRIES: usize = 64;
pub(crate) const REGISTERED_SOURCE_MAX_BYTES: usize = 16 * 1024 * 1024;
/// Bounded per-generation table of request keys whose decode failed (corrupt/unsupported source,
/// or a buffer the cache cannot hold even at the clamped bucket): not re-decoded every repaint,
/// only again after [`crate::policy::FAILED_DECODE_RETRY_MS`].
pub(crate) const FAILED_MAX_ENTRIES: usize = 256;
/// Bounded natural-dimension metadata cache (`src_hash -> (nat_w, nat_h)`).
pub(crate) const META_MAX_ENTRIES: usize = 1024;
pub(crate) const META_MAX_BYTES: usize = 1024 * 16;

pub(crate) enum BestBucketLookup {
    Hit {
        handle: ImageSlotHandle,
        image: Arc<DecodedImage>,
        exact: bool,
    },
    Miss(Option<(ImageSlotHandle, Arc<DecodedImage>)>),
}

#[derive(Debug)]
pub(crate) struct CacheEntry {
    pub(crate) src: Arc<str>,
    pub(crate) src_hash: u64,
    pub(crate) bucket_px: u16,
    pub(crate) oversized: bool,
    pub(crate) image: Arc<DecodedImage>,
}

pub(crate) struct RegisteredSource {
    pub(crate) key: Arc<str>,
    pub(crate) bytes: Arc<[u8]>,
}

pub(crate) struct CacheState {
    pub(crate) lru: SlabLru<ImageKeyHash, CacheEntry, IdentityU64BuildHasher>,
    /// 14-bit bitmask per `src_hash`: bit 0 = natural (`bucket_px == 0`), bits 1..=13 =
    /// `IMAGE_DECODE_BUCKETS[0..13]`. Enables O(1) hysteresis/placeholder lookup without `Vec`s.
    pub(crate) by_src: HashMap<u64, u16, IdentityU64BuildHasher>,
    /// Off-thread populated `(nat_w, nat_h)` header metadata table (`src_hash -> (nat_w, nat_h)`).
    pub(crate) dimensions: SlabLru<u64, (u32, u32), IdentityU64BuildHasher>,
    /// Request keys whose decode failed in the current generation, with the failure time
    /// (cache clock time; cleared by every purge; retried [`FAILED_DECODE_RETRY`] later).
    pub(crate) failed: SlabLru<ImageKeyHash, Duration, IdentityU64BuildHasher>,
    /// Bounded LRU retaining compact encoded PNG bytes for `register_png_bytes` re-hydration.
    pub(crate) registered_sources: SlabLru<u64, RegisteredSource, IdentityU64BuildHasher>,
    pub(crate) generation: DecodeGeneration,
}

impl std::fmt::Debug for CacheState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CacheState")
            .field("len", &self.lru.len())
            .field("live_bytes", &self.lru.live_bytes())
            .field("generation", &self.generation)
            .finish()
    }
}

impl CacheState {
    #[inline]
    pub(crate) fn set_bucket_bit(&mut self, src_hash: u64, bucket_px: u16) {
        let bit = 1u16 << bucket_bit_index(bucket_px);
        *self.by_src.entry(src_hash).or_insert(0) |= bit;
    }

    #[inline]
    pub(crate) fn clear_bucket_bit(&mut self, src_hash: u64, bucket_px: u16) {
        let bit = 1u16 << bucket_bit_index(bucket_px);
        if let Some(mask) = self.by_src.get_mut(&src_hash) {
            *mask &= !bit;
            if *mask == 0 {
                self.by_src.remove(&src_hash);
            }
        }
    }

    #[inline]
    pub(crate) fn record_failure(&mut self, request_key: ImageKeyHash, now: Duration) {
        self.failed.insert(request_key, now, 1);
    }

    /// While `request_key` is inside its failure backoff at `now`: the clock time it ends.
    #[inline]
    pub(crate) fn failure_retry_at(&self, request_key: &ImageKeyHash, now: Duration) -> Option<Duration> {
        self.failed
            .peek(request_key)
            .map(|&at| at + FAILED_DECODE_RETRY)
            .filter(|&retry_at| now < retry_at)
    }

    #[inline]
    pub(crate) fn record_dimensions(&mut self, src_hash: u64, nat_w: u32, nat_h: u32) {
        if nat_w > 0 && nat_h > 0 {
            self.dimensions.insert(src_hash, (nat_w, nat_h), 16);
        }
    }
}

/// How long a failed decode is remembered before it is retried.
pub(crate) const FAILED_DECODE_RETRY: Duration =
    Duration::from_millis(crate::policy::FAILED_DECODE_RETRY_MS as u64);

#[derive(Debug)]
pub(crate) struct ImageCacheCore {
    pub(crate) state: Mutex<CacheState>,
    pub(crate) slot_decoded_ids: Box<[AtomicU64]>,
    pub(crate) slot_referenced: Box<[AtomicBool]>,
    pub(crate) pool: ImageDecoderPool,
    pub(crate) decode_mode: AtomicU8,
    pub(crate) decode_count: AtomicU64,
    pub(crate) frame_epoch: AtomicU64,
    pub(crate) hub_registered: AtomicBool,
}

impl ImageCacheCore {
    #[inline]
    pub(crate) fn store_slot_id(&self, slot: u32, decoded_id: u64) {
        if let Some(cell) = self.slot_decoded_ids.get(slot as usize) {
            cell.store(decoded_id, Ordering::Release);
        }
        if let Some(flag) = self.slot_referenced.get(slot as usize) {
            flag.store(false, Ordering::Release);
        }
    }

    #[inline]
    pub(crate) fn record_decode(&self) {
        self.decode_count.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn insert_locked(
        &self,
        guard: &mut CacheState,
        src: Arc<str>,
        src_hash: u64,
        bucket_px: u16,
        decoded: &Arc<DecodedImage>,
    ) -> Option<ImageSlotHandle> {
        let effective_bucket = if decoded.is_natural_size() { 0 } else { bucket_px };
        let key_hash = image_key_hash_from_src_hash(src_hash, effective_bucket);
        let bytes = decoded.byte_len();
        guard.record_dimensions(src_hash, decoded.natural_width(), decoded.natural_height());

        let mut evicted_bits: [(u64, u16); 8] = [(0, 0); 8];
        let mut evicted_inline = 0usize;
        let mut evicted_overflow: Vec<(u64, u16)> = Vec::new();

        let (slot_opt, _) = guard.lru.insert_with_slot_and_second_chance_kv(
            key_hash,
            CacheEntry {
                src,
                src_hash,
                bucket_px: effective_bucket,
                oversized: false,
                image: Arc::clone(decoded),
            },
            bytes,
            |tail_idx| {
                self.slot_referenced
                    .get(tail_idx as usize)
                    .is_some_and(|flag| flag.swap(false, Ordering::AcqRel))
            },
            |evicted_idx, _, old_entry| {
                self.store_slot_id(evicted_idx, 0);
                if evicted_inline < evicted_bits.len() {
                    evicted_bits[evicted_inline] = (old_entry.src_hash, old_entry.bucket_px);
                    evicted_inline += 1;
                } else {
                    evicted_overflow.push((old_entry.src_hash, old_entry.bucket_px));
                }
            },
        );
        for &(eh, eb) in &evicted_bits[..evicted_inline] {
            guard.clear_bucket_bit(eh, eb);
        }
        for (eh, eb) in evicted_overflow {
            guard.clear_bucket_bit(eh, eb);
        }
        slot_opt.map(|slot| {
            guard.set_bucket_bit(src_hash, effective_bucket);
            self.store_slot_id(slot, decoded.id());
            ImageSlotHandle::new(
                ImageSlot::new(slot),
                effective_bucket,
                decoded.is_natural_size(),
                decoded.id(),
            )
        })
    }

    /// Inserts an off-thread decode result (`Err` = the decode failed) for `request_key`. Returns
    /// whether the UI must repaint: `true` when the image became resident, and also when it was
    /// rejected as over budget (its natural size is now known, so the repaint requests a bucket
    /// clamped to the budget; the rejected key is recorded so it is never decoded again), and
    /// when it failed (the placeholder repaints into `Failed`, scheduling the retry wake).
    /// Generation-fenced results never wake: the purge that fenced them already woke once.
    pub(crate) fn complete_async_decode(
        &self,
        src: Arc<str>,
        src_hash: u64,
        request_key: ImageKeyHash,
        expected_gen: DecodeGeneration,
        decoded: Result<(Arc<DecodedImage>, u16), ()>,
    ) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.generation != expected_gen {
            return false;
        }
        let Ok((image, effective_bucket)) = decoded else {
            // Wake so a `Pending` placeholder repaints into `Failed`; that lookup schedules the
            // wake that retries it once the backoff ends.
            guard.record_failure(request_key, self.pool.now());
            return true;
        };
        if self
            .insert_locked(&mut guard, src, src_hash, effective_bucket, &image)
            .is_none()
        {
            guard.record_failure(request_key, self.pool.now());
        }
        true
    }

    pub(crate) fn lookup_exact_locked(
        guard: &mut CacheState,
        src: &str,
        src_hash: u64,
        bucket_px: u16,
    ) -> Option<(ImageSlotHandle, Arc<DecodedImage>)> {
        let key_hash = image_key_hash_from_src_hash(src_hash, bucket_px);
        let (slot, entry) = guard.lru.get_slot_and_value_mut(&key_hash)?;
        if entry.src.as_ref() != src || entry.bucket_px != bucket_px {
            return None;
        }
        entry.oversized = false;
        let handle = ImageSlotHandle::new(
            ImageSlot::new(slot),
            entry.bucket_px,
            entry.image.is_natural_size(),
            entry.image.id(),
        );
        Some((handle, Arc::clone(&entry.image)))
    }

    /// Resolves any resident bucket for `src` against `needed_bucket` using the 14-bit per-source
    /// bitmask:
    /// - Exact or natural hit → `Hit { exact }`
    /// - Hysteresis hit `cached ∈ [needed, needed * 2]` → `Hit { exact: false }`
    /// - Oversized `cached > needed * 2` → marks `oversized = true` (first to go under
    ///   `Moderate` trim) and returns `Miss(Some(..))`: the caller draws it as a placeholder AND
    ///   enqueues a right-sized downscale, so warm frames converge back onto the lock-free
    ///   handle fast path instead of taking the cache mutex every frame.
    /// - Smaller placeholder `cached < needed` → `Miss(Some(..))` so caller draws placeholder
    ///   immediately AND enqueues upgrade for `needed`.
    pub(crate) fn lookup_best_locked(
        guard: &mut CacheState,
        src: &str,
        src_hash: u64,
        needed_bucket: u16,
    ) -> BestBucketLookup {
        let mask = guard.by_src.get(&src_hash).copied().unwrap_or(0);
        if mask == 0 {
            return BestBucketLookup::Miss(None);
        }
        if (mask & 1) != 0
            && let Some((h, img)) = Self::lookup_exact_locked(guard, src, src_hash, 0)
        {
            return BestBucketLookup::Hit {
                handle: h,
                image: img,
                exact: needed_bucket == 0,
            };
        }
        if needed_bucket == 0 {
            let highest_bit = 15 - mask.leading_zeros();
            let ph_bucket = bucket_from_bit_index(highest_bit);
            let ph = Self::lookup_exact_locked(guard, src, src_hash, ph_bucket);
            return BestBucketLookup::Miss(ph);
        }

        let exact_bit = 1u16 << bucket_bit_index(needed_bucket);
        if (mask & exact_bit) != 0
            && let Some((h, img)) = Self::lookup_exact_locked(guard, src, src_hash, needed_bucket)
        {
            return BestBucketLookup::Hit {
                handle: h,
                image: img,
                exact: true,
            };
        }

        let max_hysteresis = needed_bucket.saturating_mul(2);
        let mut best_hysteresis: Option<u16> = None;
        let mut best_oversized: Option<u16> = None;
        let mut best_placeholder: Option<u16> = None;
        let mut bits = mask & !1u16;
        while bits != 0 {
            let bit = bits.trailing_zeros();
            bits &= bits - 1;
            let b = bucket_from_bit_index(bit);
            if b >= needed_bucket && b <= max_hysteresis {
                best_hysteresis = Some(best_hysteresis.map_or(b, |prev| prev.min(b)));
            } else if b > max_hysteresis {
                best_oversized = Some(best_oversized.map_or(b, |prev| prev.min(b)));
            } else {
                best_placeholder = Some(best_placeholder.map_or(b, |prev| prev.max(b)));
            }
        }

        if let Some(b) = best_hysteresis
            && let Some((h, img)) = Self::lookup_exact_locked(guard, src, src_hash, b)
        {
            return BestBucketLookup::Hit {
                handle: h,
                image: img,
                exact: false,
            };
        }
        if let Some(b) = best_oversized
            && let Some(ph) = Self::lookup_exact_locked(guard, src, src_hash, b)
        {
            let key_hash = image_key_hash_from_src_hash(src_hash, b);
            if let Some((_, entry)) = guard.lru.get_slot_and_value_mut(&key_hash) {
                entry.oversized = true;
            }
            return BestBucketLookup::Miss(Some(ph));
        }
        BestBucketLookup::Miss(
            best_placeholder.and_then(|b| Self::lookup_exact_locked(guard, src, src_hash, b)),
        )
    }
}
