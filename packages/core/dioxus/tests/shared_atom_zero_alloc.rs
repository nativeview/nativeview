//! Per-thread `CountingAlloc` zero-allocation guard for `SharedAtom<T>` cross-surface wake
//! dispatch (`[INV:cross-surface-reactive-wake]`, `[INV:bench-and-alloc-guards]`).

use std::hint::black_box;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_dioxus::{SharedAtom, SharedAtomBridge};
use nativeview_engine::WakeBridge;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static HOT_ATOM: SharedAtom<u64> = SharedAtom::new(|| 0);

#[test]
fn shared_atom_wake_dispatch_up_to_32_subscribers_is_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    // Attach 16 subscribed surfaces (well within the 32-slot stack wake fan-out buffer).
    let mut bridges = Vec::with_capacity(16);
    let mut wakes = Vec::with_capacity(16);
    let mut counts = Vec::with_capacity(16);
    let mut gens = Vec::with_capacity(16);
    for i in 1..=16u32 {
        let count = Arc::new(AtomicUsize::new(0));
        let wake = Arc::new(WakeBridge::new());
        let count_c = count.clone();
        wake.set_sink(Arc::new(move || {
            count_c.fetch_add(1, Ordering::Relaxed);
        }));
        let bridge = SharedAtomBridge::new(SurfaceId::new(i, 0));
        bridge.set_wake_bridge(Some(wake.clone()));
        let pending_gen = Arc::new(AtomicU64::new(0));
        HOT_ATOM.subscribe_bridge(&bridge, pending_gen.clone());
        wakes.push(wake);
        counts.push(count);
        gens.push(pending_gen);
        bridges.push(bridge);
    }

    // Warm up once before measuring steady-state zero-alloc fan-out.
    HOT_ATOM.set(1);
    for wake in &wakes {
        wake.take_pending();
    }

    let (_, allocs) = count_allocs(|| {
        for i in 0..256u64 {
            HOT_ATOM.set(black_box(i));
            for wake in &wakes {
                black_box(wake.take_pending());
            }
            HOT_ATOM.with_mut(|v| *v = v.wrapping_add(1));
            for wake in &wakes {
                black_box(wake.take_pending());
            }
        }
    });

    assert_eq!(
        allocs, 0,
        "SharedAtom::set / with_mut wake fan-out across 16 subscribers must allocate 0 bytes, saw {allocs}"
    );
    for count in &counts {
        assert!(count.load(Ordering::Relaxed) >= 512);
    }
    for gen_cell in &gens {
        assert!(gen_cell.load(Ordering::Relaxed) >= 512);
    }
    drop(bridges);
}
