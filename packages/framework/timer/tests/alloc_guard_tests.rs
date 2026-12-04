//! `CountingAlloc` guards for `nativeview-timer`: a sleep costs one shared slot allocation (plus at most
//! one deadline-map node while armed) and polling an armed sleep again allocates nothing, so a
//! tooltip hover in/out storm stays allocation-bounded.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn sleeps_are_allocation_bounded_and_repolls_are_allocation_free() {
    let mut cx = Context::from_waker(Waker::noop());
    // Warm the lazily spawned timer thread and the deadline map.
    {
        let mut s = pin!(nativeview_timer::sleep_ms(60_000));
        assert!(s.as_mut().poll(&mut cx).is_pending());
    }

    let (ready, zero) = count_allocs(|| pin!(nativeview_timer::sleep_ms(0)).poll(&mut cx));
    assert_eq!(ready, Poll::Ready(()));
    assert!(zero <= 1, "sleep_ms(0) must cost at most its slot: {zero}");

    let mut armed = Box::pin(nativeview_timer::sleep_ms(60_000));
    let (first, arm) = count_allocs(|| armed.as_mut().poll(&mut cx));
    assert!(first.is_pending());
    // std's pthread-backed `Mutex` (macOS) boxes its OS mutex lazily on the first lock.
    assert!(arm <= 1, "the first poll of an existing sleep only publishes the waker: {arm}");
    let (_, repoll) = count_allocs(|| {
        for _ in 0..100 {
            assert!(armed.as_mut().poll(&mut cx).is_pending());
        }
    });
    assert_eq!(repoll, 0, "re-polling an armed sleep must not allocate");
    let (_, cancel) = count_allocs(|| drop(armed));
    assert_eq!(cancel, 0, "cancelling by drop must not allocate");

    let (_, create) = count_allocs(|| drop(nativeview_timer::sleep_ms(60_000)));
    assert!(create <= 2, "arming costs the slot plus at most one map node: {create}");
}
