//! X9 inbound C ABI (`nve_image_cache_*`) exposing the shared bounded LRU image cache policy
//! (lookup, bucket selection, in-flight coalescing with TTL + cancel, generation fencing,
//! failed-decode backoff, memory-pressure trim, and eviction callbacks) to C++ / Swift / Java /
//! Dart hosts with zero allocations on the hit path.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

use nve_abi::image::{FAILED_DECODE_RETRY_MS, IMAGE_DECODE_BUCKETS};
use nve_layout::image_place::quantize_decode_bucket;
use nve_store::lru::{IdentityU64BuildHasher, SlabLru};

use crate::image::{DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_CACHE_ENTRIES};
use crate::MemoryPressureLevel;

/// Maximum time an in-flight decode entry stays coalesced before a subsequent `lookup()` may
/// retry it (30 s), preventing permanent wedging if a worker is dropped without calling `cancel`.
pub const IN_FLIGHT_TTL_MS: u64 = 30_000;

/// Lookup status returned by [`nve_image_cache_lookup`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NveImageLookupStatus {
    Miss = 0,
    Hit = 1,
    InFlight = 2,
    FailedBackoff = 3,
    Invalid = 4,
}

pub const NVE_IMAGE_LOOKUP_MISS: u8 = NveImageLookupStatus::Miss as u8;
pub const NVE_IMAGE_LOOKUP_HIT: u8 = NveImageLookupStatus::Hit as u8;
pub const NVE_IMAGE_LOOKUP_IN_FLIGHT: u8 = NveImageLookupStatus::InFlight as u8;
pub const NVE_IMAGE_LOOKUP_FAILED_BACKOFF: u8 = NveImageLookupStatus::FailedBackoff as u8;
pub const NVE_IMAGE_LOOKUP_INVALID: u8 = NveImageLookupStatus::Invalid as u8;

/// Callback invoked outside the cache lock whenever a handle **stored** in the cache is evicted,
/// replaced, trimmed, or destroyed. `evict_ctx` must remain valid until `nve_image_cache_destroy`
/// returns, and `evict_cb` must not re-enter `nve_image_cache_destroy`.
pub type NveImageEvictCb = unsafe extern "C" fn(user_handle: usize, ctx: *mut c_void);

/// Callback invoked **while holding the cache `Mutex`** on a `HIT` in
/// [`nve_image_cache_lookup_retained`] / [`nve_image_cache_peek_retained`]. Must not re-enter any
/// `nve_image_cache_*` function, acquire outer locks that could deadlock with `evict_cb`, or unwind.
/// Skipped when `user_handle == 0`.
pub type NveImageRetainCb = unsafe extern "C" fn(user_handle: usize, ctx: *mut c_void);

/// Result of one [`nve_image_cache_lookup`] call.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NveImageLookupResult {
    pub status: u8,
    pub _pad0: u8,
    pub bucket: u16,
    pub generation: u32,
    pub width: u32,
    pub height: u32,
    pub user_handle: usize,
}

// Compile-time ABI layout locks ([INV:abi-repr-c-locks]).
const _: () = {
    assert!(offset_of!(NveImageLookupResult, status) == 0);
    assert!(offset_of!(NveImageLookupResult, bucket) == 2);
    assert!(offset_of!(NveImageLookupResult, generation) == 4);
    assert!(offset_of!(NveImageLookupResult, width) == 8);
    assert!(offset_of!(NveImageLookupResult, height) == 12);
    assert!(offset_of!(NveImageLookupResult, user_handle) == 16);
    assert!(size_of::<NveImageLookupResult>() == 16 + size_of::<usize>());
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

struct NveImageCacheInner {
    lru: SlabLru<u64, CachedHostImage, IdentityU64BuildHasher>,
    failed_until_ms: SlabLru<u64, u64, IdentityU64BuildHasher>,
    in_flight: HashMap<u64, InFlightEntry, IdentityU64BuildHasher>,
    generation: u32,
}

/// Thread-safe opaque handle to a host-facing image cache policy instance.
pub struct NveImageCache {
    inner: Mutex<NveImageCacheInner>,
    evict_cb: Option<NveImageEvictCb>,
    evict_ctx: usize,
}

// SAFETY: `evict_ctx` is an opaque host context pointer passed back only to `evict_cb`.
unsafe impl Send for NveImageCache {}
// SAFETY: all mutable state is guarded by `Mutex`.
unsafe impl Sync for NveImageCache {}

impl NveImageCache {
    /// Creates a new [`NveImageCache`].
    ///
    /// # Safety
    /// If `evict_cb` is `Some`, `evict_ctx` must remain valid until `self` is dropped and
    /// `evict_cb` must be thread-safe and non-reentrant with `drop`.
    pub unsafe fn new(
        max_entries: usize,
        max_bytes: usize,
        evict_cb: Option<NveImageEvictCb>,
        evict_ctx: *mut c_void,
    ) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(1024);
        Self {
            inner: Mutex::new(NveImageCacheInner {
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
        nve_abi::xxh64(url, u64::from(bucket))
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
    pub fn lookup(&self, url: &[u8], target_w: f32, target_h: f32, now_ms: u64) -> NveImageLookupResult {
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
        let fail_k = nve_abi::xxh64(url, 0);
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
        let fail_k = nve_abi::xxh64(url, 0);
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
        retain_cb: Option<NveImageRetainCb>,
        retain_ctx: *mut c_void,
    ) -> NveImageLookupResult {
        if url.is_empty() || !target_w.is_finite() || !target_h.is_finite() {
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_INVALID,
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
        let fail_k = nve_abi::xxh64(url, 0);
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
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_HIT,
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
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_FAILED_BACKOFF,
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
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_IN_FLIGHT,
                _pad0: 0,
                bucket,
                generation,
                width: 0,
                height: 0,
                user_handle: 0,
            };
        }
        inner.in_flight.insert(k, InFlightEntry { generation, started_ms: now_ms });
        NveImageLookupResult {
            status: NVE_IMAGE_LOOKUP_MISS,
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
        retain_cb: Option<NveImageRetainCb>,
        retain_ctx: *mut c_void,
    ) -> NveImageLookupResult {
        if url.is_empty() || !target_w.is_finite() || !target_h.is_finite() {
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_INVALID,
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
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_HIT,
                _pad0: 0,
                bucket,
                generation,
                width: entry.width,
                height: entry.height,
                user_handle: entry.user_handle,
            };
        }
        NveImageLookupResult {
            status: NVE_IMAGE_LOOKUP_MISS,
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

impl Drop for NveImageCache {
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

#[inline]
unsafe fn url_slice<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 || ptr.is_null() || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: caller guarantees `ptr..ptr + len` is readable and `0 < len <= isize::MAX`.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// Creates a new [`NveImageCache`]. `0` uses the generated `nve_abi::image` defaults.
///
/// # Safety
/// If `evict_cb` is `Some`, `evict_ctx` must remain valid until [`nve_image_cache_destroy`]
/// returns and `evict_cb` must be safe to call from any thread without re-entering destroy.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_create(
    max_entries: u32,
    max_bytes: usize,
    evict_cb: Option<NveImageEvictCb>,
    evict_ctx: *mut c_void,
) -> *mut NveImageCache {
    catch_unwind(AssertUnwindSafe(|| {
        let entries = if max_entries == 0 {
            DEFAULT_MAX_CACHE_ENTRIES
        } else {
            max_entries as usize
        };
        let bytes = if max_bytes == 0 {
            DEFAULT_MAX_CACHE_BYTES
        } else {
            max_bytes
        };
        // SAFETY: caller upholds `evict_cb` / `evict_ctx` safety contract.
        Box::into_raw(Box::new(unsafe { NveImageCache::new(entries, bytes, evict_cb, evict_ctx) }))
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Drops a `Box`-allocated opaque C handle inside `catch_unwind`, ignoring null pointers.
///
/// # Safety
/// `ptr` must be null or a pointer created by `Box::into_raw` not yet destroyed.
pub unsafe fn destroy_boxed_handle<T>(ptr: *mut T) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !ptr.is_null() {
            // SAFETY: caller transfers ownership of a live `Box::into_raw` allocation.
            drop(unsafe { Box::from_raw(ptr) });
        }
    }));
}

/// Destroys a cache created by [`nve_image_cache_create`], invoking `evict_cb` for every stored
/// entry. Must not be called re-entrantly from inside `evict_cb`.
///
/// # Safety
/// `cache` must be null or a pointer returned by [`nve_image_cache_create`] not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_destroy(cache: *mut NveImageCache) {
    // SAFETY: forwarded to `destroy_boxed_handle` with identical ownership preconditions.
    unsafe { destroy_boxed_handle(cache) };
}

/// Looks up `(url, target_w, target_h)` in `cache`, writing the result into `out`.
/// Returns [`NVE_IMAGE_LOOKUP_INVALID`] (and zeroes `*out`) on null/empty/invalid arguments.
///
/// # Safety
/// `cache` and `out` must be valid, non-null pointers; `url_ptr` must be valid for `url_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_lookup(
    cache: *mut NveImageCache,
    url_ptr: *const u8,
    url_len: usize,
    target_w: f32,
    target_h: f32,
    now_ms: u64,
    out: *mut NveImageLookupResult,
) -> u8 {
    let invalid = NveImageLookupResult {
        status: NVE_IMAGE_LOOKUP_INVALID,
        ..Default::default()
    };
    let res = catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() || out.is_null() {
            return invalid;
        }
        // SAFETY: validated inside `url_slice`.
        let Some(url) = (unsafe { url_slice(url_ptr, url_len) }) else {
            return invalid;
        };
        // SAFETY: `cache` is valid and `NveImageCache` is `Sync`.
        unsafe { &*cache }.lookup(url, target_w, target_h, now_ms)
    }))
    .unwrap_or(invalid);
    if !out.is_null() {
        // SAFETY: caller guarantees `out` is writable.
        unsafe { *out = res };
    }
    res.status
}

/// Delivers a decoded host image handle into `cache` (fenced by `generation`).
/// Returns `1` iff the cache took ownership of `user_handle`; returns `0` if rejected (caller
/// must release `user_handle`).
///
/// # Safety
/// `cache` must be valid; `url_ptr` must be valid for `url_len` bytes.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nve_image_cache_deliver(
    cache: *mut NveImageCache,
    url_ptr: *const u8,
    url_len: usize,
    bucket: u16,
    generation: u32,
    width: u32,
    height: u32,
    byte_cost: usize,
    user_handle: usize,
    now_ms: u64,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() {
            return 0;
        }
        // SAFETY: validated inside `url_slice`.
        let Some(url) = (unsafe { url_slice(url_ptr, url_len) }) else {
            return 0;
        };
        // SAFETY: `cache` is valid and `NveImageCache` is `Sync`.
        u8::from(unsafe { &*cache }.deliver(
            url,
            bucket,
            generation,
            width,
            height,
            byte_cost,
            user_handle,
            now_ms,
        ))
    }))
    .unwrap_or(0)
}

/// Records a decode failure with backoff (fenced by `generation`).
///
/// # Safety
/// `cache` must be valid; `url_ptr` must be valid for `url_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_fail(
    cache: *mut NveImageCache,
    url_ptr: *const u8,
    url_len: usize,
    bucket: u16,
    generation: u32,
    now_ms: u64,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() {
            return;
        }
        // SAFETY: validated inside `url_slice`.
        let Some(url) = (unsafe { url_slice(url_ptr, url_len) }) else {
            return;
        };
        // SAFETY: `cache` is valid and `NveImageCache` is `Sync`.
        unsafe { &*cache }.fail(url, bucket, generation, now_ms);
    }));
}

/// Cancels an in-flight decode without recording failure backoff (fenced by `generation`).
///
/// # Safety
/// `cache` must be valid; `url_ptr` must be valid for `url_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_cancel(
    cache: *mut NveImageCache,
    url_ptr: *const u8,
    url_len: usize,
    bucket: u16,
    generation: u32,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() {
            return;
        }
        // SAFETY: validated inside `url_slice`.
        let Some(url) = (unsafe { url_slice(url_ptr, url_len) }) else {
            return;
        };
        // SAFETY: `cache` is valid and `NveImageCache` is `Sync`.
        unsafe { &*cache }.cancel(url, bucket, generation);
    }));
}

/// Looks up `(url, target_w, target_h)` and, on `HIT`, invokes `retain_cb(user_handle, retain_ctx)`
/// while holding the cache mutex so concurrent evictions cannot release `user_handle` first.
///
/// # Safety
/// `cache` and `out` must be valid; `url_ptr` must be valid for `url_len` bytes; `retain_cb` must
/// not re-enter `cache`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nve_image_cache_lookup_retained(
    cache: *mut NveImageCache,
    url_ptr: *const u8,
    url_len: usize,
    target_w: f32,
    target_h: f32,
    now_ms: u64,
    retain_cb: Option<NveImageRetainCb>,
    retain_ctx: *mut c_void,
    out: *mut NveImageLookupResult,
) -> u8 {
    let invalid = NveImageLookupResult {
        status: NVE_IMAGE_LOOKUP_INVALID,
        ..Default::default()
    };
    let res = catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() || out.is_null() {
            return invalid;
        }
        // SAFETY: validated inside `url_slice`.
        let Some(url) = (unsafe { url_slice(url_ptr, url_len) }) else {
            return invalid;
        };
        // SAFETY: `cache` is valid, `NveImageCache` is `Sync`, and caller upholds `retain_cb` contract.
        unsafe { (&*cache).lookup_retained(url, target_w, target_h, now_ms, retain_cb, retain_ctx) }
    }))
    .unwrap_or(invalid);
    if !out.is_null() {
        // SAFETY: caller guarantees `out` is writable.
        unsafe { *out = res };
    }
    res.status
}

/// Read-only lookup: returns `HIT` (invoking `retain_cb` under the cache mutex) or `MISS` without
/// mutating `in_flight` or `failed_until_ms`.
///
/// # Safety
/// `cache` and `out` must be valid; `url_ptr` must be valid for `url_len` bytes; `retain_cb` must
/// not re-enter `cache`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nve_image_cache_peek_retained(
    cache: *mut NveImageCache,
    url_ptr: *const u8,
    url_len: usize,
    target_w: f32,
    target_h: f32,
    retain_cb: Option<NveImageRetainCb>,
    retain_ctx: *mut c_void,
    out: *mut NveImageLookupResult,
) -> u8 {
    let invalid = NveImageLookupResult {
        status: NVE_IMAGE_LOOKUP_INVALID,
        ..Default::default()
    };
    let res = catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() || out.is_null() {
            return invalid;
        }
        // SAFETY: validated inside `url_slice`.
        let Some(url) = (unsafe { url_slice(url_ptr, url_len) }) else {
            return invalid;
        };
        // SAFETY: `cache` is valid, `NveImageCache` is `Sync`, and caller upholds `retain_cb` contract.
        unsafe { (&*cache).peek_retained(url, target_w, target_h, retain_cb, retain_ctx) }
    }))
    .unwrap_or(invalid);
    if !out.is_null() {
        // SAFETY: caller guarantees `out` is writable.
        unsafe { *out = res };
    }
    res.status
}

/// Reads the live `(entries, total_bytes)` counts under the cache mutex. Returns `1` on success.
///
/// # Safety
/// `cache` must be valid; non-null `out_entries` / `out_bytes` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_stats(
    cache: *const NveImageCache,
    out_entries: *mut usize,
    out_bytes: *mut usize,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() {
            return 0;
        }
        // SAFETY: `cache` is valid and `NveImageCache` is `Sync`.
        let (entries, bytes) = unsafe { &*cache }.stats();
        if !out_entries.is_null() {
            // SAFETY: caller guarantees writable.
            unsafe { *out_entries = entries };
        }
        if !out_bytes.is_null() {
            // SAFETY: caller guarantees writable.
            unsafe { *out_bytes = bytes };
        }
        1
    }))
    .unwrap_or(0)
}

/// Trims `cache` on memory pressure (`MemoryPressureLevel`: `1` = Moderate, `2` = Background,
/// `3` = Critical). Unknown values are rejected (returns `0`).
///
/// # Safety
/// `cache` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_trim(cache: *mut NveImageCache, level: u8) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() {
            return 0;
        }
        let Some(lvl) = MemoryPressureLevel::try_from_u8(level) else {
            return 0;
        };
        // SAFETY: `cache` is valid and `NveImageCache` is `Sync`.
        unsafe { &*cache }.trim(lvl);
        1
    }))
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    unsafe extern "C" fn count_evict(_handle: usize, ctx: *mut c_void) {
        // SAFETY: `ctx` points to an `AtomicUsize` for the test's lifetime.
        let counter = unsafe { &*(ctx as *const AtomicUsize) };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    #[test]
    fn c_abi_lifecycle_max_entries_evict_cancel_ttl_and_ownership() {
        let evicted = AtomicUsize::new(0);
        // SAFETY: `evicted` outlives `cache`.
        let cache = unsafe {
            nve_image_cache_create(
                2,
                64 * 1024,
                Some(count_evict),
                std::ptr::from_ref(&evicted) as *mut c_void,
            )
        };
        assert!(!cache.is_null());
        // SAFETY: `cache` and URLs are valid.
        unsafe {
            // Invalid args return NVE_IMAGE_LOOKUP_INVALID and zero `*out`.
            let mut out = NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_HIT,
                _pad0: 7,
                bucket: 128,
                generation: 99,
                width: 10,
                height: 20,
                user_handle: 0xDEAD,
            };
            assert_eq!(
                nve_image_cache_lookup(cache, b"".as_ptr(), 0, 100.0, 100.0, 0, &mut out),
                NVE_IMAGE_LOOKUP_INVALID
            );
            assert_eq!(out.bucket, 0);
            assert_eq!(out.generation, 0);
            assert_eq!(out.user_handle, 0);
            assert_eq!(
                nve_image_cache_lookup(std::ptr::null_mut(), b"a".as_ptr(), 1, 100.0, 100.0, 0, &mut out),
                NVE_IMAGE_LOOKUP_INVALID
            );
            assert_eq!(
                nve_image_cache_lookup(cache, b"a".as_ptr(), 1, 100.0, 100.0, 0, std::ptr::null_mut()),
                NVE_IMAGE_LOOKUP_INVALID
            );
            assert_eq!(
                nve_image_cache_lookup(cache, b"a".as_ptr(), usize::MAX, 100.0, 100.0, 0, &mut out),
                NVE_IMAGE_LOOKUP_INVALID
            );

            // Miss -> InFlight -> TTL expiry -> Miss -> Cancel -> Miss again.
            let u1 = b"https://example.com/1.png";
            assert_eq!(
                nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 100, &mut out),
                NVE_IMAGE_LOOKUP_MISS
            );
            let gen1 = out.generation;
            let bucket = out.bucket;
            assert_eq!(
                nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 100, &mut out),
                NVE_IMAGE_LOOKUP_IN_FLIGHT
            );
            assert_eq!(
                nve_image_cache_lookup(
                    cache,
                    u1.as_ptr(),
                    u1.len(),
                    200.0,
                    200.0,
                    100 + IN_FLIGHT_TTL_MS,
                    &mut out,
                ),
                NVE_IMAGE_LOOKUP_MISS
            );
            nve_image_cache_cancel(cache, u1.as_ptr(), u1.len(), bucket, gen1);
            assert_eq!(
                nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 100, &mut out),
                NVE_IMAGE_LOOKUP_MISS
            );

            // Invalid bucket rejected without invoking evict_cb.
            assert_eq!(
                nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), 777, gen1, 64, 64, 1024, 55, 100),
                0
            );
            assert_eq!(evicted.load(Ordering::Relaxed), 0);

            // Fail records backoff until FAILED_DECODE_RETRY_MS elapses.
            nve_image_cache_fail(cache, u1.as_ptr(), u1.len(), bucket, gen1, 100);
            assert_eq!(
                nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 150, &mut out),
                NVE_IMAGE_LOOKUP_FAILED_BACKOFF
            );
            assert_eq!(
                nve_image_cache_lookup(
                    cache,
                    u1.as_ptr(),
                    u1.len(),
                    200.0,
                    200.0,
                    100 + u64::from(FAILED_DECODE_RETRY_MS),
                    &mut out,
                ),
                NVE_IMAGE_LOOKUP_MISS
            );

            // Oversized deliver returns 0, does NOT call evict_cb (caller owns it), and records backoff.
            assert_eq!(
                nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), bucket, gen1, 100, 100, 999_999, 99, 100),
                0
            );
            assert_eq!(evicted.load(Ordering::Relaxed), 0);
            assert_eq!(
                nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 200, &mut out),
                NVE_IMAGE_LOOKUP_FAILED_BACKOFF
            );

            // max_entries = 2: 3 deliveries must fire evict_cb once; HIT returns stored handle.
            let u2 = b"https://example.com/2.png";
            let u3 = b"https://example.com/3.png";
            assert_eq!(nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), bucket, gen1, 64, 64, 1024, 1, 300), 1);
            assert_eq!(nve_image_cache_deliver(cache, u2.as_ptr(), u2.len(), bucket, gen1, 64, 64, 1024, 2, 300), 1);
            assert_eq!(evicted.load(Ordering::Relaxed), 0);
            assert_eq!(
                nve_image_cache_lookup(cache, u2.as_ptr(), u2.len(), 200.0, 200.0, 300, &mut out),
                NVE_IMAGE_LOOKUP_HIT
            );
            assert_eq!(out.user_handle, 2);
            assert_eq!(nve_image_cache_deliver(cache, u3.as_ptr(), u3.len(), bucket, gen1, 64, 64, 1024, 3, 300), 1);
            assert_eq!(evicted.load(Ordering::Relaxed), 1, "max_entries eviction must invoke evict_cb");

            // Trim rejects unknown level; Critical purges and bumps generation (stale gen rejected).
            assert_eq!(nve_image_cache_trim(cache, 99), 0);
            assert_eq!(nve_image_cache_trim(cache, MemoryPressureLevel::Critical as u8), 1);
            assert_eq!(evicted.load(Ordering::Relaxed), 3);
            assert_eq!(
                nve_image_cache_deliver(cache, u1.as_ptr(), u1.len(), bucket, gen1, 64, 64, 1024, 10, 400),
                0
            );
            nve_image_cache_fail(cache, u1.as_ptr(), u1.len(), bucket, gen1, 400);
            nve_image_cache_cancel(cache, u1.as_ptr(), u1.len(), bucket, gen1);
            assert_eq!(
                nve_image_cache_lookup(cache, u1.as_ptr(), u1.len(), 200.0, 200.0, 400, &mut out),
                NVE_IMAGE_LOOKUP_MISS
            );
            assert_ne!(out.generation, gen1);

            // Destroy on empty cache does not double-evict.
            nve_image_cache_destroy(cache);
            assert_eq!(evicted.load(Ordering::Relaxed), 3);
        }
    }
}
