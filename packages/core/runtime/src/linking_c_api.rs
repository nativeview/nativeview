//! X9 inbound C ABI (`nve_linking_queue_*`) for the process-lifetime incoming deep-link queue.
//!
//! Single Rust implementation of the RFC 3986 URL validation and bounded per-surface FIFO queue
//! (`MAX_PENDING_URLS = 16`, `MAX_URL_BYTES = 8192`), exported by `libnve_runtime` so C++,
//! Apple/Swift, Android/JNI, and Flutter/Dart hosts share one thread-safe queue with zero
//! hand-copied state machines.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

/// Maximum number of queued deep links; a full queue evicts its oldest entry.
pub const NVE_LINKING_MAX_PENDING_URLS: usize = 16;
/// Maximum accepted URL length in UTF-8 bytes (after trimming ASCII whitespace).
pub const NVE_LINKING_MAX_URL_BYTES: usize = 8 * 1024;
/// Target surface id addressing every surface.
pub const NVE_LINKING_BROADCAST_SURFACE: u32 = 0;

#[inline]
const fn is_trim_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0C | b'\r')
}

/// Validates `raw` per the deep-link contract, returning the trimmed byte range `(start, len)`.
#[inline]
pub fn validate_url_range(raw: &[u8]) -> Option<(usize, usize)> {
    let start = raw.iter().position(|&b| !is_trim_byte(b)).unwrap_or(raw.len());
    let end = raw.iter().rposition(|&b| !is_trim_byte(b)).map_or(start, |i| i + 1);
    let url = &raw[start..end];
    if url.is_empty() || url.len() > NVE_LINKING_MAX_URL_BYTES {
        return None;
    }
    if std::str::from_utf8(url).is_err() {
        return None;
    }
    if url.iter().any(|&b| b <= 0x20 || b == 0x7F) {
        return None;
    }
    let colon = url.iter().position(|&b| b == b':')?;
    let scheme = &url[..colon];
    let target = &url[colon + 1..];
    let scheme_ok = scheme.first().is_some_and(u8::is_ascii_alphabetic)
        && scheme[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    if !scheme_ok || target.is_empty() {
        return None;
    }
    Some((start, url.len()))
}

struct Entry {
    target: u32,
    url: Vec<u8>,
}

/// Thread-safe opaque handle to a bounded incoming deep-link FIFO queue.
pub struct NveLinkingQueue {
    entries: Mutex<VecDeque<Entry>>,
}

impl NveLinkingQueue {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(NVE_LINKING_MAX_PENDING_URLS)),
        }
    }

    pub fn enqueue(&self, target: u32, raw: &[u8], is_launch: bool) -> bool {
        let Some((start, len)) = validate_url_range(raw) else {
            return false;
        };
        let trimmed = &raw[start..start + len];
        let mut q = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if is_launch && q.iter().any(|e| e.target == target && e.url.as_slice() == trimmed) {
            return true;
        }
        if q.len() >= NVE_LINKING_MAX_PENDING_URLS {
            q.pop_front();
        }
        q.push_back(Entry {
            target,
            url: trimmed.to_vec(),
        });
        true
    }

    pub fn take(&self, surface_id: u32) -> Option<Vec<u8>> {
        let mut q = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let idx = q
            .iter()
            .position(|e| e.target == NVE_LINKING_BROADCAST_SURFACE || e.target == surface_id)?;
        q.remove(idx).map(|e| e.url)
    }

    pub fn discard_surface(&self, surface_id: u32) {
        if surface_id == NVE_LINKING_BROADCAST_SURFACE {
            return;
        }
        let mut q = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        q.retain(|e| e.target != surface_id);
    }

    pub fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        let mut q = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        q.clear();
    }
}

impl Default for NveLinkingQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
unsafe fn byte_slice<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: caller guarantees `ptr..ptr + len` is readable and `len <= isize::MAX`.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

#[unsafe(no_mangle)]
pub extern "C" fn nve_linking_queue_create() -> *mut NveLinkingQueue {
    catch_unwind(AssertUnwindSafe(|| Box::into_raw(Box::new(NveLinkingQueue::new()))))
        .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `queue` must be null or a pointer returned by [`nve_linking_queue_create`] not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_linking_queue_destroy(queue: *mut NveLinkingQueue) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !queue.is_null() {
            // SAFETY: owned by caller since `nve_linking_queue_create`.
            drop(unsafe { Box::from_raw(queue) });
        }
    }));
}

/// # Safety
/// `queue` must be valid; `url_ptr` must be valid for `url_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_linking_queue_enqueue(
    queue: *mut NveLinkingQueue,
    target_surface_id: u32,
    url_ptr: *const u8,
    url_len: usize,
    is_launch: u8,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if queue.is_null() {
            return 0;
        }
        // SAFETY: validated inside `byte_slice`.
        let Some(raw) = (unsafe { byte_slice(url_ptr, url_len) }) else {
            return 0;
        };
        // SAFETY: `queue` is valid and `NveLinkingQueue` is `Sync`.
        u8::from(unsafe { &*queue }.enqueue(target_surface_id, raw, is_launch != 0))
    }))
    .unwrap_or(0)
}

/// Pops the oldest URL for `surface_id` (or broadcast) into `out_buf[..out_cap]`, writing its byte
/// length to `*out_len`.
///
/// - Returns `1` on pop (`*out_len <= out_cap`).
/// - Returns `0` with `*out_len == 0` when empty or on invalid arguments.
/// - Returns `0` with `*out_len > out_cap` when `out_cap` is too small (the entry stays queued).
///
/// # Safety
/// `queue`, `out_buf` (for `out_cap` bytes), and `out_len` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_linking_queue_take(
    queue: *mut NveLinkingQueue,
    surface_id: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if !out_len.is_null() {
            // SAFETY: caller guarantees `out_len` is writable.
            unsafe { *out_len = 0 };
        }
        if queue.is_null() || out_buf.is_null() || out_len.is_null() {
            return 0;
        }
        // SAFETY: `queue` is valid and `NveLinkingQueue` is `Sync`.
        let mut q = unsafe { &*queue }.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(idx) = q
            .iter()
            .position(|e| e.target == NVE_LINKING_BROADCAST_SURFACE || e.target == surface_id)
        else {
            return 0;
        };
        let need = q[idx].url.len();
        if need > out_cap {
            // SAFETY: caller guarantees `out_len` is writable.
            unsafe { *out_len = need };
            return 0;
        }
        let Some(entry) = q.remove(idx) else {
            return 0;
        };
        // SAFETY: `out_buf` is valid for `out_cap >= need` bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(entry.url.as_ptr(), out_buf, need);
            *out_len = need;
        }
        1
    }))
    .unwrap_or(0)
}

/// # Safety
/// `queue` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_linking_queue_discard_surface(
    queue: *mut NveLinkingQueue,
    surface_id: u32,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !queue.is_null() {
            // SAFETY: `queue` is valid and `NveLinkingQueue` is `Sync`.
            unsafe { &*queue }.discard_surface(surface_id);
        }
    }));
}

/// # Safety
/// `queue` must be valid.
/// Returns the number of queued entries (`0` if `queue` is null).
///
/// # Safety
/// `queue` must be null or a valid pointer returned by [`nve_linking_queue_create`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_linking_queue_len(queue: *const NveLinkingQueue) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        if queue.is_null() {
            return 0;
        }
        // SAFETY: `queue` is valid and `NveLinkingQueue` is `Sync`.
        unsafe { &*queue }.len()
    }))
    .unwrap_or(0)
}

/// Clears all queued entries (no-op if `queue` is null).
///
/// # Safety
/// `queue` must be null or a valid pointer returned by [`nve_linking_queue_create`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_linking_queue_clear(queue: *mut NveLinkingQueue) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !queue.is_null() {
            // SAFETY: `queue` is valid and `NveLinkingQueue` is `Sync`.
            unsafe { &*queue }.clear();
        }
    }));
}

/// Validates `url_ptr[..url_len]` per the deep-link contract; on success writes trimmed
/// `(start, len)` to `*out_start` / `*out_len` and returns `1`, else `0`.
///
/// # Safety
/// `url_ptr` must be valid for `url_len` bytes; non-null `out_start`/`out_len` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_linking_validate_url(
    url_ptr: *const u8,
    url_len: usize,
    out_start: *mut usize,
    out_len: *mut usize,
) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: validated inside `byte_slice`.
        let Some(raw) = (unsafe { byte_slice(url_ptr, url_len) }) else {
            return 0;
        };
        let Some((start, len)) = validate_url_range(raw) else {
            return 0;
        };
        if !out_start.is_null() {
            // SAFETY: caller guarantees writable.
            unsafe { *out_start = start };
        }
        if !out_len.is_null() {
            // SAFETY: caller guarantees writable.
            unsafe { *out_len = len };
        }
        1
    }))
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use super::*;

    #[test]
    fn c_abi_concurrent_producers_and_surface_routing() {
        let q = Arc::new(NveLinkingQueue::new());
        let mut handles = Vec::new();
        for t in 0..4u32 {
            let q = Arc::clone(&q);
            handles.push(thread::spawn(move || {
                for i in 0..32u32 {
                    let u = format!("  myapp://item/{t}/{i}  ");
                    assert!(q.enqueue(t + 1, u.as_bytes(), false));
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        // Bounded to NVE_LINKING_MAX_PENDING_URLS (16) entries total.
        let mut popped = 0usize;
        for s in 1..=4u32 {
            while q.take(s).is_some() {
                popped += 1;
            }
        }
        assert_eq!(popped, NVE_LINKING_MAX_PENDING_URLS);

        // Launch dedup + invalid rejection.
        assert!(!q.enqueue(0, b"   ", false));
        assert!(!q.enqueue(0, b"no-scheme", false));
        assert!(q.enqueue(0, b"myapp://open", true));
        assert!(q.enqueue(0, b"myapp://open", true));
        assert_eq!(q.take(7).as_deref(), Some(b"myapp://open".as_slice()));
        assert_eq!(q.take(7), None);
    }

    #[test]
    fn c_abi_extern_entrypoints_capacity_nulls_and_validate() {
        let q = nve_linking_queue_create();
        assert!(!q.is_null());
        // SAFETY: `q` is valid until `nve_linking_queue_destroy`.
        unsafe {
            assert_eq!(nve_linking_queue_len(std::ptr::null()), 0);
            assert_eq!(nve_linking_queue_enqueue(std::ptr::null_mut(), 0, b"a:b".as_ptr(), 3, 0), 0);
            assert_eq!(nve_linking_queue_enqueue(q, 0, b"a:b".as_ptr(), usize::MAX, 0), 0);

            let url = b"  myapp://deep/path  ";
            let mut start = 99usize;
            let mut len = 99usize;
            assert_eq!(nve_linking_validate_url(url.as_ptr(), url.len(), &mut start, &mut len), 1);
            assert_eq!(&url[start..start + len], b"myapp://deep/path");
            assert_eq!(nve_linking_validate_url(b"bad".as_ptr(), 3, &mut start, &mut len), 0);

            assert_eq!(nve_linking_queue_enqueue(q, 5, url.as_ptr(), url.len(), 0), 1);
            assert_eq!(nve_linking_queue_len(q), 1);

            // Buffer too small: returns 0, writes required len, leaves entry queued.
            let mut small = [0u8; 4];
            let mut out_len = 0usize;
            assert_eq!(nve_linking_queue_take(q, 5, small.as_mut_ptr(), small.len(), &mut out_len), 0);
            assert_eq!(out_len, b"myapp://deep/path".len());
            assert_eq!(nve_linking_queue_len(q), 1);

            // Sufficient buffer: pops cleanly.
            let mut full = [0u8; 64];
            assert_eq!(nve_linking_queue_take(q, 5, full.as_mut_ptr(), full.len(), &mut out_len), 1);
            assert_eq!(&full[..out_len], b"myapp://deep/path");
            assert_eq!(nve_linking_queue_len(q), 0);

            // Empty take zeroes out_len.
            out_len = 77;
            assert_eq!(nve_linking_queue_take(q, 5, full.as_mut_ptr(), full.len(), &mut out_len), 0);
            assert_eq!(out_len, 0);

            // discard_surface & clear.
            assert_eq!(nve_linking_queue_enqueue(q, 2, b"app://s2".as_ptr(), 8, 0), 1);
            assert_eq!(nve_linking_queue_enqueue(q, 0, b"app://all".as_ptr(), 9, 0), 1);
            nve_linking_queue_discard_surface(q, 2);
            assert_eq!(nve_linking_queue_len(q), 1);
            nve_linking_queue_clear(q);
            assert_eq!(nve_linking_queue_len(q), 0);

            nve_linking_queue_destroy(q);
            nve_linking_queue_destroy(std::ptr::null_mut());
        }
    }
}
