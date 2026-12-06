//! The counting allocator counts exactly this thread's granted requests, bytes, live bytes, their
//! peak and largest request, nests, and isolates other threads unless a process window is open.

use std::hint::black_box;

use nativeview_test_support::{
    assert_counts_only_this_thread, count_allocs, measure_allocs, measure_process_allocs,
};

nativeview_test_support::install_counting_allocator!();

#[test]
fn counts_this_threads_allocs_bytes_live_and_largest() {
    let (v, stats) = measure_allocs(|| black_box(Vec::<u8>::with_capacity(100)));
    assert_eq!((stats.allocs, stats.bytes, stats.live_bytes, stats.largest), (1, 100, 100, 100));
    let ((), stats) = measure_allocs(|| drop(v));
    assert_eq!((stats.allocs, stats.bytes, stats.live_bytes), (0, 0, -100));

    let mut grow = Vec::<u8>::with_capacity(8);
    let ((), stats) = measure_allocs(|| grow.reserve_exact(64));
    assert_eq!((stats.allocs, stats.live_bytes, stats.largest), (1, 56, 64));
    let (_, zero) = measure_allocs(|| black_box(1 + 1));
    assert_eq!(zero.allocs + zero.bytes + zero.largest, 0);
}

#[test]
fn nested_windows_keep_the_outer_largest() {
    let ((_, inner), outer) = measure_allocs(|| {
        let big = black_box(vec![0u8; 4096]);
        let inner = measure_allocs(|| black_box(vec![0u8; 8]));
        drop(big);
        inner
    });
    assert_eq!((inner.allocs, inner.largest), (1, 8));
    assert_eq!((outer.allocs, outer.largest), (2, 4096));
    let (_, n) = count_allocs(|| black_box(Box::new(7u64)));
    assert_eq!(n, 1);
}

#[test]
fn peak_live_bytes_is_the_high_water_mark_above_the_window_start() {
    let held = black_box(vec![0u8; 4096]);
    let ((), stats) = measure_allocs(|| {
        drop(black_box(vec![0u8; 1000]));
        let small = black_box(vec![0u8; 300]);
        drop(small);
    });
    assert_eq!((stats.peak_live_bytes, stats.live_bytes), (1000, 0));
    // Freeing memory older than the window never makes the peak negative.
    let ((), freed) = measure_allocs(|| drop(held));
    assert_eq!((freed.peak_live_bytes, freed.live_bytes), (0, -4096));
}

#[test]
fn nested_windows_keep_the_outer_peak() {
    let ((_, inner), outer) = measure_allocs(|| {
        drop(black_box(vec![0u8; 2048]));
        let kept = black_box(vec![0u8; 100]);
        let inner = measure_allocs(|| drop(black_box(vec![0u8; 500])));
        drop(kept);
        inner
    });
    assert_eq!(inner.peak_live_bytes, 500);
    assert_eq!(outer.peak_live_bytes, 2048);
}

#[test]
fn other_threads_are_isolated_unless_a_process_window_is_open() {
    assert_counts_only_this_thread();
    let ((), stats) = measure_process_allocs(|| {
        std::thread::scope(|s| {
            s.spawn(|| black_box(vec![0u8; 1 << 20]));
        });
    });
    assert!(stats.largest >= 1 << 20, "{stats:?}");
    assert!(stats.peak_live_bytes >= 1 << 20, "{stats:?}");
    assert!(stats.allocs >= 1);

    // Windows share one set of counters: an overlapping one panics, and the outer window still
    // closes when its closure unwinds, so the next window opens normally. (Kept in this one test:
    // a parallel test with its own window would be the very overlap this rejects.)
    let nested = std::panic::catch_unwind(|| measure_process_allocs(|| measure_process_allocs(|| ())));
    let message = nested.expect_err("a nested window must panic");
    #[expect(clippy::disallowed_methods, reason = "a panic payload is a type-erased boundary")]
    let message = message.downcast_ref::<&str>().copied().unwrap_or_default();
    assert!(message.contains("windows overlap"), "{message}");
    let ((), after) = measure_process_allocs(|| ());
    assert_eq!(after.allocs, 0, "{after:?}");
}
