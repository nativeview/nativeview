//! CountingAlloc 0-allocation proofs (`[INV:zero-alloc-signal-update]`).
//!
//! Proves **0 heap allocations** in steady state for:
//! 1. Subscribed `Signal<u64>::set` + `Effect` flush
//! 2. Subscribed `Signal<String>::set_str` (within size class) + `Effect` flush
//! 3. `Trigger::notify` + subscribed `Effect` flush
//! 4. Push-Pull `Memo` diamond update + `Effect` flush
//! 5. `SharedAtomBridge::sync_dirty()` clean tick AND dirty tick + `Effect` flush

nativeview_test_support::install_counting_allocator!();

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{
    create_effect, flush, use_shared_signal, FlushMode, Memo, ReactiveRuntime, ScopeId,
    SharedAtomBridge, SharedSignal, Signal, Trigger,
};
use nativeview_test_support::measure_allocs;

#[test]
fn subscribed_signal_set_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (sig, sink) = rt.run(|| {
        let sig = Signal::new(0u64);
        let sink = Rc::new(Cell::new(0u64));
        let s_c = Rc::clone(&sink);
        create_effect(move || {
            s_c.set(sig.get());
        });
        flush();
        // Warm up steady state once so all Vec capacities are primed.
        sig.set(1);
        flush();
        (sig, sink)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for i in 2..102u64 {
                sig.set(i);
                flush();
            }
        });
    });

    assert_eq!(sink.get(), 101);
    assert_eq!(
        stats.allocs, 0,
        "subscribed Signal::set + Effect flush must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn subscribed_flat_string_set_str_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (sig, len_sink) = rt.run(|| {
        let sig = Signal::new(String::from("hello_world"));
        let len_sink = Rc::new(Cell::new(0usize));
        let l_c = Rc::clone(&len_sink);
        create_effect(move || {
            sig.with_view(|s: &str| l_c.set(s.len()));
        });
        flush();
        sig.set_str("warmed_up!");
        flush();
        (sig, len_sink)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for _ in 0..50 {
                sig.set_str("alpha_1234");
                flush();
                sig.set_str("beta_56789");
                flush();
            }
        });
    });

    assert_eq!(len_sink.get(), 10);
    assert_eq!(
        stats.allocs, 0,
        "Signal<String>::set_str (same size class) + with_view Effect must be 0 allocs, got {stats:?}"
    );
}

#[test]
fn trigger_notify_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (trig, hits) = rt.run(|| {
        let trig = Trigger::new();
        let hits = Rc::new(Cell::new(0u64));
        for _ in 0..4 {
            let h = Rc::clone(&hits);
            create_effect(move || {
                trig.track();
                h.set(h.get() + 1);
            });
        }
        flush();
        trig.notify();
        flush();
        (trig, hits)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for _ in 0..100 {
                trig.notify();
                flush();
            }
        });
    });

    assert_eq!(hits.get(), 4 * 102);
    assert_eq!(
        stats.allocs, 0,
        "Trigger::notify + 4 inline subscribers Effect flush must be 0 allocs, got {stats:?}"
    );
}

#[test]
fn push_pull_memo_diamond_and_effect_flush_is_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (root, out) = rt.run(|| {
        let root = Signal::new(1i64);
        let left = Memo::new(move || root.get() * 2);
        let right = Memo::new(move || root.get() + 5);
        let combined = Memo::new(move || left.get() + right.get());
        let out = Rc::new(Cell::new(0i64));
        let o_c = Rc::clone(&out);
        create_effect(move || {
            o_c.set(combined.get());
        });
        flush();
        root.set(2);
        flush();
        (root, out)
    });

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for v in 3..53i64 {
                root.set(v);
                flush();
            }
        });
    });

    assert_eq!(out.get(), 52 * 2 + (52 + 5));
    assert_eq!(
        stats.allocs, 0,
        "Push-Pull Memo diamond + Effect flush must be 0 allocs, got {stats:?}"
    );
}

#[test]
fn shared_atom_clean_and_dirty_tick_are_zero_alloc() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let bridge = SharedAtomBridge::new(SurfaceId::new(7, 0));
    let shared = SharedSignal::new(0u64);
    let sink = Rc::new(Cell::new(0u64));

    rt.run(|| {
        bridge.install_in_scope(ScopeId::ROOT);
        let h = use_shared_signal(&shared);
        let s_c = Rc::clone(&sink);
        create_effect(move || {
            s_c.set(h.get());
        });
        flush();
        // Prime steady state.
        shared.set(1);
        bridge.sync_dirty();
        flush();
    });

    // 1. Clean tick = 0 allocs!
    let (changed, clean_stats) = measure_allocs(|| {
        let mut any = false;
        for _ in 0..1000 {
            any |= bridge.sync_dirty();
        }
        any
    });
    assert!(!changed);
    assert_eq!(
        clean_stats.allocs, 0,
        "SharedAtomBridge clean tick must be 0 allocs, got {clean_stats:?}"
    );

    // 2. Dirty tick + Effect flush = 0 allocs!
    let (_, dirty_stats) = measure_allocs(|| {
        rt.run(|| {
            for v in 2..52u64 {
                shared.set(v);
                assert!(bridge.sync_dirty());
                flush();
            }
        });
    });
    assert_eq!(sink.get(), 51);
    assert_eq!(
        dirty_stats.allocs, 0,
        "SharedAtomBridge dirty tick + Effect flush must be 0 allocs, got {dirty_stats:?}"
    );

    bridge.clear_for_drop();
}
