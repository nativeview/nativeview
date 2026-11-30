//! X9 inbound C ABI (`nve_image_cache_*`) exposing the shared bounded LRU image cache policy
//! (lookup, bucket selection, in-flight coalescing, generation fencing, failed-decode backoff,
//! memory-pressure trim, and eviction callbacks) to C++ / Swift / Java / Dart hosts with zero
//! allocations on the hit path.

use std::collections::HashSet;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

use nve_abi::image::{FAILED_DECODE_RETRY_MS, IMAGE_DECODE_BUCKETS};
use nve_layout::image_place::quantize_decode_bucket;
use nve_store::lru::{IdentityU64BuildHasher, SlabLru};

use crate::image::{DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_CACHE_ENTRIES};
use crate::MemoryPressureLevel;

/// Lookup status returned by [`nve_image_cache_lookup`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NveImageLookupStatus {
    Miss = 0,
    Hit = 1,
    InFlight = 2,
    FailedBackoff = 3,
}

pub const NVE_IMAGE_LOOKUP_MISS: u8 = NveImageLookupStatus::Miss as u8;
pub const NVE_IMAGE_LOOKUP_HIT: u8 = NveImageLookupStatus::Hit as u8;
pub const NVE_IMAGE_LOOKUP_IN_FLIGHT: u8 = NveImageLookupStatus::InFlight as u8;
pub const NVE_IMAGE_LOOKUP_FAILED_BACKOFF: u8 = NveImageLookupStatus::FailedBackoff as u8;

/// Callback invoked outside the cache lock whenever a cached host handle is evicted, replaced,
/// trimmed, or destroyed so native hosts can release `CGImageRef` / `QImage` / `GdkTexture` /
/// WIC / `Bitmap` without leaking.
pub type NveImageEvictCb = extern "C" fn(user_handle: usize, ctx: *mut c_void);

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

struct NveImageCacheInner {
    lru: SlabLru<u64, CachedHostImage, IdentityU64BuildHasher>,
    failed_until_ms: SlabLru<u64, u64, IdentityU64BuildHasher>,
    in_flight: HashSet<u64>,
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
    pub fn new(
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
                in_flight: HashSet::new(),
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
                    cb(h, ctx);
                }
            }
        }
    }

    /// Looks up `(url, target_w, target_h)`. Zero allocations on the hit path.
    #[inline]
    pub fn lookup(&self, url: &[u8], target_w: f32, target_h: f32, now_ms: u64) -> NveImageLookupResult {
        let max_edge = target_w.max(target_h).ceil().max(0.0) as u32;
        let bucket = quantize_decode_bucket(max_edge);
        let k = Self::key(url, bucket);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let generation = inner.generation;
        if let Some(entry) = inner.lru.get_mut(&k)
            && entry.url.as_ref() == url
        {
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
        let fail_k = nve_abi::xxh64(url, 0);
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
        if !inner.in_flight.insert(k) {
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

    /// Delivers a decoded host image handle into the cache (fenced by `generation`).
    /// Returns `false` if `generation` is stale, `bucket` is invalid, or `byte_cost` exceeds
    /// the cache's byte budget.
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
    ) -> bool {
        if !Self::is_valid_bucket(bucket) {
            return false;
        }
        let k = Self::key(url, bucket);
        let fail_k = nve_abi::xxh64(url, 0);
        let mut evicted = Vec::new();
        let inserted = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.in_flight.remove(&k);
            if generation != inner.generation {
                false
            } else {
                let cost = byte_cost.max(1);
                if cost > inner.lru.max_bytes() {
                    false
                } else {
                    if let Some(prev) = inner.lru.remove(&k) {
                        evicted.push(prev.user_handle);
                    }
                    let target = inner.lru.max_bytes().saturating_sub(cost);
                    inner.lru.trim_to_bytes_with_evict(target, |_, _, old| {
                        evicted.push(old.user_handle);
                    });
                    let (slot, _) = inner.lru.insert_with_slot(
                        k,
                        CachedHostImage {
                            url: url.into(),
                            width,
                            height,
                            user_handle,
                        },
                        cost,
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
        if !inserted && user_handle != 0 {
            self.notify_evicted(&[user_handle]);
        }
        inserted
    }

    pub fn fail(&self, url: &[u8], bucket: u16, generation: u32, now_ms: u64) {
        let k = Self::key(url, bucket);
        let fail_k = nve_abi::xxh64(url, 0);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.in_flight.remove(&k);
        if generation != inner.generation {
            return;
        }
        let until = now_ms.saturating_add(u64::from(FAILED_DECODE_RETRY_MS));
        let _ = inner.failed_until_ms.insert(fail_k, until, 16);
    }

    pub fn trim(&self, level: MemoryPressureLevel) {
        let mut evicted = Vec::new();
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            match level {
                MemoryPressureLevel::Moderate => {
                    let target = inner.lru.max_bytes() / 2;
                    inner.lru.trim_to_bytes_with_evict(target, |_, _, old| {
                        evicted.push(old.user_handle);
                    });
                }
                MemoryPressureLevel::Background => {
                    let target = inner.lru.max_bytes() / 4;
                    inner.lru.trim_to_bytes_with_evict(target, |_, _, old| {
                        evicted.push(old.user_handle);
                    });
                }
                MemoryPressureLevel::Critical => {
                    inner.lru.trim_to_bytes_with_evict(0, |_, _, old| {
                        evicted.push(old.user_handle);
                    });
                    inner.lru.clear();
                    inner.failed_until_ms.clear();
                    inner.in_flight.clear();
                    inner.generation = inner.generation.wrapping_add(1).max(1);
                }
            }
        }
        self.notify_evicted(&evicted);
    }
}

impl Drop for NveImageCache {
    fn drop(&mut self) {
        let mut evicted = Vec::new();
        if let Ok(mut inner) = self.inner.lock() {
            inner.lru.trim_to_bytes_with_evict(0, |_, _, old| {
                evicted.push(old.user_handle);
            });
            inner.lru.clear();
        }
        self.notify_evicted(&evicted);
    }
}

#[inline]
unsafe fn url_slice<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: caller guarantees `ptr..ptr + len` is readable and `len <= isize::MAX`.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// Creates a new [`NveImageCache`]. `0` uses the generated `nve_abi::image` defaults.
#[unsafe(no_mangle)]
pub extern "C" fn nve_image_cache_create(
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
        Box::into_raw(Box::new(NveImageCache::new(entries, bytes, evict_cb, evict_ctx)))
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Destroys a cache created by [`nve_image_cache_create`], invoking `evict_cb` for every entry.
///
/// # Safety
/// `cache` must be null or a pointer returned by [`nve_image_cache_create`] not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_destroy(cache: *mut NveImageCache) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !cache.is_null() {
            // SAFETY: owned by the caller since `nve_image_cache_create`.
            drop(unsafe { Box::from_raw(cache) });
        }
    }));
}

/// Looks up `(url, target_w, target_h)` in `cache`, writing the result into `out`.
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
    catch_unwind(AssertUnwindSafe(|| {
        if cache.is_null() || out.is_null() {
            return NVE_IMAGE_LOOKUP_MISS;
        }
        // SAFETY: validated inside `url_slice`.
        let Some(url) = (unsafe { url_slice(url_ptr, url_len) }) else {
            return NVE_IMAGE_LOOKUP_MISS;
        };
        // SAFETY: `cache` is valid and `NveImageCache` is `Sync`.
        let res = unsafe { &*cache }.lookup(url, target_w, target_h, now_ms);
        // SAFETY: caller guarantees `out` is writable.
        unsafe { *out = res };
        res.status
    }))
    .unwrap_or(NVE_IMAGE_LOOKUP_MISS)
}

/// Delivers a decoded host image handle into `cache` (fenced by `generation`).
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

    extern "C" fn count_evict(_handle: usize, ctx: *mut c_void) {
        // SAFETY: `ctx` points to an `AtomicUsize` for the test's lifetime.
        let counter = unsafe { &*(ctx as *const AtomicUsize) };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    #[test]
    fn c_abi_lifecycle_in_flight_backoff_trim_and_eviction() {
        let evicted = AtomicUsize::new(0);
        let cache = nve_image_cache_create(
            8,
            4096,
            Some(count_evict),
            std::ptr::from_ref(&evicted) as *mut c_void,
        );
        assert!(!cache.is_null());
        let url = b"https://example.com/a.png";
        let mut out = NveImageLookupResult::default();
        // SAFETY: `cache` and `url` are valid.
        unsafe {
            // Miss -> InFlight -> Deliver -> Hit.
            assert_eq!(
                nve_image_cache_lookup(cache, url.as_ptr(), url.len(), 200.0, 200.0, 100, &mut out),
                NVE_IMAGE_LOOKUP_MISS
            );
            let gen1 = out.generation;
            let bucket = out.bucket;
            assert_eq!(
                nve_image_cache_lookup(cache, url.as_ptr(), url.len(), 200.0, 200.0, 100, &mut out),
                NVE_IMAGE_LOOKUP_IN_FLIGHT
            );
            // Oversized entry is rejected (returns 0) and evicted immediately.
            assert_eq!(
                nve_image_cache_deliver(cache, url.as_ptr(), url.len(), bucket, gen1, 100, 100, 99_999, 77),
                0
            );
            assert_eq!(evicted.load(Ordering::Relaxed), 1);
            // Invalid bucket is rejected.
            assert_eq!(
                nve_image_cache_deliver(cache, url.as_ptr(), url.len(), 123, gen1, 100, 100, 1024, 88),
                0
            );
            // Valid deliver succeeds.
            assert_eq!(
                nve_image_cache_deliver(cache, url.as_ptr(), url.len(), bucket, gen1, 100, 100, 1024, 11),
                1
            );
            assert_eq!(
                nve_image_cache_lookup(cache, url.as_ptr(), url.len(), 200.0, 200.0, 100, &mut out),
                NVE_IMAGE_LOOKUP_HIT
            );
            assert_eq!(out.user_handle, 11);

            // Fail + backoff on another URL.
            let url2 = b"https://example.com/b.png";
            assert_eq!(
                nve_image_cache_lookup(cache, url2.as_ptr(), url2.len(), 200.0, 200.0, 100, &mut out),
                NVE_IMAGE_LOOKUP_MISS
            );
            nve_image_cache_fail(cache, url2.as_ptr(), url2.len(), out.bucket, gen1, 100);
            assert_eq!(
                nve_image_cache_lookup(cache, url2.as_ptr(), url2.len(), 200.0, 200.0, 200, &mut out),
                NVE_IMAGE_LOOKUP_FAILED_BACKOFF
            );

            // Unknown trim level rejected; Critical (3) evicts all & bumps generation.
            assert_eq!(nve_image_cache_trim(cache, 0), 0);
            assert_eq!(nve_image_cache_trim(cache, MemoryPressureLevel::Critical as u8), 1);
            assert_eq!(evicted.load(Ordering::Relaxed), 2);
            // Stale generation deliver is rejected and evicted.
            assert_eq!(
                nve_image_cache_deliver(cache, url.as_ptr(), url.len(), bucket, gen1, 100, 100, 1024, 22),
                0
            );
            assert_eq!(evicted.load(Ordering::Relaxed), 3);

            // Null & huge len guards.
            assert_eq!(
                nve_image_cache_lookup(std::ptr::null_mut(), url.as_ptr(), url.len(), 10.0, 10.0, 0, &mut out),
                NVE_IMAGE_LOOKUP_MISS
            );
            assert_eq!(
                nve_image_cache_lookup(cache, url.as_ptr(), usize::MAX, 10.0, 10.0, 0, &mut out),
                NVE_IMAGE_LOOKUP_MISS
            );

            nve_image_cache_destroy(cache);
        }
    }
}
