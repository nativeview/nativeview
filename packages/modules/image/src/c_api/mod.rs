//! Inbound C ABI (`nv_image_cache_*`) exposing the shared bounded LRU image cache policy
//! (lookup, bucket selection, in-flight coalescing with TTL + cancel, generation fencing,
//! failed-decode backoff, memory-pressure trim, and eviction callbacks) to C++ / Swift / Java /
//! Dart hosts with zero allocations on the hit path.

mod ffi;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use nativeview_abi::schema::{AbiFileDescriptor, AbiRecordDescriptor, NvEnumSchema, NvStructSchema};
use nativeview_abi::{MemoryPressureLevel, NvAbi};
use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};

use crate::policy::{quantize_decode_bucket, FAILED_DECODE_RETRY_MS, IMAGE_DECODE_BUCKETS};

pub use ffi::{
    destroy_boxed_handle, nv_image_cache_cancel, nv_image_cache_create, nv_image_cache_deliver,
    nv_image_cache_destroy, nv_image_cache_fail, nv_image_cache_lookup,
    nv_image_cache_lookup_retained, nv_image_cache_peek_retained, nv_image_cache_stats,
    nv_image_cache_trim,
};

/// Maximum time an in-flight decode entry stays coalesced before a subsequent `lookup()` may
/// retry it (30 s), preventing permanent wedging if a worker is dropped without calling `cancel`.
pub const IN_FLIGHT_TTL_MS: u64 = 30_000;

/// Lookup status returned by [`nv_image_cache_lookup`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(c_prefix = "NV_IMAGE_LOOKUP_")]
pub enum NvImageLookupStatus {
    Miss = 0,
    Hit = 1,
    InFlight = 2,
    FailedBackoff = 3,
    Invalid = 4,
}

pub const NV_IMAGE_LOOKUP_MISS: u8 = NvImageLookupStatus::Miss as u8;
pub const NV_IMAGE_LOOKUP_HIT: u8 = NvImageLookupStatus::Hit as u8;
pub const NV_IMAGE_LOOKUP_IN_FLIGHT: u8 = NvImageLookupStatus::InFlight as u8;
pub const NV_IMAGE_LOOKUP_FAILED_BACKOFF: u8 = NvImageLookupStatus::FailedBackoff as u8;
pub const NV_IMAGE_LOOKUP_INVALID: u8 = NvImageLookupStatus::Invalid as u8;

nativeview_abi::abi_callbacks! {
    pub(crate) const IMAGE_CACHE_ABI_CALLBACKS;

    /// Callback invoked outside the cache lock whenever a handle stored in the cache is evicted,
    /// replaced, trimmed, or destroyed. `evict_ctx` must remain valid until `nv_image_cache_destroy`
    /// returns, and `evict_cb` must not re-enter `nv_image_cache_destroy`.
    pub type NvImageEvictCb = unsafe extern "C" fn(user_handle: usize, ctx: *mut c_void);

    /// Callback invoked while holding the cache mutex on a HIT in `nv_image_cache_lookup_retained`
    /// or `nv_image_cache_peek_retained`. Must not re-enter `nv_image_cache_*`, acquire outer locks
    /// that could deadlock with `evict_cb`, or unwind. Skipped when `user_handle == 0`.
    pub type NvImageRetainCb = unsafe extern "C" fn(user_handle: usize, ctx: *mut c_void);
}

/// Result of one [`nv_image_cache_lookup`] call.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, NvAbi)]
#[nativeview_abi(size_64 = 24)]
pub struct NvImageLookupResult {
    #[nativeview_abi(offset = 0)]
    pub status: u8,
    #[nativeview_abi(offset = 1)]
    pub _pad0: u8,
    #[nativeview_abi(offset = 2)]
    pub bucket: u16,
    #[nativeview_abi(offset = 4)]
    pub generation: u32,
    #[nativeview_abi(offset = 8)]
    pub width: u32,
    #[nativeview_abi(offset = 12)]
    pub height: u32,
    #[nativeview_abi(offset = 16)]
    pub user_handle: usize,
}

/// Single-source `#[derive(NvAbi)]` descriptor rendered by `nv codegen abi` into
/// `packages/modules/image/cxx/include/nv/image/nv_image_cache_abi.generated.h`.
pub const IMAGE_CACHE_ABI_DESC: AbiFileDescriptor = AbiFileDescriptor {
    namespace: Some("NvImageCacheAbi"),
    consts: &[],
    aliases: &[],
    callbacks: IMAGE_CACHE_ABI_CALLBACKS,
    enums: &[<NvImageLookupStatus as NvEnumSchema>::SCHEMA],
    records: &[AbiRecordDescriptor::Struct(<NvImageLookupResult as NvStructSchema>::SCHEMA)],
    vtables: &[],
};

#[derive(Debug, Clone)]
struct CachedHostImage {
    url: Box<[u8]>,
    width: u32,
    height: u32,
    user_handle: usize,
}

#[derive(Debug, Clone, Copy)]
struct InFlightEntry {
    generation: u32,
    started_ms: u64,
}

struct NvImageCacheInner {
    lru: SlabLru<u64, CachedHostImage, IdentityU64BuildHasher>,
    failed_until_ms: SlabLru<u64, u64, IdentityU64BuildHasher>,
    in_flight: HashMap<u64, InFlightEntry, IdentityU64BuildHasher>,
    generation: u32,
}

/// Thread-safe opaque handle to a host-facing image cache policy instance.
pub struct NvImageCache {
    inner: Mutex<NvImageCacheInner>,
    evict_cb: Option<NvImageEvictCb>,
    evict_ctx: usize,
}

// SAFETY: `evict_ctx` is an opaque host context pointer passed back only to `evict_cb`.
unsafe impl Send for NvImageCache {}
// SAFETY: all mutable state is guarded by `Mutex`.
unsafe impl Sync for NvImageCache {}

impl NvImageCache {
    /// Creates a new [`NvImageCache`].
    ///
    /// # Safety
    /// If `evict_cb` is `Some`, `evict_ctx` must remain valid until `self` is dropped and
    /// `evict_cb` must be thread-safe and non-reentrant with `drop`.
    pub unsafe fn new(
        max_entries: usize,
        max_bytes: usize,
        evict_cb: Option<NvImageEvictCb>,
        evict_ctx: *mut c_void,
    ) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(1024);
        Self {
            inner: Mutex::new(NvImageCacheInner {
                lru: SlabLru::with_initial_capacity_and_hasher(
                    cap,
                    bytes,
                    cap.min(1024),
                    IdentityU64BuildHasher,
                ),
                failed_until_ms: SlabLru::with_initial_capacity_and_hasher(
                    cap.min(512),
                    cap.min(512) * 16,
                    cap.min(512),
                    IdentityU64BuildHasher,
                ),
                in_flight: HashMap::with_hasher(IdentityU64BuildHasher),
                generation: 1,
            }),
            evict_cb,
            evict_ctx: evict_ctx as usize,
        }
    }

    #[inline]
    fn key(url: &[u8], bucket: u16) -> u64 {
        nativeview_abi::xxh64(url, u64::from(bucket))
    }

    #[inline]
    fn is_valid_bucket(bucket: u16) -> bool {
        bucket == 0 || IMAGE_DECODE_BUCKETS.contains(&bucket)
    }

    #[inline]
    fn notify_evicted(&self, handles: &[usize]) {
        if let Some(cb) = self.evict_cb {
            let ctx = self.evict_ctx as *mut c_void;
            for &h in handles {
                if h != 0 {
                    // SAFETY: caller guarantees `evict_cb` and `evict_ctx` are valid until destroy.
                    unsafe { cb(h, ctx) };
                }
            }
        }
    }

    /// Looks up `(url, target_w, target_h)`. Zero allocations on the hit path.
    #[inline]
    pub fn lookup(&self, url: &[u8], target_w: f32, target_h: f32, now_ms: u64) -> NvImageLookupResult {
        // SAFETY: `retain_cb` is `None`.
        unsafe { self.lookup_retained(url, target_w, target_h, now_ms, None, std::ptr::null_mut()) }
    }

    /// Delivers a decoded host image handle into the cache (fenced by `generation`).
    ///
    /// **Ownership rule**: the cache takes ownership of `user_handle` **only** when this returns
    /// `true` (`1`), in which case `evict_cb` will eventually be called for it. When this returns
    /// `false` (`0`), `evict_cb` is **not** called for `user_handle` and the caller retains
    /// ownership to release it immediately.
    #[allow(clippy::too_many_arguments)]
    pub fn deliver(
        &self,
        url: &[u8],
        bucket: u16,
        generation: u32,
        width: u32,
        height: u32,
        byte_cost: usize,
        user_handle: usize,
        now_ms: u64,
    ) -> bool {
        if url.is_empty() || !Self::is_valid_bucket(bucket) {
            return false;
        }
        let k = Self::key(url, bucket);
        let fail_k = nativeview_abi::xxh64(url, 0);
        let mut evicted = Vec::new();
        let inserted = {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            if generation != inner.generation {
                false
            } else {
                inner.in_flight.remove(&k);
                let cost = byte_cost.max(1);
                if cost > inner.lru.max_bytes() {
                    let until = now_ms.saturating_add(u64::from(FAILED_DECODE_RETRY_MS));
                    let _ = inner.failed_until_ms.insert(fail_k, until, 16);
                    false
                } else {
                    if let Some(prev) = inner.lru.remove(&k)
                        && prev.user_handle != user_handle
                    {
                        evicted.push(prev.user_handle);
                    }
                    let (slot, _) = inner.lru.insert_with_slot_and_second_chance_kv(
                        k,
                        CachedHostImage {
                            url: url.into(),
                            width,
                            height,
                            user_handle,
                        },
                        cost,
                        |_| false,
                        |_, _, old| evicted.push(old.user_handle),
                    );
                    if slot.is_some() {
                        let _ = inner.failed_until_ms.remove(&fail_k);
                        true
                    } else {
                        false
                    }
                }
            }
        };
        self.notify_evicted(&evicted);
        inserted
    }

    pub fn fail(&self, url: &[u8], bucket: u16, generation: u32, now_ms: u64) {
        if url.is_empty() {
            return;
        }
        let k = Self::key(url, bucket);
        let fail_k = nativeview_abi::xxh64(url, 0);
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if generation != inner.generation {
            return;
        }
        inner.in_flight.remove(&k);
        let until = now_ms.saturating_add(u64::from(FAILED_DECODE_RETRY_MS));
        let _ = inner.failed_until_ms.insert(fail_k, until, 16);
    }

    /// Cancels an in-flight decode for `(url, bucket)` without recording failure backoff.
    pub fn cancel(&self, url: &[u8], bucket: u16, generation: u32) {
        if url.is_empty() {
            return;
        }
        let k = Self::key(url, bucket);
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if generation != inner.generation {
            return;
        }
        inner.in_flight.remove(&k);
    }

    pub fn stats(&self) -> (usize, usize) {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        (inner.lru.len(), inner.lru.live_bytes())
    }

    /// Looks up `(url, target_w, target_h)` and invokes `retain_cb` under the cache mutex on `HIT`.
    ///
    /// # Safety
    /// If `retain_cb` is `Some`, `retain_ctx` must be valid for the duration of the callback and
    /// `retain_cb` must not re-enter `self`.
    pub unsafe fn lookup_retained(
        &self,
        url: &[u8],
        target_w: f32,
        target_h: f32,
        now_ms: u64,
        retain_cb: Option<NvImageRetainCb>,
        retain_ctx: *mut c_void,
    ) -> NvImageLookupResult {
        if url.is_empty() || !target_w.is_finite() || !target_h.is_finite() {
            return NvImageLookupResult {
                status: NV_IMAGE_LOOKUP_INVALID,
                ..Default::default()
            };
        }
        let max_edge = target_w.max(target_h);
        let bucket = if max_edge > 0.0 {
            quantize_decode_bucket(max_edge.ceil() as u32)
        } else {
            0
        };
        let k = Self::key(url, bucket);
        let fail_k = nativeview_abi::xxh64(url, 0);
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = inner.generation;
        if let Some(entry) = inner.lru.get_mut(&k)
            && entry.url.as_ref() == url
        {
            if entry.user_handle != 0
                && let Some(cb) = retain_cb
            {
                // SAFETY: invoked while holding `inner` lock so `user_handle` cannot be evicted concurrently.
                unsafe { cb(entry.user_handle, retain_ctx) };
            }
            return NvImageLookupResult {
                status: NV_IMAGE_LOOKUP_HIT,
                _pad0: 0,
                bucket,
                generation,
                width: entry.width,
                height: entry.height,
                user_handle: entry.user_handle,
            };
        }
        if let Some(until) = inner.failed_until_ms.get_mut(&fail_k)
            && now_ms < *until
        {
            return NvImageLookupResult {
                status: NV_IMAGE_LOOKUP_FAILED_BACKOFF,
                _pad0: 0,
                bucket,
                generation,
                width: 0,
                height: 0,
                user_handle: 0,
            };
        }
        if let Some(&entry) = inner.in_flight.get(&k)
            && entry.generation == generation
            && now_ms.saturating_sub(entry.started_ms) < IN_FLIGHT_TTL_MS
        {
            return NvImageLookupResult {
                status: NV_IMAGE_LOOKUP_IN_FLIGHT,
                _pad0: 0,
                bucket,
                generation,
                width: 0,
                height: 0,
                user_handle: 0,
            };
        }
        inner.in_flight.insert(k, InFlightEntry { generation, started_ms: now_ms });
        NvImageLookupResult {
            status: NV_IMAGE_LOOKUP_MISS,
            _pad0: 0,
            bucket,
            generation,
            width: 0,
            height: 0,
            user_handle: 0,
        }
    }

    /// Read-only lookup: returns `HIT` (invoking `retain_cb` under the cache mutex) or `MISS`
    /// without mutating `in_flight` or `failed_until_ms`.
    ///
    /// # Safety
    /// Same as [`Self::lookup_retained`].
    pub unsafe fn peek_retained(
        &self,
        url: &[u8],
        target_w: f32,
        target_h: f32,
        retain_cb: Option<NvImageRetainCb>,
        retain_ctx: *mut c_void,
    ) -> NvImageLookupResult {
        if url.is_empty() || !target_w.is_finite() || !target_h.is_finite() {
            return NvImageLookupResult {
                status: NV_IMAGE_LOOKUP_INVALID,
                ..Default::default()
            };
        }
        let max_edge = target_w.max(target_h);
        let bucket = if max_edge > 0.0 {
            quantize_decode_bucket(max_edge.ceil() as u32)
        } else {
            0
        };
        let k = Self::key(url, bucket);
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = inner.generation;
        if let Some(entry) = inner.lru.peek(&k)
            && entry.url.as_ref() == url
        {
            if entry.user_handle != 0
                && let Some(cb) = retain_cb
            {
                // SAFETY: invoked while holding `inner` lock so `user_handle` cannot be evicted concurrently.
                unsafe { cb(entry.user_handle, retain_ctx) };
            }
            return NvImageLookupResult {
                status: NV_IMAGE_LOOKUP_HIT,
                _pad0: 0,
                bucket,
                generation,
                width: entry.width,
                height: entry.height,
                user_handle: entry.user_handle,
            };
        }
        NvImageLookupResult {
            status: NV_IMAGE_LOOKUP_MISS,
            _pad0: 0,
            bucket,
            generation,
            width: 0,
            height: 0,
            user_handle: 0,
        }
    }

    pub fn trim(&self, level: MemoryPressureLevel) {
        let mut evicted = Vec::new();
        {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let target = level.trim_target_bytes(inner.lru.max_bytes());
            inner.lru.trim_to_bytes_with_evict(target, |_, _, old| {
                evicted.push(old.user_handle);
            });
            if level == MemoryPressureLevel::Critical {
                inner.lru.clear();
                inner.failed_until_ms.clear();
                inner.in_flight.clear();
                inner.generation = inner.generation.wrapping_add(1).max(1);
            }
        }
        self.notify_evicted(&evicted);
    }
}

impl Drop for NvImageCache {
    fn drop(&mut self) {
        let mut evicted = Vec::new();
        let inner = self.inner.get_mut().unwrap_or_else(PoisonError::into_inner);
        inner.lru.trim_to_bytes_with_evict(0, |_, _, old| {
            evicted.push(old.user_handle);
        });
        inner.lru.clear();
        self.notify_evicted(&evicted);
    }
}
