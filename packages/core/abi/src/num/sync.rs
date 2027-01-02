//! Thread-safety, monotonic revision-buffer, bounded-collection, and ASCII suffix helpers shared
//! across runtime, DevTools recorders, and CLI modules.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError, RwLock};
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

/// Returns `status` if it is a valid HTTP status code (`100..=599`), otherwise `None`.
#[must_use]
#[inline]
pub const fn valid_http_status(status: Option<u16>) -> Option<u16> {
    match status {
        Some(code) if code >= 100 && code <= 599 => Some(code),
        _ => None,
    }
}

/// Updates an optional forced HTTP status code (`100..=599`) and bumps `rev`.
#[inline]
pub fn set_forced_http_status(slot: &mut Option<u16>, rev: &mut u64, status: Option<u16>) {
    *slot = valid_http_status(status);
    *rev = rev.wrapping_add(1);
}

/// Updates an offline simulation flag and bumps `rev`.
#[inline]
pub fn set_offline_flag(slot: &mut bool, rev: &mut u64, offline: bool) {
    *slot = offline;
    *rev = rev.wrapping_add(1);
}

/// The sequence token after `seq`, never `0` (which stands for "none").
#[must_use]
#[inline]
pub const fn next_nonzero_u32(seq: u32) -> u32 {
    let next = seq.wrapping_add(1);
    if next == 0 { 1 } else { next }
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

/// Upgrades a boxed `Weak<T>` passed across a C callback boundary and runs `f` inside a contained
/// panic boundary.
///
/// # Safety
/// When non-null, `ctx` must point to a live `Weak<T>` valid for the duration of this call.
#[inline]
pub unsafe fn with_weak_ffi_ctx<T>(ctx: *mut core::ffi::c_void, f: impl FnOnce(&T)) {
    let _ = crate::catch_unwind_contained(move || {
        if ctx.is_null() {
            return;
        }
        // SAFETY: Caller guarantees `ctx` points to a live `Weak<T>` for this call.
        let weak = unsafe { &*(ctx as *const std::sync::Weak<T>) };
        if let Some(inner) = weak.upgrade() {
            f(&inner);
        }
    });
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

/// Thread-safe handle table mapping opaque non-zero `u64` IDs to shared `Arc<T>` instances.
///
/// ID `0` is reserved as the null handle and rejected lock-free before touching the `RwLock`.
/// Wrap-around skips `0`, and `remove` drops the write guard before returning the removed `Arc<T>`.
pub struct HandleTable<T> {
    next_id: AtomicU64,
    entries: RwLock<HashMap<u64, Arc<T>>>,
}

impl<T> Default for HandleTable<T> {
    #[inline]
    fn default() -> Self { Self::new() }
}

impl<T> HandleTable<T> {
    /// Creates an empty [`HandleTable`] starting handle IDs at `1`.
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        Self { next_id: AtomicU64::new(1), entries: RwLock::new(HashMap::new()) }
    }

    /// Returns the number of live handles currently stored in the table.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.read().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Returns `true` when no live handles are stored.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    /// Allocates the next non-zero handle ID (skipping `0` on `u64` wrap-around).
    #[must_use]
    #[inline]
    pub fn alloc_id(&self) -> u64 {
        loop {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            if id != 0 { return id; }
        }
    }

    /// Inserts `value` under a freshly allocated non-zero handle ID and returns that ID.
    #[inline]
    pub fn insert(&self, value: T) -> u64 {
        let id = self.alloc_id();
        self.entries.write().unwrap_or_else(PoisonError::into_inner).insert(id, Arc::new(value));
        id
    }

    /// Looks up `raw`, returning [`crate::NvModStatus::NullHandle`] lock-free when `raw == 0`
    /// or when no live entry exists for `raw`.
    #[inline]
    pub fn get(&self, raw: u64) -> Result<Arc<T>, crate::NvModStatus> {
        if raw == 0 { return Err(crate::NvModStatus::NullHandle); }
        self.entries
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&raw)
            .cloned()
            .ok_or(crate::NvModStatus::NullHandle)
    }

    /// Removes `raw` from the table and returns its owned `Arc<T>` after releasing the write lock,
    /// or [`crate::NvModStatus::NullHandle`] lock-free when `raw == 0` or absent.
    #[inline]
    pub fn remove(&self, raw: u64) -> Result<Arc<T>, crate::NvModStatus> {
        if raw == 0 { return Err(crate::NvModStatus::NullHandle); }
        let removed = self.entries.write().unwrap_or_else(PoisonError::into_inner).remove(&raw);
        removed.ok_or(crate::NvModStatus::NullHandle)
    }
}

/// Inner mutex-guarded state for [`RingRecorder`].
#[derive(Default)]
pub struct RingRecorderState<E, F> {
    /// Maximum number of retained entries before evicting the oldest.
    pub capacity: usize,
    next_id: u64,
    revision: u64,
    /// Chronological (oldest-first) bounded ring of recorded entries.
    pub entries: VecDeque<E>,
    /// Associated recorder fault-injection / filter configuration.
    pub fault: F,
}

/// Thread-safe, poison-recovering bounded ring-buffer recorder shared across DevTools plugins.
pub struct RingRecorder<E, F> {
    state: Mutex<RingRecorderState<E, F>>,
}

impl<E, F: Default> RingRecorder<E, F> {
    /// Creates a recorder retaining at most `capacity.max(1)` entries with initial deque capacity
    /// clamped to `prealloc_cap`.
    #[must_use]
    pub fn with_capacity(capacity: usize, prealloc_cap: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            state: Mutex::new(RingRecorderState {
                capacity: cap,
                next_id: 0,
                revision: 0,
                entries: VecDeque::with_capacity(cap.min(prealloc_cap)),
                fault: F::default(),
            }),
        }
    }
}

impl<E, F> RingRecorder<E, F> {
    /// Formats a standard `Debug` representation (`capacity`, `len`, `fault`) under `type_name`.
    pub fn debug_fmt(&self, type_name: &str, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result
    where
        F: core::fmt::Debug,
    {
        let st = lock_unpoison(&self.state);
        f.debug_struct(type_name)
            .field("capacity", &st.capacity)
            .field("len", &st.entries.len())
            .field("fault", &st.fault)
            .finish()
    }

    /// Returns the maximum number of entries retained by the ring buffer.
    #[must_use]
    #[inline]
    pub fn capacity(&self) -> usize { lock_unpoison(&self.state).capacity }

    /// Returns the current number of stored trace entries.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize { lock_unpoison(&self.state).entries.len() }

    /// Returns `true` when no trace entries are stored.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    /// Returns a monotonic revision bumped on every push, clear, or fault mutation.
    #[must_use]
    #[inline]
    pub fn revision(&self) -> u64 { lock_unpoison(&self.state).revision }

    /// Borrows recorder state under the internal lock without allocating or cloning entries.
    #[inline]
    pub fn with_state<R>(&self, f: impl FnOnce(&RingRecorderState<E, F>) -> R) -> R {
        f(&lock_unpoison(&self.state))
    }

    /// Allocates the next monotonic 1-based entry ID, evicts the oldest entry if full, appends
    /// `build(id)`, bumps the revision, and returns `id`.
    pub fn record_with(&self, build: impl FnOnce(u64) -> E) -> u64 {
        let mut st = lock_unpoison(&self.state);
        st.next_id = st.next_id.wrapping_add(1).max(1);
        let id = st.next_id;
        if st.entries.len() >= st.capacity { st.entries.pop_front(); }
        st.entries.push_back(build(id));
        st.revision = st.revision.wrapping_add(1);
        id
    }

    /// Clones all retained entries into an owned `Vec` in chronological (oldest-first) order.
    #[must_use]
    pub fn entries(&self) -> Vec<E>
    where
        E: Clone,
    {
        clone_deque_entries(&lock_unpoison(&self.state).entries)
    }

    /// Clears all retained entries and increments the revision counter.
    #[inline]
    pub fn clear(&self) {
        let mut st = lock_unpoison(&self.state);
        st.entries.clear();
        st.revision = st.revision.wrapping_add(1);
    }

    /// Computes `(total, ok_count, error_count)` across retained entries with zero allocations.
    #[must_use]
    #[inline]
    pub fn counts(&self, is_error: impl Fn(&E) -> bool) -> (usize, usize, usize) {
        self.with_state(|st| {
            let total = st.entries.len();
            let errs = st.entries.iter().filter(|e| is_error(e)).count();
            (total, total.saturating_sub(errs), errs)
        })
    }

    /// Returns a copy of the active fault / configuration struct.
    #[must_use]
    #[inline]
    pub fn fault(&self) -> F
    where
        F: Copy,
    {
        lock_unpoison(&self.state).fault
    }

    /// Mutates the fault / configuration state and bumps the revision counter.
    #[inline]
    pub fn update_fault<R>(&self, f: impl FnOnce(&mut F) -> R) -> R {
        let mut st = lock_unpoison(&self.state);
        let out = f(&mut st.fault);
        st.revision = st.revision.wrapping_add(1);
        out
    }

    /// Mutates the fault / configuration state and bumps the revision only when `changed` is `true`.
    #[inline]
    pub fn update_fault_if<R>(&self, f: impl FnOnce(&mut F) -> (bool, R)) -> R {
        let mut st = lock_unpoison(&self.state);
        let (changed, out) = f(&mut st.fault);
        if changed { st.revision = st.revision.wrapping_add(1); }
        out
    }
}
