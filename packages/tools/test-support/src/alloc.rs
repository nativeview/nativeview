//! The workspace's one counting global allocator.
//!
//! [`CountingAlloc`] delegates verbatim to [`System`] and records, per thread, every granted
//! allocation (`alloc`, `alloc_zeroed`, `realloc`), its bytes, the bytes still live, their peak and
//! the largest
//! single request. Measurements are deltas of monotonic thread-local counters, so they are
//! unwind-safe, nest, and never see another thread's allocations: work a measured closure hands to
//! another thread is not counted (see [`assert_counts_only_this_thread`]).
//! [`measure_process_allocs`] counts every thread instead, through atomics that are touched only
//! while such a window is open.
//!
//! A binary opts in with [`install_counting_allocator!`](crate::install_counting_allocator).
//! Measuring in a binary without it panics rather than reporting a false zero.

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

/// Installs [`CountingAlloc`] as the binary's global allocator.
#[macro_export]
macro_rules! install_counting_allocator {
    () => {
        #[global_allocator]
        static NV_COUNTING_ALLOC: $crate::alloc::CountingAlloc = $crate::alloc::CountingAlloc;
    };
}

/// What a measured closure allocated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AllocStats {
    /// Granted `alloc` / `alloc_zeroed` / `realloc` calls.
    pub allocs: usize,
    /// Bytes requested by those calls (a `realloc` counts its new size).
    pub bytes: usize,
    /// Net bytes left allocated when the closure returned (negative when it freed older memory).
    pub live_bytes: isize,
    /// High-water mark of live bytes above the level at the window's start.
    pub peak_live_bytes: usize,
    /// Largest single request.
    pub largest: usize,
}

#[derive(Clone, Copy)]
struct Counters {
    allocs: usize,
    bytes: usize,
    live: isize,
    /// High-water mark of `live` since the innermost open window started.
    peak: isize,
    largest: usize,
}

thread_local! {
    static THREAD: Cell<Counters> = const {
        Cell::new(Counters { allocs: 0, bytes: 0, live: 0, peak: 0, largest: 0 })
    };
}

thread_local! {
    /// Backtraces of this thread's granted requests while a [`trace_allocs`] window is open.
    static TRACE: RefCell<Option<Vec<Backtrace>>> = const { RefCell::new(None) };
    /// Set while the hook captures a backtrace, so the capture's own allocations are not traced.
    static TRACING: Cell<bool> = const { Cell::new(false) };
}

static INSTALLED: AtomicBool = AtomicBool::new(false);
static PROCESS_WINDOW: AtomicBool = AtomicBool::new(false);
static PROCESS_ALLOCS: AtomicUsize = AtomicUsize::new(0);
static PROCESS_BYTES: AtomicUsize = AtomicUsize::new(0);
static PROCESS_LIVE: AtomicIsize = AtomicIsize::new(0);
static PROCESS_PEAK: AtomicIsize = AtomicIsize::new(0);
static PROCESS_LARGEST: AtomicUsize = AtomicUsize::new(0);

#[inline(always)]
fn signed(size: usize) -> isize {
    isize::try_from(size).unwrap_or(isize::MAX)
}

/// Records a granted request of `size` bytes that replaced `freed` bytes.
#[inline(always)]
fn granted(ptr: *mut u8, size: usize, freed: usize) -> *mut u8 {
    if ptr.is_null() {
        return ptr;
    }
    if !INSTALLED.load(Ordering::Relaxed) {
        INSTALLED.store(true, Ordering::Relaxed);
    }
    // `try_with` tolerates allocations during TLS teardown; a const `Cell` never allocates itself.
    let _ = THREAD.try_with(|c| {
        let mut n = c.get();
        n.allocs = n.allocs.wrapping_add(1);
        n.bytes = n.bytes.wrapping_add(size);
        n.live = n.live.wrapping_add(signed(size)).wrapping_sub(signed(freed));
        n.peak = n.peak.max(n.live);
        n.largest = n.largest.max(size);
        c.set(n);
    });
    record_backtrace();
    if PROCESS_WINDOW.load(Ordering::Relaxed) {
        PROCESS_ALLOCS.fetch_add(1, Ordering::Relaxed);
        PROCESS_BYTES.fetch_add(size, Ordering::Relaxed);
        let delta = signed(size).wrapping_sub(signed(freed));
        let live = PROCESS_LIVE.fetch_add(delta, Ordering::Relaxed).wrapping_add(delta);
        PROCESS_PEAK.fetch_max(live, Ordering::Relaxed);
        PROCESS_LARGEST.fetch_max(size, Ordering::Relaxed);
    }
    ptr
}

/// Captures a backtrace of the current request when this thread has a [`trace_allocs`] window open.
#[inline(always)]
fn record_backtrace() {
    // The panic hook prints while it holds the lock a capture takes, so an allocation of the hook
    // must not capture: the thread would wait for itself.
    if std::thread::panicking() {
        return;
    }
    let _ = TRACING.try_with(|tracing| {
        if tracing.get() {
            return;
        }
        tracing.set(true);
        let _ = TRACE.try_with(|trace| {
            if let Ok(mut trace) = trace.try_borrow_mut()
                && let Some(trace) = trace.as_mut()
            {
                trace.push(Backtrace::force_capture());
            }
        });
        tracing.set(false);
    });
}

#[inline(always)]
fn freed(size: usize) {
    let _ = THREAD.try_with(|c| {
        let mut n = c.get();
        n.live = n.live.wrapping_sub(signed(size));
        c.set(n);
    });
    if PROCESS_WINDOW.load(Ordering::Relaxed) {
        PROCESS_LIVE.fetch_sub(signed(size), Ordering::Relaxed);
    }
}

/// Counting allocator over [`System`]; install it with
/// [`install_counting_allocator!`](crate::install_counting_allocator).
pub struct CountingAlloc;

// SAFETY: Every method forwards its arguments unchanged to `System` and only updates counters.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: The caller upholds `GlobalAlloc::alloc`'s contract; forwarded to `System`.
        granted(unsafe { System.alloc(layout) }, layout.size(), 0)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: The caller upholds `GlobalAlloc::alloc_zeroed`'s contract; forwarded to `System`.
        granted(unsafe { System.alloc_zeroed(layout) }, layout.size(), 0)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: The caller upholds `GlobalAlloc::dealloc`'s contract; forwarded to `System`.
        unsafe { System.dealloc(ptr, layout) };
        freed(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: The caller upholds `GlobalAlloc::realloc`'s contract; forwarded to `System`.
        granted(unsafe { System.realloc(ptr, layout, new_size) }, new_size, layout.size())
    }
}

#[track_caller]
fn assert_installed() {
    if !INSTALLED.load(Ordering::Relaxed) {
        // A binary that has not allocated yet: one probe tells "installed" from "not yet used".
        drop(std::hint::black_box(Box::new(0_u8)));
    }
    assert!(
        INSTALLED.load(Ordering::Relaxed),
        "nativeview_test_support::CountingAlloc is not this binary's global allocator: add \
         `nativeview_test_support::install_counting_allocator!();` to the test or bench crate root"
    );
}

/// Runs `f` and returns its result with what this thread allocated in it.
#[track_caller]
#[inline]
pub fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, AllocStats) {
    assert_installed();
    let before = THREAD.with(|c| {
        let n = c.get();
        c.set(Counters { peak: n.live, largest: 0, ..n });
        n
    });
    let out = f();
    let after = THREAD.with(|c| {
        let n = c.get();
        c.set(Counters {
            peak: n.peak.max(before.peak),
            largest: n.largest.max(before.largest),
            ..n
        });
        n
    });
    let stats = AllocStats {
        allocs: after.allocs.wrapping_sub(before.allocs),
        bytes: after.bytes.wrapping_sub(before.bytes),
        live_bytes: after.live.wrapping_sub(before.live),
        peak_live_bytes: usize::try_from(after.peak.wrapping_sub(before.live)).unwrap_or(0),
        largest: after.largest,
    };
    (out, stats)
}

/// Allocations this thread made since it started: for counters read across an FFI boundary (a
/// wasm export a JS bench samples before and after its loop), where no closure spans the window.
#[track_caller]
pub fn thread_allocs() -> usize {
    assert_installed();
    THREAD.with(|c| c.get().allocs)
}

/// Runs `f` and returns its result with the number of allocations this thread made in it.
#[track_caller]
#[inline]
pub fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let (out, stats) = measure_allocs(f);
    (out, stats.allocs)
}

/// Runs `f` and returns its result with one backtrace per allocation this thread made in it, to
/// find the sites behind a nonzero [`count_allocs`]. Debugging aid: capturing is slow.
#[track_caller]
pub fn trace_allocs<R>(f: impl FnOnce() -> R) -> (R, Vec<Backtrace>) {
    assert_installed();
    TRACE.with(|trace| {
        let previous = trace.borrow_mut().replace(Vec::new());
        assert!(previous.is_none(), "trace_allocs windows must not nest");
    });
    /// Closes the trace window, also when `f` unwinds.
    struct TraceWindow;
    impl Drop for TraceWindow {
        fn drop(&mut self) {
            let _ = TRACE.try_with(|trace| trace.borrow_mut().take());
        }
    }
    let window = TraceWindow;
    let out = f();
    let traces = TRACE.with(|trace| trace.borrow_mut().take()).unwrap_or_default();
    drop(window);
    (out, traces)
}

/// Closes the process window, also when the measured closure unwinds.
struct ProcessWindow;

impl Drop for ProcessWindow {
    fn drop(&mut self) {
        PROCESS_WINDOW.store(false, Ordering::SeqCst);
    }
}

/// Runs `f` and returns its result with what **every** thread allocated meanwhile.
///
/// # Panics
/// When another process window is open (a nested call, or a parallel test): both would share
/// one set of counters and report each other's allocations.
#[track_caller]
pub fn measure_process_allocs<R>(f: impl FnOnce() -> R) -> (R, AllocStats) {
    assert_installed();
    assert!(
        PROCESS_WINDOW.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok(),
        "measure_process_allocs windows overlap: serialize them (one test, or one thread)"
    );
    let window = ProcessWindow;
    PROCESS_ALLOCS.store(0, Ordering::SeqCst);
    PROCESS_BYTES.store(0, Ordering::SeqCst);
    PROCESS_LIVE.store(0, Ordering::SeqCst);
    PROCESS_PEAK.store(0, Ordering::SeqCst);
    PROCESS_LARGEST.store(0, Ordering::SeqCst);
    let out = f();
    drop(window);
    let stats = AllocStats {
        allocs: PROCESS_ALLOCS.load(Ordering::SeqCst),
        bytes: PROCESS_BYTES.load(Ordering::SeqCst),
        live_bytes: PROCESS_LIVE.load(Ordering::SeqCst),
        peak_live_bytes: usize::try_from(PROCESS_PEAK.load(Ordering::SeqCst)).unwrap_or(0),
        largest: PROCESS_LARGEST.load(Ordering::SeqCst),
    };
    (out, stats)
}

/// Positive probe (this thread's allocations count) plus isolation probe: a worker spawned
/// *before* the measured window allocates at least 1,000 times *inside* it, gated by atomics
/// (no lazily-allocating `Barrier`/`Mutex`), and none of those allocations may be counted here.
#[track_caller]
pub fn assert_counts_only_this_thread() {
    use std::hint::{black_box, spin_loop};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    // A worker that panics or never starts must fail the probe, not hang it.
    let deadline = Instant::now() + Duration::from_secs(10);
    let (_, own) = count_allocs(|| black_box(Vec::<u64>::with_capacity(32)));
    assert!(own >= 1, "allocator hook must count this thread's allocations");

    const WORKER_ALLOCS: usize = 1_000;
    let go = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let worker_allocs = Arc::new(AtomicUsize::new(0));
    let worker = {
        let (go, stop, worker_allocs) = (go.clone(), stop.clone(), worker_allocs.clone());
        std::thread::spawn(move || {
            while !go.load(Ordering::Acquire) {
                if Instant::now() > deadline {
                    return;
                }
                spin_loop();
            }
            while !stop.load(Ordering::Acquire) {
                black_box(vec![0u8; 256]);
                worker_allocs.fetch_add(1, Ordering::Release);
            }
        })
    };
    let (_, during) = count_allocs(|| {
        go.store(true, Ordering::Release);
        while worker_allocs.load(Ordering::Acquire) < WORKER_ALLOCS && Instant::now() < deadline {
            spin_loop();
        }
    });
    stop.store(true, Ordering::Release);
    assert!(worker.join().is_ok(), "allocation probe worker panicked");
    assert!(worker_allocs.load(Ordering::Acquire) >= WORKER_ALLOCS);
    assert_eq!(during, 0, "another thread's allocations leaked into this thread's count");
}
