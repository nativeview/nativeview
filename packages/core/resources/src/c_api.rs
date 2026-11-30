//! X9 inbound C ABI (`nve_image_cache_*`) exposing the shared bounded LRU image cache policy
//! (lookup, bucket selection, generation fencing, failed-decode backoff, memory-pressure trim) to
//! C++ / Swift / Java / Dart hosts with zero allocations on the hit path.

use crate::image::{DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_CACHE_ENTRIES, FAILED_DECODE_RETRY_MS};
use nve_layout::image_place::quantize_decode_bucket;
use nve_store::lru::{IdentityU64BuildHasher, SlabLru};

use crate::MemoryPressureLevel;

/// Lookup status returned by [`nve_image_cache_lookup`].
pub const NVE_IMAGE_LOOKUP_MISS: u8 = 0;
pub const NVE_IMAGE_LOOKUP_HIT: u8 = 1;
pub const NVE_IMAGE_LOOKUP_IN_FLIGHT: u8 = 2;
pub const NVE_IMAGE_LOOKUP_FAILED_BACKOFF: u8 = 3;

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

#[derive(Debug, Clone, Copy)]
struct CachedHostImage {
    width: u32,
    height: u32,
    user_handle: usize,
}

/// Opaque handle to a host-facing image cache policy instance.
pub struct NveImageCache {
    lru: SlabLru<u64, CachedHostImage, IdentityU64BuildHasher>,
    failed_until_ms: SlabLru<u64, u64, IdentityU64BuildHasher>,
    generation: u32,
}

impl NveImageCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(1);
        let bytes = max_bytes.max(1024);
        Self {
            lru: SlabLru::with_initial_capacity_and_hasher(cap, bytes, cap.min(1024), IdentityU64BuildHasher),
            failed_until_ms: SlabLru::with_initial_capacity_and_hasher(
                cap.min(512),
                cap.min(512) * 16,
                cap.min(512),
                IdentityU64BuildHasher,
            ),
            generation: 1,
        }
    }

    #[inline]
    fn key(url: &[u8], bucket: u16) -> u64 {
        nve_abi::xxh64(url, u64::from(bucket))
    }

    #[inline]
    pub fn lookup(&mut self, url: &[u8], target_w: f32, target_h: f32, now_ms: u64) -> NveImageLookupResult {
        let max_edge = target_w.max(target_h).ceil().max(0.0) as u32;
        let bucket = quantize_decode_bucket(max_edge);
        let k = Self::key(url, bucket);
        if let Some(entry) = self.lru.get_mut(&k).copied() {
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_HIT,
                _pad0: 0,
                bucket,
                generation: self.generation,
                width: entry.width,
                height: entry.height,
                user_handle: entry.user_handle,
            };
        }
        let fail_k = nve_abi::xxh64(url, 0);
        if let Some(until) = self.failed_until_ms.get_mut(&fail_k)
            && now_ms < *until
        {
            return NveImageLookupResult {
                status: NVE_IMAGE_LOOKUP_FAILED_BACKOFF,
                _pad0: 0,
                bucket,
                generation: self.generation,
                width: 0,
                height: 0,
                user_handle: 0,
            };
        }
        NveImageLookupResult {
            status: NVE_IMAGE_LOOKUP_MISS,
            _pad0: 0,
            bucket,
            generation: self.generation,
            width: 0,
            height: 0,
            user_handle: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn deliver(
        &mut self,
        url: &[u8],
        bucket: u16,
        generation: u32,
        width: u32,
        height: u32,
        byte_cost: usize,
        user_handle: usize,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        let k = Self::key(url, bucket);
        let _ = self.lru.insert(k, CachedHostImage { width, height, user_handle }, byte_cost.max(1));
        true
    }

    pub fn fail(&mut self, url: &[u8], generation: u32, now_ms: u64) {
        if generation != self.generation {
            return;
        }
        let fail_k = nve_abi::xxh64(url, 0);
        let until = now_ms.saturating_add(u64::from(FAILED_DECODE_RETRY_MS));
        let _ = self.failed_until_ms.insert(fail_k, until, 16);
    }

    pub fn trim(&mut self, level: MemoryPressureLevel) {
        match level {
            MemoryPressureLevel::Moderate | MemoryPressureLevel::Background => {
                let target = self.lru.live_bytes() / 2;
                self.lru.trim_to_bytes(target);
            }
            MemoryPressureLevel::Critical => {
                self.lru.clear();
                self.generation = self.generation.wrapping_add(1).max(1);
            }
        }
    }
}

/// Creates a new [`NveImageCache`]. `0` uses the generated `nve_abi::image` defaults.
#[unsafe(no_mangle)]
pub extern "C" fn nve_image_cache_create(max_entries: u32, max_bytes: usize) -> *mut NveImageCache {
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
    Box::into_raw(Box::new(NveImageCache::new(entries, bytes)))
}

/// Destroys a cache created by [`nve_image_cache_create`].
///
/// # Safety
/// `cache` must be null or a pointer returned by [`nve_image_cache_create`] not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_destroy(cache: *mut NveImageCache) {
    if !cache.is_null() {
        // SAFETY: owned by the caller since `nve_image_cache_create`.
        drop(unsafe { Box::from_raw(cache) });
    }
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
    if cache.is_null() || out.is_null() || (url_len > 0 && url_ptr.is_null()) {
        return NVE_IMAGE_LOOKUP_MISS;
    }
    let url = if url_len == 0 {
        &[]
    } else {
        // SAFETY: caller guarantees `url_ptr..url_ptr + url_len` is readable.
        unsafe { std::slice::from_raw_parts(url_ptr, url_len) }
    };
    // SAFETY: caller guarantees exclusive access to `cache` on the owner thread.
    let res = unsafe { &mut *cache }.lookup(url, target_w, target_h, now_ms);
    // SAFETY: caller guarantees `out` is writable.
    unsafe { *out = res };
    res.status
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
    if cache.is_null() || (url_len > 0 && url_ptr.is_null()) {
        return 0;
    }
    let url = if url_len == 0 {
        &[]
    } else {
        // SAFETY: caller guarantees `url_ptr..url_ptr + url_len` is readable.
        unsafe { std::slice::from_raw_parts(url_ptr, url_len) }
    };
    // SAFETY: caller guarantees exclusive access to `cache` on the owner thread.
    let ok = unsafe { &mut *cache }.deliver(url, bucket, generation, width, height, byte_cost, user_handle);
    u8::from(ok)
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
    generation: u32,
    now_ms: u64,
) {
    if cache.is_null() || (url_len > 0 && url_ptr.is_null()) {
        return;
    }
    let url = if url_len == 0 {
        &[]
    } else {
        // SAFETY: caller guarantees `url_ptr..url_ptr + url_len` is readable.
        unsafe { std::slice::from_raw_parts(url_ptr, url_len) }
    };
    // SAFETY: caller guarantees exclusive access to `cache` on the owner thread.
    unsafe { &mut *cache }.fail(url, generation, now_ms);
}

/// Trims `cache` on memory pressure (`0` = Moderate, `1` = Critical).
///
/// # Safety
/// `cache` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_image_cache_trim(cache: *mut NveImageCache, level: u8) {
    if cache.is_null() {
        return;
    }
    let lvl = if level == 0 {
        MemoryPressureLevel::Moderate
    } else {
        MemoryPressureLevel::Critical
    };
    // SAFETY: caller guarantees exclusive access to `cache` on the owner thread.
    unsafe { &mut *cache }.trim(lvl);
}
