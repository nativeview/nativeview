//! `extern "C"` FFI entrypoints for [`NveImageCache`].
//!
//! `#[unsafe(no_mangle)]` is enabled via the `c-api` feature so `nve-image` can coexist cleanly
//! with `nve-resources` in workspace builds until `nve-resources` drops its copy in M6-1f.

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

use nve_resources::MemoryPressureLevel;

use crate::cache::{DEFAULT_MAX_CACHE_BYTES, DEFAULT_MAX_CACHE_ENTRIES};

use super::{
    NveImageCache, NveImageEvictCb, NveImageLookupResult, NveImageRetainCb,
    NVE_IMAGE_LOOKUP_INVALID,
};

#[inline]
unsafe fn url_slice<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 || ptr.is_null() || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: caller guarantees `ptr..ptr + len` is readable and `0 < len <= isize::MAX`.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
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

/// Creates a new [`NveImageCache`]. `0` uses the default cache limits.
///
/// # Safety
/// If `evict_cb` is `Some`, `evict_ctx` must remain valid until [`nve_image_cache_destroy`]
/// returns and `evict_cb` must be safe to call from any thread without re-entering destroy.
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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

/// Destroys a cache created by [`nve_image_cache_create`], invoking `evict_cb` for every stored
/// entry. Must not be called re-entrantly from inside `evict_cb`.
///
/// # Safety
/// `cache` must be null or a pointer returned by [`nve_image_cache_create`] not yet destroyed.
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
pub unsafe extern "C" fn nve_image_cache_destroy(cache: *mut NveImageCache) {
    // SAFETY: forwarded to `destroy_boxed_handle` with identical ownership preconditions.
    unsafe { destroy_boxed_handle(cache) };
}

/// Looks up `(url, target_w, target_h)` in `cache`, writing the result into `out`.
/// Returns [`NVE_IMAGE_LOOKUP_INVALID`] (and zeroes `*out`) on null/empty/invalid arguments.
///
/// # Safety
/// `cache` and `out` must be valid, non-null pointers; `url_ptr` must be valid for `url_len` bytes.
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
#[cfg_attr(feature = "c-api", unsafe(no_mangle))]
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
