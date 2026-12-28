//! Thread-safety, monotonic revision-buffer, bounded-collection, and ASCII suffix helpers shared
//! across runtime, DevTools recorders, and CLI modules.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::{JoinHandle, LocalKey};

/// Acquires `mutex`, recovering inner state if a prior holder panicked.
#[inline]
pub fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Locks `slot` (recovering from poison) and invokes `f` if a value is currently bound.
#[inline]
pub fn with_locked_option<T>(slot: &Mutex<Option<T>>, f: impl FnOnce(&T)) {
    if let Some(v) = lock_unpoison(slot).as_ref() {
        f(v);
    }
}

/// Returns current UNIX wall-clock milliseconds (`0` on `wasm32` where `SystemTime` is absent).
#[inline]
pub fn now_epoch_ms() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}

/// Returns current UNIX wall-clock seconds (`0` on `wasm32`).
#[inline]
pub fn now_epoch_secs() -> u64 {
    now_epoch_ms() / 1000
}

/// Saturating elapsed milliseconds since `started` as `u32`.
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn elapsed_ms_u32(started: std::time::Instant) -> u32 {
    u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX)
}

/// Drops `tx` to signal EOF and joins `handle` cleanly (for background persistence writers).
#[inline]
pub fn shutdown_writer_thread<T>(tx: &mut Option<mpsc::Sender<T>>, handle: &mut Option<JoinHandle<()>>) {
    tx.take();
    if let Some(h) = handle.take() {
        let _ = h.join();
    }
}

/// Sets the atomic cancellation flag for `request_id` in `inflight`, if still active.
#[inline]
pub fn signal_cancel_flag<S: BuildHasher>(
    inflight: &Mutex<HashMap<u64, Arc<AtomicBool>, S>>,
    request_id: u64,
) {
    if let Some(flag) = lock_unpoison(inflight).get(&request_id) {
        flag.store(true, Ordering::Release);
    }
}

/// Appends `item` to `vec`, evicting the oldest element when `vec.len() >= max_len`.
#[inline]
pub fn push_bounded<T>(vec: &mut Vec<T>, max_len: usize, item: T) {
    if max_len > 0 && vec.len() >= max_len {
        let _ = vec.remove(0);
    }
    vec.push(item);
}

/// Clones all items from a `VecDeque` into an owned `Vec` (oldest-first).
#[inline]
pub fn clone_deque_entries<T: Clone>(entries: &VecDeque<T>) -> Vec<T> {
    entries.iter().cloned().collect()
}

/// Clears `entries` and increments monotonic `rev`.
#[inline]
pub fn clear_rev_deque<T>(entries: &mut VecDeque<T>, rev: &mut u64) {
    entries.clear();
    *rev = rev.wrapping_add(1);
}

/// Mutex-guarded ring-buffer state carrying a `VecDeque<Self::Entry>` and monotonic revision.
pub trait RevDequeState {
    /// Entry element type stored in the ring buffer.
    type Entry;
    /// Borrows the entry deque and monotonic revision counter mutably.
    fn deque_and_rev_mut(&mut self) -> (&mut VecDeque<Self::Entry>, &mut u64);
}

/// Locks `state`, clears its ring buffer, and increments its revision counter.
#[inline]
pub fn clear_rev_mutex<S: RevDequeState>(state: &Mutex<S>) {
    let g = &mut *lock_unpoison(state);
    let (entries, rev) = g.deque_and_rev_mut();
    clear_rev_deque(entries, rev);
}

/// Mutex-guarded network fault-injection state (offline flag + optional forced HTTP status + rev).
pub trait NetFaultState {
    /// Borrows the offline flag and monotonic revision counter mutably.
    fn offline_and_rev_mut(&mut self) -> (&mut bool, &mut u64);
    /// Borrows the forced HTTP status override and monotonic revision counter mutably.
    fn force_status_and_rev_mut(&mut self) -> (&mut Option<u16>, &mut u64);
}

/// Locks `state`, updates its offline simulation flag, and bumps its revision.
#[inline]
pub fn set_offline_mutex<S: NetFaultState>(state: &Mutex<S>, offline: bool) {
    let g = &mut *lock_unpoison(state);
    let (slot, rev) = g.offline_and_rev_mut();
    set_offline_flag(slot, rev, offline);
}

/// Locks `state`, sets or clears its forced HTTP status (`100..=599`), and bumps its revision.
#[inline]
pub fn set_force_status_mutex<S: NetFaultState>(state: &Mutex<S>, status: Option<u16>) {
    let g = &mut *lock_unpoison(state);
    let (slot, rev) = g.force_status_and_rev_mut();
    set_forced_http_status(slot, rev, status);
}

/// Removes `request_id` from `inflight`, invokes `abort`, and resolves any callback with `Cancelled`.
#[inline]
pub fn cancel_inflight_map<T, F, S>(
    inflight: &mut HashMap<u64, F, S>,
    request_id: u64,
    abort: impl FnOnce(u64),
) where
    F: FnOnce(Result<T, crate::NvModStatus>),
    S: BuildHasher,
{
    let cb = inflight.remove(&request_id);
    abort(request_id);
    if let Some(done) = cb {
        done(Err(crate::NvModStatus::Cancelled));
    }
}

/// Removes `request_id` from a thread-local in-flight map, invokes `abort`, and resolves any
/// callback with `Cancelled`.
#[inline]
pub fn cancel_local_inflight<T, F, S>(
    cell: &'static LocalKey<RefCell<HashMap<u64, F, S>>>,
    request_id: u64,
    abort: impl FnOnce(u64),
) where
    F: FnOnce(Result<T, crate::NvModStatus>),
    S: BuildHasher,
{
    cell.with(|slot| cancel_inflight_map(&mut slot.borrow_mut(), request_id, abort));
}

/// Updates an optional forced HTTP status code (`100..=599`) and bumps `rev`.
#[inline]
pub fn set_forced_http_status(slot: &mut Option<u16>, rev: &mut u64, status: Option<u16>) {
    *slot = status.filter(|&c| (100..=599).contains(&c));
    *rev = rev.wrapping_add(1);
}

/// Updates an offline simulation flag and bumps `rev`.
#[inline]
pub fn set_offline_flag(slot: &mut bool, rev: &mut u64, offline: bool) {
    *slot = offline;
    *rev = rev.wrapping_add(1);
}

/// Allocates the next non-zero `u32` identifier from an atomic counter (skipping wrap-around `0`).
#[must_use]
#[inline]
pub fn alloc_nonzero_u32(counter: &AtomicU32) -> u32 {
    loop {
        let id = counter.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

/// Zero-allocation ASCII case-insensitive suffix check.
#[must_use]
#[inline]
pub fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    let Some(start) = haystack.len().checked_sub(suffix.len()) else {
        return false;
    };
    haystack.is_char_boundary(start) && haystack[start..].eq_ignore_ascii_case(suffix)
}

/// Counts differing RGBA8 pixels between `a` and `b`; when `a.len() != b.len()` and
/// `on_len_mismatch` is `Some(val)`, returns `val`.
#[must_use]
#[inline]
pub fn count_diff_rgba_pixels(a: &[u8], b: &[u8], on_len_mismatch: Option<usize>) -> usize {
    if let Some(val) = on_len_mismatch
        && a.len() != b.len()
    {
        return val;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

/// Counts differing RGBA8 pixels between `a` and `b`, returning `usize::MAX` if buffer lengths differ.
#[must_use]
#[inline]
pub fn count_diff_rgba_pixels_or_max(a: &[u8], b: &[u8]) -> usize {
    count_diff_rgba_pixels(a, b, Some(usize::MAX))
}

/// Counts differing RGBA8 pixels between `a` and `b`, returning `0` if buffer lengths differ.
#[must_use]
#[inline]
pub fn count_diff_rgba_pixels_or_zero(a: &[u8], b: &[u8]) -> usize {
    count_diff_rgba_pixels(a, b, Some(0))
}

/// Counts differing RGBA8 pixels across the common prefix of `a` and `b`.
#[must_use]
#[inline]
pub fn diff_rgba_pixel_count(a: &[u8], b: &[u8]) -> usize {
    count_diff_rgba_pixels(a, b, None)
}

/// Runs `next` when `gate` is `Ok(())`, otherwise completes `on_done` with `Err(e)` and returns `None`.
#[inline]
pub fn gated_mod_call<T, F>(
    gate: Result<(), crate::NvModStatus>,
    on_done: F,
    next: impl FnOnce(F) -> Option<u64>,
) -> Option<u64>
where
    F: FnOnce(Result<T, crate::NvModStatus>),
{
    match gate {
        Ok(()) => next(on_done),
        Err(e) => {
            on_done(Err(e));
            None
        }
    }
}

/// Maps a C-ABI `NvModStatus` integer return code (`0` = `Ok`, nonzero = `Err`).
#[inline]
pub const fn mod_status_result(rc: i32) -> Result<(), crate::NvModStatus> {
    if rc == 0 {
        Ok(())
    } else {
        Err(crate::NvModStatus::from_i32(rc))
    }
}

/// Upgrades a boxed `Weak<T>` passed across a C callback boundary and runs `f`, catching panics.
///
/// # Safety
/// When non-null, `ctx` must point to a live `Weak<T>` valid for the duration of this call.
#[inline]
pub unsafe fn with_weak_ffi_ctx<T>(ctx: *mut core::ffi::c_void, f: impl FnOnce(&T)) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() {
            return;
        }
        // SAFETY: Caller guarantees `ctx` points to a live `Weak<T>` for this call.
        let weak = unsafe { &*(ctx as *const std::sync::Weak<T>) };
        if let Some(inner) = weak.upgrade() {
            f(&inner);
        }
    }));
}

/// Canonicalizes `-0.0` to `0.0`.
#[must_use]
#[inline(always)]
pub const fn norm_zero_f32(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

/// Decodes a finite `f32` from its raw `u32` IEEE-754 bits, rejecting `NaN`/infinities and
/// canonicalizing `-0.0` to `0.0`.
#[must_use]
#[inline]
pub const fn decode_finite_f32_word(word: u32) -> Option<f32> {
    let v = f32::from_bits(word);
    if v.is_finite() { Some(norm_zero_f32(v)) } else { None }
}

/// Normalizes `(min, max)` into a finite ordered pair `(lo, hi)` (mapping non-finite bounds to
/// `(0.0, 0.0)`, swapping inverted bounds, and canonicalizing `-0.0`).
#[must_use]
#[inline]
pub fn normalize_finite_bounds(min: f32, max: f32) -> (f32, f32) {
    if !min.is_finite() || !max.is_finite() {
        return (0.0, 0.0);
    }
    (norm_zero_f32(min.min(max)), norm_zero_f32(min.max(max)))
}
