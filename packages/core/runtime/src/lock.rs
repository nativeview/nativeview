//! Per-surface reader/writer lock supporting both safe Rust RAII guards and split FFI
//! `scene_acquire` / `scene_release` calls without self-referential lifetimes.
//!
//! Uses a lock-free `AtomicU64` bitfield on all uncontended paths (0 mutex locks, 0 syscalls),
//! falling back to `wait_mu` + `Condvar` only when a writer sleeps waiting for active readers or
//! another writer to drain.

use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Condvar, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

// `state` bitfield layout (64 bits total, completely disjoint):
//   bits  0..24: `SCENE_READERS`    — active `scene_acquire` / `acquire_scene` readers
//   bits 24..48: `INTERNAL_READERS` — active internal RAII readers (`ReadGuard`)
//   bit      48: `HIT_BUSY`         — exclusive guard for `hit_test`'s `Cell` scratch
//   bit      49: `WRITER`           — exclusive writer lock (`tick`, `submit`, `destroy`)
//   bits 50..64: `WAITERS`          — count of writers sleeping on `cv`
const SCENE_MAX: u64 = 0x00FF_FFFF;
const SCENE_MASK: u64 = SCENE_MAX;
const SCENE_INC: u64 = 1;

const INTERNAL_SHIFT: u32 = 24;
const INTERNAL_MASK: u64 = SCENE_MAX << INTERNAL_SHIFT;
const INTERNAL_INC: u64 = 1 << INTERNAL_SHIFT;

const HIT_BUSY: u64 = 1 << 48;
const WRITER: u64 = 1 << 49;

const WAITERS_SHIFT: u32 = 50;
#[cfg(not(target_arch = "wasm32"))]
const WAITERS_INC: u64 = 1 << WAITERS_SHIFT;
const WAITERS_MASK: u64 = !((1u64 << WAITERS_SHIFT) - 1);

const ANY_READER_MASK: u64 = SCENE_MASK | INTERNAL_MASK | HIT_BUSY;
const LOCKED_MASK: u64 = ANY_READER_MASK | WRITER;

const _: () = assert!((SCENE_MASK | INTERNAL_MASK | HIT_BUSY | WRITER | WAITERS_MASK) == u64::MAX);

/// Non-reentrant-write / multi-reader lock guarding zero-copy `NvSceneView` borrows across
/// Rust and C FFI boundaries, plus exclusive serialization for `hit_test`'s internal `Cell` scratch.
pub struct SceneLock {
    state: AtomicU64,
    #[cfg(not(target_arch = "wasm32"))]
    wait_mu: Mutex<()>,
    #[cfg(not(target_arch = "wasm32"))]
    cv: Condvar,
}

impl Default for SceneLock {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneLock {
    pub const fn new() -> Self {
        Self {
            state: AtomicU64::new(0),
            #[cfg(not(target_arch = "wasm32"))]
            wait_mu: Mutex::new(()),
            #[cfg(not(target_arch = "wasm32"))]
            cv: Condvar::new(),
        }
    }

    /// Wakes all sleeping writers. Acquires `wait_mu` before notifying so this can never race with
    /// a writer between its `WAITERS` increment + state re-check and entering `cv.wait_timeout`.
    #[cfg(not(target_arch = "wasm32"))]
    #[cold]
    #[inline(never)]
    fn wake_waiters(&self) {
        let _g = self.wait_mu.lock().unwrap_or_else(|e| e.into_inner());
        self.cv.notify_all();
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn wake_waiters(&self) {}

    /// Attempts to acquire a shared scene reader lock without blocking (`scene_acquire`).
    #[inline]
    pub fn try_acquire_read(&self) -> bool {
        let mut cur = self.state.load(Ordering::Relaxed);
        loop {
            if (cur & WRITER) != 0 || (cur & SCENE_MASK) == SCENE_MAX {
                return false;
            }
            match self.state.compare_exchange_weak(
                cur,
                cur + SCENE_INC,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(next) => cur = next,
            }
        }
    }

    /// Releases one scene reader lock; when it was the final scene reader, atomically hands off to
    /// an internal `ReadGuard` so callers can flush a paired `FrameAck` without holding a mutex
    /// and while still excluding writers (`tick`, `pair_disconnect`, `destroy`).
    #[inline]
    pub fn release_read_for_ack(&self) -> SceneReleaseOutcome<'_> {
        let mut cur = self.state.load(Ordering::Relaxed);
        loop {
            let scene = cur & SCENE_MASK;
            if scene == 0 {
                return SceneReleaseOutcome::Invalid;
            }
            let handoff =
                scene == 1 && (cur & WRITER) == 0 && (cur & INTERNAL_MASK) != INTERNAL_MASK;
            let next = if handoff {
                (cur - SCENE_INC) + INTERNAL_INC
            } else {
                cur - SCENE_INC
            };
            let order = if handoff {
                Ordering::AcqRel
            } else {
                Ordering::Release
            };
            match self
                .state
                .compare_exchange_weak(cur, next, order, Ordering::Relaxed)
            {
                Ok(_) => {
                    if handoff {
                        return SceneReleaseOutcome::LastReader(ReadGuard(self));
                    }
                    if (next & ANY_READER_MASK) == 0 && (next & WAITERS_MASK) != 0 {
                        self.wake_waiters();
                    }
                    return SceneReleaseOutcome::Released;
                }
                Err(actual) => cur = actual,
            }
        }
    }

    /// Attempts to acquire an internal RAII reader lock (`metrics`, `layout_engine_name`).
    #[inline]
    fn try_acquire_internal_read(&self) -> bool {
        let mut cur = self.state.load(Ordering::Relaxed);
        loop {
            if (cur & WRITER) != 0 || (cur & INTERNAL_MASK) == INTERNAL_MASK {
                return false;
            }
            match self.state.compare_exchange_weak(
                cur,
                cur + INTERNAL_INC,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(next) => cur = next,
            }
        }
    }

    #[inline]
    fn release_internal_read(&self) {
        let prev = self.state.fetch_sub(INTERNAL_INC, Ordering::Release);
        debug_assert!(
            (prev & INTERNAL_MASK) != 0,
            "SceneLock internal reader underflow"
        );
        let next = prev - INTERNAL_INC;
        if (next & ANY_READER_MASK) == 0 && (next & WAITERS_MASK) != 0 {
            self.wake_waiters();
        }
    }

    /// Attempts to acquire a hit-test reader lock guarding `hit_test`'s `Cell` scratch buffer.
    #[inline]
    pub fn try_acquire_hit_read(&self) -> bool {
        let mut cur = self.state.load(Ordering::Relaxed);
        loop {
            if (cur & (WRITER | HIT_BUSY)) != 0 {
                return false;
            }
            match self.state.compare_exchange_weak(
                cur,
                cur | HIT_BUSY,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(next) => cur = next,
            }
        }
    }

    /// Releases the hit-test reader lock.
    #[inline]
    pub fn release_hit_read(&self) {
        let prev = self.state.fetch_and(!HIT_BUSY, Ordering::Release);
        debug_assert!(
            (prev & HIT_BUSY) != 0,
            "SceneLock::release_hit_read called without matching acquire"
        );
        let next = prev & !HIT_BUSY;
        if (next & ANY_READER_MASK) == 0 && (next & WAITERS_MASK) != 0 {
            self.wake_waiters();
        }
    }

    /// Attempts to acquire exclusive write access without blocking (fails if any reader or writer
    /// holds the lock — prevents mutating borrowed scene slabs while a host holds `scene_acquire`).
    #[inline]
    pub fn try_acquire_write(&self) -> bool {
        let mut cur = self.state.load(Ordering::Relaxed);
        loop {
            if (cur & LOCKED_MASK) != 0 {
                return false;
            }
            match self.state.compare_exchange_weak(
                cur,
                cur | WRITER,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(next) => cur = next,
            }
        }
    }

    /// Waits up to `timeout` for active readers/writers to drain and acquires exclusive write
    /// access (used by FFI `destroy` so a leaked `scene_acquire` cannot deadlock indefinitely).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn try_acquire_write_timeout(&self, timeout: Duration) -> bool {
        if self.try_acquire_write() {
            return true;
        }
        self.acquire_write_timeout_slow(timeout)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[cold]
    #[inline(never)]
    fn acquire_write_timeout_slow(&self, timeout: Duration) -> bool {
        struct WaiterGuard<'a>(&'a AtomicU64);
        impl Drop for WaiterGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(WAITERS_INC, Ordering::Relaxed);
            }
        }

        let deadline = Instant::now().checked_add(timeout);
        let mut g = self.wait_mu.lock().unwrap_or_else(|e| e.into_inner());

        // `wait_mu` serializes waiter registration, so a saturated `WAITERS` check is exact.
        if (self.state.load(Ordering::Relaxed) & WAITERS_MASK) == WAITERS_MASK {
            return false;
        }

        // Increment `WAITERS` while holding `wait_mu` (and before re-checking `state`) so any
        // concurrent release ordered after this RMW observes `WAITERS > 0` and blocks on `wait_mu`
        // until we are parked in `cv.wait_timeout`, guaranteeing zero lost wakeups.
        // Declared after `g` so `_waiter` drops first while `wait_mu` is still held.
        self.state.fetch_add(WAITERS_INC, Ordering::SeqCst);
        let _waiter = WaiterGuard(&self.state);

        loop {
            if self.try_acquire_write() {
                return true;
            }
            if let Some(deadline) = deadline {
                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let (next, res) = self
                    .cv
                    .wait_timeout(g, rem)
                    .unwrap_or_else(|e| e.into_inner());
                g = next;
                if res.timed_out() {
                    return self.try_acquire_write();
                }
            } else {
                g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    /// Single-threaded WASM fallback for `destroy` write lock acquisition.
    #[cfg(target_arch = "wasm32")]
    pub fn try_acquire_write_timeout(&self, _timeout: core::time::Duration) -> bool {
        self.try_acquire_write()
    }

    /// Releases exclusive write access.
    #[inline]
    pub fn release_write(&self) {
        let prev = self.state.fetch_and(!WRITER, Ordering::Release);
        debug_assert!(
            (prev & WRITER) != 0,
            "SceneLock::release_write called without matching acquire"
        );
        if (prev & WAITERS_MASK) != 0 {
            self.wake_waiters();
        }
    }

    #[inline]
    pub fn write_guard(&self) -> Option<WriteGuard<'_>> {
        self.try_acquire_write().then(|| WriteGuard(self))
    }

    #[inline]
    pub fn write_guard_timeout(&self, timeout: core::time::Duration) -> Option<WriteGuard<'_>> {
        self.try_acquire_write_timeout(timeout)
            .then(|| WriteGuard(self))
    }

    #[inline]
    pub fn read_guard(&self) -> Option<ReadGuard<'_>> {
        self.try_acquire_internal_read().then(|| ReadGuard(self))
    }

    /// Internal reader that only succeeds while at least one `scene_acquire` reader is active:
    /// borrows handed out under it (`resource_payload`) stay valid until that reader releases.
    #[inline]
    pub fn scene_bound_read_guard(&self) -> Option<ReadGuard<'_>> {
        let mut cur = self.state.load(Ordering::Relaxed);
        loop {
            if (cur & WRITER) != 0
                || (cur & SCENE_MASK) == 0
                || (cur & INTERNAL_MASK) == INTERNAL_MASK
            {
                return None;
            }
            match self.state.compare_exchange_weak(
                cur,
                cur + INTERNAL_INC,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(ReadGuard(self)),
                Err(next) => cur = next,
            }
        }
    }

    #[inline]
    pub fn hit_read_guard(&self) -> Option<HitReadGuard<'_>> {
        self.try_acquire_hit_read().then(|| HitReadGuard(self))
    }
}

pub enum SceneReleaseOutcome<'a> {
    Invalid,
    Released,
    LastReader(ReadGuard<'a>),
}

pub struct WriteGuard<'a>(&'a SceneLock);
impl Drop for WriteGuard<'_> {
    fn drop(&mut self) {
        self.0.release_write();
    }
}

pub struct ReadGuard<'a>(&'a SceneLock);
impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        self.0.release_internal_read();
    }
}

pub struct HitReadGuard<'a>(&'a SceneLock);
impl Drop for HitReadGuard<'_> {
    fn drop(&mut self) {
        self.0.release_hit_read();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::hint::black_box;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};
    use std::thread;
    use std::time::{Duration, Instant};

    use nativeview_test_support::measure_allocs;

    use super::{SceneLock, SceneReleaseOutcome};

    #[test]
    fn basic_semantics_and_last_reader_handoff() {
        let lock = SceneLock::new();

        // Spurious release is Invalid.
        assert!(matches!(
            lock.release_read_for_ack(),
            SceneReleaseOutcome::Invalid
        ));
        assert!(lock.scene_bound_read_guard().is_none());

        // Two scene readers + hit reader + scene-bound internal reader coexist.
        assert!(lock.try_acquire_read());
        assert!(lock.try_acquire_read());
        let bound = lock.scene_bound_read_guard().expect("scene-bound reader");
        let hit = lock.hit_read_guard().expect("hit reader");
        assert!(lock.hit_read_guard().is_none(), "hit reader is exclusive");
        assert!(lock.write_guard().is_none(), "writer excluded by readers");

        // Releasing first scene reader leaves one active.
        assert!(matches!(
            lock.release_read_for_ack(),
            SceneReleaseOutcome::Released
        ));
        // Releasing final scene reader hands off atomically to an internal ReadGuard.
        let ack_guard = match lock.release_read_for_ack() {
            SceneReleaseOutcome::LastReader(g) => g,
            _ => panic!("expected LastReader handoff"),
        };
        assert!(lock.write_guard().is_none(), "ack guard excludes writers");
        drop(ack_guard);
        assert!(lock.write_guard().is_none(), "bound + hit still active");
        drop(bound);
        assert!(lock.write_guard().is_none(), "hit still active");
        drop(hit);

        // Now writer succeeds and excludes all readers.
        let wg = lock.write_guard().expect("writer acquires");
        assert!(!lock.try_acquire_read());
        assert!(lock.read_guard().is_none());
        assert!(!lock.try_acquire_hit_read());
        assert!(lock.write_guard().is_none());
        drop(wg);

        assert_eq!(lock.state.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn write_timeout_expires_when_held_and_wakes_promptly_on_release() {
        let lock = Arc::new(SceneLock::new());
        assert!(lock.try_acquire_read());

        // Short timeout must fail while reader is held.
        let start = Instant::now();
        assert!(!lock.try_acquire_write_timeout(Duration::from_millis(15)));
        assert!(start.elapsed() >= Duration::from_millis(10));
        assert_eq!(lock.state.load(Ordering::SeqCst) & super::WAITERS_MASK, 0);

        // Background thread releases after 15ms; writer with 2s timeout must wake promptly.
        let lock_bg = Arc::clone(&lock);
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(15));
            match lock_bg.release_read_for_ack() {
                SceneReleaseOutcome::LastReader(g) => drop(g),
                _ => panic!("expected LastReader"),
            }
        });
        let wake_start = Instant::now();
        assert!(lock.try_acquire_write_timeout(Duration::from_secs(2)));
        assert!(
            wake_start.elapsed() < Duration::from_millis(500),
            "writer wakeup took too long: {:?}",
            wake_start.elapsed()
        );
        lock.release_write();
        t.join().expect("reader thread");
        assert_eq!(lock.state.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn multithreaded_stress_mutual_exclusion_and_zero_deadlocks() {
        let lock = Arc::new(SceneLock::new());
        let active_readers = Arc::new(AtomicUsize::new(0));
        let active_hit = Arc::new(AtomicBool::new(false));
        let active_writer = Arc::new(AtomicBool::new(false));
        let barrier = Arc::new(Barrier::new(8));

        let mut handles = Vec::with_capacity(8);

        // 4 scene-reader + scene-bound-reader threads (each completes 500 acquisitions).
        for tid in 0..4usize {
            let lock = Arc::clone(&lock);
            let active_readers = Arc::clone(&active_readers);
            let active_writer = Arc::clone(&active_writer);
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                let mut acquired = 0usize;
                while acquired < 500 {
                    if lock.try_acquire_read() {
                        active_readers.fetch_add(1, Ordering::AcqRel);
                        assert!(
                            !active_writer.load(Ordering::Acquire),
                            "reader {tid} observed active writer"
                        );
                        let bound = lock.scene_bound_read_guard();
                        if (acquired + tid).is_multiple_of(4) {
                            thread::yield_now();
                        }
                        drop(bound);
                        active_readers.fetch_sub(1, Ordering::AcqRel);
                        match lock.release_read_for_ack() {
                            SceneReleaseOutcome::LastReader(g) => {
                                assert!(
                                    !active_writer.load(Ordering::Acquire),
                                    "ack guard observed active writer"
                                );
                                drop(g);
                            }
                            SceneReleaseOutcome::Released => {}
                            SceneReleaseOutcome::Invalid => panic!("unexpected Invalid"),
                        }
                        acquired += 1;
                    } else {
                        thread::yield_now();
                    }
                }
            }));
        }

        // 2 hit-test + internal-reader threads (each completes 500 acquisitions).
        for tid in 0..2usize {
            let lock = Arc::clone(&lock);
            let active_hit = Arc::clone(&active_hit);
            let active_writer = Arc::clone(&active_writer);
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                let mut hits = 0usize;
                while hits < 500 {
                    if lock.try_acquire_hit_read() {
                        assert!(
                            !active_hit.swap(true, Ordering::AcqRel),
                            "hit reader {tid} overlapped another hit reader"
                        );
                        assert!(
                            !active_writer.load(Ordering::Acquire),
                            "hit reader {tid} observed active writer"
                        );
                        let _internal = lock.read_guard();
                        if hits.is_multiple_of(4) {
                            thread::yield_now();
                        }
                        active_hit.store(false, Ordering::Release);
                        lock.release_hit_read();
                        hits += 1;
                    } else {
                        thread::yield_now();
                    }
                }
            }));
        }

        // 2 writer threads hammering both `try_acquire_write` and `try_acquire_write_timeout`.
        for tid in 0..2usize {
            let lock = Arc::clone(&lock);
            let active_readers = Arc::clone(&active_readers);
            let active_hit = Arc::clone(&active_hit);
            let active_writer = Arc::clone(&active_writer);
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                for iter in 0..500usize {
                    let ok = if (iter + tid).is_multiple_of(2) {
                        lock.try_acquire_write_timeout(Duration::from_secs(2))
                    } else if lock.try_acquire_write() {
                        true
                    } else {
                        lock.try_acquire_write_timeout(Duration::from_secs(2))
                    };
                    assert!(
                        ok,
                        "writer {tid} timed out at iter {iter} (possible lost wakeup)"
                    );
                    assert!(
                        !active_writer.swap(true, Ordering::AcqRel),
                        "writer {tid} overlapped another writer"
                    );
                    assert_eq!(
                        active_readers.load(Ordering::Acquire),
                        0,
                        "writer {tid} overlapped scene reader"
                    );
                    assert!(
                        !active_hit.load(Ordering::Acquire),
                        "writer {tid} overlapped hit reader"
                    );
                    active_writer.store(false, Ordering::Release);
                    lock.release_write();
                    thread::yield_now();
                }
            }));
        }

        for h in handles {
            h.join().expect("stress thread panicked");
        }
        assert_eq!(lock.state.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn uncontended_fast_path_is_zero_alloc_and_fast() {
        let lock = SceneLock::new();
        const ITERS: usize = 200_000;

        let (elapsed, stats) = measure_allocs(|| {
            let start = Instant::now();
            for _ in 0..ITERS {
                assert!(black_box(lock.try_acquire_read()));
                match lock.release_read_for_ack() {
                    SceneReleaseOutcome::LastReader(g) => drop(black_box(g)),
                    _ => unreachable!(),
                }
                assert!(black_box(lock.try_acquire_hit_read()));
                lock.release_hit_read();
                assert!(black_box(lock.try_acquire_write()));
                lock.release_write();
            }
            start.elapsed()
        });

        assert_eq!(
            stats.allocs, 0,
            "SceneLock fast paths must perform 0 heap allocations, got {stats:?}"
        );
        assert_eq!(lock.state.load(Ordering::SeqCst), 0);
        // 3 lock+unlock pairs per iter = 600,000 lock/unlock pairs.
        // Generous upper bound even in unoptimized debug builds (5s); in release ~10-30ms.
        assert!(
            elapsed < Duration::from_secs(5),
            "SceneLock uncontended throughput unexpectedly slow: {elapsed:?}"
        );
    }
}
