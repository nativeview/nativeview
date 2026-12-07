//! Inbound C ABI (`nv_image_cache_*`) exposing the shared bounded LRU image cache policy
//! (lookup, bucket selection, in-flight coalescing with TTL + cancel, generation fencing,
//! failed-decode backoff, memory-pressure trim, and eviction callbacks) to C++ / Swift / Java /
//! Dart hosts with zero allocations on the hit path.

mod ffi;
#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use nativeview_abi::schema::{AbiFileDescriptor, AbiRecordDescriptor, NvEnumSchema, NvStructSchema};
use nativeview_abi::{DurationMs, MemoryPressureLevel, NvAbi};
use nativeview_resources::AsyncResourceState;
use nativeview_store::lru::IdentityU64BuildHasher;

use crate::policy::{quantize_decode_bucket, FAILED_DECODE_RETRY_MS, IMAGE_DECODE_BUCKETS};

pub use ffi::{
    destroy_boxed_handle, nv_image_cache_cancel, nv_image_cache_create, nv_image_cache_deliver,
    nv_image_cache_destroy, nv_image_cache_fail, nv_image_cache_lookup,
    nv_image_cache_lookup_retained, nv_image_cache_peek_retained, nv_image_cache_stats,
    nv_image_cache_trim,
};

/// Maximum time an in-flight decode entry stays coalesced before a subsequent `lookup()` may
/// retry it (30 s), preventing permanent wedging if a worker is dropped without calling `cancel`.
pub const IN_FLIGHT_TTL_MS: u32 = 30_000;

/// Lookup status returned by [`nv_image_cache_lookup`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, NvAbi)]
#[nativeview_abi(c_prefix = "NV_IMAGE_LOOKUP_")]
pub enum NvImageLookupStatus {
    /// No resident entry or in-flight decode exists; caller should start decoding and deliver or fail.
    Miss = 0,
    /// Resident entry found; `user_handle`, `width`, and `height` are populated.
    Hit = 1,
    /// Another request for the same `(url, bucket)` is currently in-flight.
    InFlight = 2,
    /// Previous decode failed and the per-URL retry backoff window has not elapsed yet.
    FailedBackoff = 3,
    /// Lookup arguments were null, empty, or non-finite.
    Invalid = 4,
}

/// Raw `u8` status code for [`NvImageLookupStatus::Miss`].
pub const NV_IMAGE_LOOKUP_MISS: u8 = NvImageLookupStatus::Miss as u8;
/// Raw `u8` status code for [`NvImageLookupStatus::Hit`].
pub const NV_IMAGE_LOOKUP_HIT: u8 = NvImageLookupStatus::Hit as u8;
/// Raw `u8` status code for [`NvImageLookupStatus::InFlight`].
pub const NV_IMAGE_LOOKUP_IN_FLIGHT: u8 = NvImageLookupStatus::InFlight as u8;
/// Raw `u8` status code for [`NvImageLookupStatus::FailedBackoff`].
pub const NV_IMAGE_LOOKUP_FAILED_BACKOFF: u8 = NvImageLookupStatus::FailedBackoff as u8;
/// Raw `u8` status code for [`NvImageLookupStatus::Invalid`].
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
    /// Raw [`NvImageLookupStatus`] discriminant (`NV_IMAGE_LOOKUP_*`).
    #[nativeview_abi(offset = 0)]
    pub status: u8,
    /// Explicit struct alignment padding (always `0`).
    #[nativeview_abi(offset = 1)]
    pub _pad0: u8,
    /// Selected quantized decode bucket in pixels (`0` = full natural resolution).
    #[nativeview_abi(offset = 2)]
    pub bucket: u16,
    /// Cache purge generation used to fence subsequent `deliver`/`fail`/`cancel` calls.
    #[nativeview_abi(offset = 4)]
    pub generation: u32,
    /// Decoded image width in pixels (`0` unless `status == NV_IMAGE_LOOKUP_HIT`).
    #[nativeview_abi(offset = 8)]
    pub width: u32,
    /// Decoded image height in pixels (`0` unless `status == NV_IMAGE_LOOKUP_HIT`).
    #[nativeview_abi(offset = 12)]
    pub height: u32,
    /// Opaque host image handle (`0` unless `status == NV_IMAGE_LOOKUP_HIT`).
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

/// Resident host images keyed by `(url, bucket)`, the purge generation, the per-URL failure
/// backoff, and the in-flight ledger of host-run decodes: the shared resource state machine,
/// driven by the host's `now_ms`.
type NvImageCacheInner = AsyncResourceState<u64, CachedHostImage, IdentityU64BuildHasher>;

/// The ABI's 32-bit view of a [`nativeview_resources::ResourceGeneration`] (wraps after 4 billion purges, which also
/// fences: a stale value never equals the current one within any realistic decode).
#[inline]
fn abi_generation(inner: &NvImageCacheInner) -> u32 {
    inner.generation().0 as u32
}

#[inline]
fn is_current(inner: &NvImageCacheInner, generation: u32) -> bool {
    abi_generation(inner) == generation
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
            inner: Mutex::new(AsyncResourceState::with_hasher(
                cap,
                bytes,
                cap.min(1024),
                DurationMs(FAILED_DECODE_RETRY_MS),
                IdentityU64BuildHasher,
            )),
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
            if !is_current(&inner, generation) {
                false
            } else {
                inner.end_load(&k);
                let cost = byte_cost.max(1);
                if cost > inner.lru().max_bytes() {
                    inner.record_failure(fail_k, now_ms);
                    false
                } else {
                    if let Some(prev) = inner.lru_mut().remove(&k)
                        && prev.user_handle != user_handle
                    {
                        evicted.push(prev.user_handle);
                    }
                    let (slot, _) = inner.lru_mut().insert_with_slot_and_second_chance_kv(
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
                        inner.clear_failure(&fail_k);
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

    /// Marks an in-flight decode for `(url, bucket)` as failed and enters per-URL retry backoff
    /// (fenced by `generation`).
    pub fn fail(&self, url: &[u8], bucket: u16, generation: u32, now_ms: u64) {
        if url.is_empty() {
            return;
        }
        let k = Self::key(url, bucket);
        let fail_k = nativeview_abi::xxh64(url, 0);
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if !is_current(&inner, generation) {
            return;
        }
        inner.end_load(&k);
        inner.record_failure(fail_k, now_ms);
    }

    /// Cancels an in-flight decode for `(url, bucket)` without recording failure backoff.
    pub fn cancel(&self, url: &[u8], bucket: u16, generation: u32) {
        if url.is_empty() {
            return;
        }
        let k = Self::key(url, bucket);
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if !is_current(&inner, generation) {
            return;
        }
        inner.end_load(&k);
    }

    /// Returns the live `(entry_count, total_bytes)` footprint of the cache.
    pub fn stats(&self) -> (usize, usize) {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        (inner.lru().len(), inner.lru().live_bytes())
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
        let generation = abi_generation(&inner);
        if let Some(entry) = inner.lru_mut().get_mut(&k)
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
        if inner.retry_at_ms(&fail_k, now_ms).is_some() {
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
        if !inner.begin_load(k, now_ms, DurationMs(IN_FLIGHT_TTL_MS)) {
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
        let generation = abi_generation(&inner);
        if let Some(entry) = inner.lru().peek(&k)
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

    /// Trims or purges cached host image handles in response to OS memory pressure `level`,
    /// invoking `evict_cb` outside the cache mutex for every evicted handle.
    pub fn trim(&self, level: MemoryPressureLevel) {
        let mut evicted = Vec::new();
        {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let mut on_evict = |_, _, old: CachedHostImage| evicted.push(old.user_handle);
            if level == MemoryPressureLevel::Critical {
                let _ = inner.purge(on_evict);
            } else {
                let target = level.trim_target_bytes(inner.lru().max_bytes());
                inner.lru_mut().trim_to_bytes_with_evict(target, &mut on_evict);
            }
        }
        self.notify_evicted(&evicted);
    }
}

impl Drop for NvImageCache {
    fn drop(&mut self) {
        let mut evicted = Vec::new();
        let inner = self.inner.get_mut().unwrap_or_else(PoisonError::into_inner);
        let _ = inner.purge(|_, _, old| evicted.push(old.user_handle));
        self.notify_evicted(&evicted);
    }
}
