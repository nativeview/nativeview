//! Internal mutex-guarded state and quantized bucket lookup primitives for [`super::ImageCache`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_media_fit::ImageFit;
use nativeview_resources::AsyncResourceState;
use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};

use crate::loader::{registered_bytes, ImagePipeline, RegisteredSources};
use crate::policy::{bucket_bit_index, bucket_from_bit_index};
use super::data_uri::{decode_bytes_with_fit, decode_uri_with_fit};
use super::worker::ImageDecoderPool;
use super::{
    image_key_hash_from_src_hash, DecodedImage, ImageDecodeError, ImageKeyHash, ImageSlot,
    ImageSlotHandle,
};

/// Bounded source retention cap for [`super::ImageCache::register_png_bytes`] (`16 MiB` / `64`).
pub(crate) const REGISTERED_SOURCE_MAX_ENTRIES: usize = 64;
pub(crate) const REGISTERED_SOURCE_MAX_BYTES: usize = 16 * 1024 * 1024;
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
    /// Decoded entries, the purge generation, and the failure backoff (request keys whose decode
    /// failed: corrupt/unsupported source, or a buffer the cache cannot hold even at the clamped
    /// bucket; retried after [`crate::policy::FAILED_DECODE_RETRY_MS`], forgotten by a purge).
    pub(crate) res: AsyncResourceState<ImageKeyHash, CacheEntry, IdentityU64BuildHasher>,
    /// 14-bit bitmask per `src_hash`: bit 0 = natural (`bucket_px == 0`), bits 1..=13 =
    /// `IMAGE_DECODE_BUCKETS[0..13]`. Enables O(1) hysteresis/placeholder lookup without `Vec`s.
    pub(crate) by_src: HashMap<u64, u16, IdentityU64BuildHasher>,
    /// Off-thread populated `(nat_w, nat_h)` header metadata table (`src_hash -> (nat_w, nat_h)`).
    pub(crate) dimensions: SlabLru<u64, (u32, u32), IdentityU64BuildHasher>,
}

impl std::fmt::Debug for CacheState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CacheState").field("res", &self.res).finish()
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
    pub(crate) fn record_dimensions(&mut self, src_hash: u64, nat_w: u32, nat_h: u32) {
        if nat_w > 0 && nat_h > 0 {
            self.dimensions.insert(src_hash, (nat_w, nat_h), 16);
        }
    }
}

pub(crate) struct ImageCacheCore {
    pub(crate) state: Mutex<CacheState>,
    /// Bounded LRU retaining compact encoded PNG bytes for `register_png_bytes` re-hydration,
    /// also exposed through [`crate::RegisteredBytesAssetSource`].
    pub(crate) registered_sources: RegisteredSources,
    pub(crate) pipeline: ImagePipeline,
    pub(crate) slot_decoded_ids: Box<[AtomicU64]>,
    pub(crate) slot_referenced: Box<[AtomicBool]>,
    pub(crate) pool: ImageDecoderPool,
    pub(crate) decode_mode: AtomicU8,
    pub(crate) decode_count: AtomicU64,
    pub(crate) frame_epoch: AtomicU64,
    pub(crate) hub_registered: AtomicBool,
}

impl std::fmt::Debug for ImageCacheCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageCacheCore")
            .field("decode_count", &self.decode_count.load(Ordering::Relaxed))
            .field("frame_epoch", &self.frame_epoch.load(Ordering::Relaxed))
            .field("hub_registered", &self.hub_registered.load(Ordering::Relaxed))
            .finish()
    }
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

    pub(crate) fn lookup_registered_bytes(&self, src: &str) -> Option<Arc<[u8]>> {
        registered_bytes(&self.registered_sources, src)
    }

    /// Decodes `inline` bytes (or else loads `src`) for `dst_w_px x dst_h_px` under `fit`;
    /// returns the image and its effective bucket. Counts successful decodes.
    pub(crate) fn decode_job(
        &self,
        inline: Option<&[u8]>,
        src: &str,
        dst_w_px: f32,
        dst_h_px: f32,
        fit: ImageFit,
        explicit_bucket: Option<u16>,
    ) -> Result<(DecodedImage, u16), ImageDecodeError> {
        let edge = explicit_bucket.map(u32::from);
        let decoded = match inline {
            Some(bytes) => decode_bytes_with_fit(&self.pipeline, bytes, dst_w_px, dst_h_px, fit, edge),
            None => decode_uri_with_fit(&self.pipeline, src, dst_w_px, dst_h_px, fit, edge),
        };
        if decoded.is_ok() {
            self.record_decode();
        }
        decoded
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

        let (slot_opt, _) = guard.res.lru_mut().insert_with_slot_and_second_chance_kv(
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

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn complete_async_decode(
        &self,
        src: Arc<str>,
        src_hash: u64,
        request_key: ImageKeyHash,
        generation: nativeview_resources::ResourceGeneration,
        decoded: Result<(Arc<DecodedImage>, u16), ImageDecodeError>,
    ) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.res.is_current(generation) {
            return false;
        }
        let _ = self.store_decoded_locked(&mut guard, request_key, src, src_hash, decoded);
        true
    }

    /// Inserts a finished decode, or starts `request_key`'s failure backoff when it failed or the
    /// cache cannot hold it. Returns the image (and its slot handle when resident) on success.
    pub(crate) fn store_decoded_locked(
        &self,
        guard: &mut CacheState,
        request_key: ImageKeyHash,
        src: Arc<str>,
        src_hash: u64,
        decoded: Result<(Arc<DecodedImage>, u16), ImageDecodeError>,
    ) -> Option<(Option<ImageSlotHandle>, Arc<DecodedImage>)> {
        let Ok((image, effective_bucket)) = decoded else {
            guard.res.record_failure(request_key, self.pool.now_ms());
            return None;
        };
        let handle = self.insert_locked(guard, src, src_hash, effective_bucket, &image);
        if handle.is_none() {
            guard.res.record_failure(request_key, self.pool.now_ms());
        }
        Some((handle, image))
    }

    pub(crate) fn lookup_exact_locked(
        guard: &mut CacheState,
        src: &str,
        src_hash: u64,
        bucket_px: u16,
    ) -> Option<(ImageSlotHandle, Arc<DecodedImage>)> {
        let key_hash = image_key_hash_from_src_hash(src_hash, bucket_px);
        let (slot, entry) = guard.res.lru_mut().get_slot_and_value_mut(&key_hash)?;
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
            if let Some((_, entry)) = guard.res.lru_mut().get_slot_and_value_mut(&key_hash) {
                entry.oversized = true;
            }
            return BestBucketLookup::Miss(Some(ph));
        }
        BestBucketLookup::Miss(
            best_placeholder.and_then(|b| Self::lookup_exact_locked(guard, src, src_hash, b)),
        )
    }
}
