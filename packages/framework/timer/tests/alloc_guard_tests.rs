//! `CountingAlloc` guards for `nve-timer`: a sleep costs one shared slot allocation (plus at most
//! one deadline-map node while armed) and polling an armed sleep again allocates nothing, so a
//! tooltip hover in/out storm stays allocation-bounded.

use std::alloc::{GlobalAlloc, Layout, System};
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};

struct CountingAlloc;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static COUNTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// SAFETY: forwards every call to `System`; only counts allocations made on the measuring thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(std::cell::Cell::get).unwrap_or(false) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by `System` with `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCS.load(Ordering::Relaxed);
    COUNTING.with(|c| c.set(true));
    let r = f();
    COUNTING.with(|c| c.set(false));
    (r, ALLOCS.load(Ordering::Relaxed) - before)
}

#[test]
fn sleeps_are_allocation_bounded_and_repolls_are_allocation_free() {
    let mut cx = Context::from_waker(Waker::noop());
    // Warm the lazily spawned timer thread and the deadline map.
    {
        let mut s = pin!(nve_timer::sleep_ms(60_000));
        assert!(s.as_mut().poll(&mut cx).is_pending());
    }

    let (ready, zero) = count(|| pin!(nve_timer::sleep_ms(0)).poll(&mut cx));
    assert_eq!(ready, Poll::Ready(()));
    assert!(zero <= 1, "sleep_ms(0) must cost at most its slot: {zero}");

    let mut armed = Box::pin(nve_timer::sleep_ms(60_000));
    let (first, arm) = count(|| armed.as_mut().poll(&mut cx));
    assert!(first.is_pending());
    // std's pthread-backed `Mutex` (macOS) boxes its OS mutex lazily on the first lock.
    assert!(arm <= 1, "the first poll of an existing sleep only publishes the waker: {arm}");
    let (_, repoll) = count(|| {
        for _ in 0..100 {
            assert!(armed.as_mut().poll(&mut cx).is_pending());
        }
    });
    assert_eq!(repoll, 0, "re-polling an armed sleep must not allocate");
    let (_, cancel) = count(|| drop(armed));
    assert_eq!(cancel, 0, "cancelling by drop must not allocate");

    let (_, create) = count(|| drop(nve_timer::sleep_ms(60_000)));
    assert!(create <= 2, "arming costs the slot plus at most one map node: {create}");
}
