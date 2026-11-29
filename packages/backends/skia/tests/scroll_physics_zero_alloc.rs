//! Strict `CountingAlloc` zero-allocation guard (`[INV:bench-and-alloc-guards]`) proving
//! `SkiaBackend::{apply_scroll_chain, step_scroll_physics}` + `CompositorScene::update_scroll`
//! perform **0 heap allocations** in steady state across 120 Hz momentum & rubber-band spring ticks.

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_abi::SurfaceId;
use nve_backend_skia::SkiaBackend;
use nve_engine::{StoreBackend, Viewport};
use nve_layout::{ScrollInputKind, ScrollPhysicsProfile, ScrollTouchPhase};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{FlexDirection, Layout, Position, Scroll, ScrollAxes, Visual};

struct CountingAlloc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

// SAFETY: Delegates directly to `System`; `try_with` guards against TLS teardown panics.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Forwarding unchanged `layout` to the global `System` allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        // SAFETY: Caller guarantees `ptr`/`layout` came from `System.alloc`/`realloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        if COUNTING.try_with(Cell::get).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: Caller guarantees `ptr`/`layout`/`new_size` uphold `GlobalAlloc::realloc` invariants.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn measure_allocs<F: FnOnce()>(f: F) -> usize {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    let _ = COUNTING.try_with(|c| c.set(true));
    f();
    let _ = COUNTING.try_with(|c| c.set(false));
    ALLOC_COUNT.load(Ordering::SeqCst)
}

#[test]
fn skia_scroll_physics_and_compositor_update_are_zero_alloc_steady_state() {
    let probe = measure_allocs(|| {
        black_box(vec![1u8; 64]);
    });
    assert!(probe > 0);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 400.0,
            scale_factor: 1.0,
        },
    );
    backend.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    backend.set_scroll_synthetic_momentum(true);

    let scroller = {
        let mut tx = store.tx();
        let sc = tx.create();
        let sticky = tx.create();
        let tall = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(400.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(320.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).bounce(true);
        tx.edit::<Layout>(sticky)
            .width(Length::points(320.0))
            .height(Length::points(40.0))
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(sticky).background(Rgba::rgb(20, 30, 40));
        tx.edit::<Layout>(tall)
            .width(Length::points(320.0))
            .height(Length::points(2400.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(tall).background(Rgba::rgb(240, 240, 240));
        tx.set_children(sc, &[sticky, tall]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    backend.commit(&store, &changes).unwrap();

    // Warm up scroll HashMap, clamped scratch, momentum scratch, and rubber-band spring once.
    let _ = backend.set_scroll_offset(&store, scroller, 0.0, 200.0);
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        -25.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        -35.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 30,
        },
    );
    for _ in 0..300 {
        let (active, _) = backend.step_scroll_physics(&store, 1.0 / 120.0);
        if !active {
            break;
        }
    }

    // Measure steady-state drag + release + 120 Hz momentum/impact/rubber-band settle + compositor patch.
    let allocs = measure_allocs(|| {
        let _ = backend.set_scroll_offset(&store, scroller, 0.0, 200.0);
        let _ = backend.apply_scroll_chain(
            &store,
            scroller,
            0.0,
            -25.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 100,
            },
        );
        let _ = backend.apply_scroll_chain(
            &store,
            scroller,
            0.0,
            -35.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 116,
            },
        );
        let _ = backend.apply_scroll_chain(
            &store,
            scroller,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 120,
            },
        );
        for _ in 0..300 {
            let (active, vis) = backend.step_scroll_physics(&store, 1.0 / 120.0);
            black_box((active, vis));
            if !active {
                break;
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state SkiaBackend scroll physics + CompositorScene::update_scroll must perform 0 heap allocs, saw {allocs}"
    );
    assert!(!backend.needs_next_frame());

    // Regression guard (P1 #4): cached fast-path `set_scroll_offset` on a rubber-banded container
    // cancels active physics and clears `ScrollPropertyNode` overscroll immediately.
    let _ = backend.set_scroll_offset(&store, scroller, 0.0, 0.0);
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        -60.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 500,
        },
    );
    assert!(backend.scroll_overscroll(scroller).1 < -5.0);
    let _ = backend.set_scroll_offset(&store, scroller, 0.0, 0.0);
    assert_eq!(backend.scroll_overscroll(scroller).1, 0.0);
    assert!(!backend.has_active_scroll_physics());
}
