//! Zero-allocation steady-state clean-frame and paint-only verification for [`YogaLayoutEngine`]
//! with positive + cross-thread `CountingAlloc` isolation probes.

#[path = "support/require_yoga.rs"]
mod require_yoga;

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::cell::Cell;
use std::hint::{black_box, spin_loop};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nve_engine::Viewport;
use nve_layout::StoreLayoutEngine;
use nve_layout_yoga::YogaLayoutEngine;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{
    Layout, Overlay, OverlayFlags, OverlayLayer, TextContent, Typography, Visual,
};
use require_yoga::require_yoga_or_skip;

struct CountingAlloc;

thread_local! {
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[inline(always)]
fn bump() {
    let _ = THREAD_ALLOCS.try_with(|n| n.set(n.get().wrapping_add(1)));
}

// SAFETY: Delegates verbatim to `std::alloc::System` while counting allocations on this thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        bump();
        // SAFETY: Forwards unmodified layout to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: AllocLayout) -> *mut u8 {
        bump();
        // SAFETY: Forwards unmodified layout to `System::alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        // SAFETY: Forwards matching pointer and layout to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: Forwards unmodified arguments to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[inline]
fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = THREAD_ALLOCS.with(Cell::get);
    let out = f();
    let after = THREAD_ALLOCS.with(Cell::get);
    (out, after.wrapping_sub(before))
}

#[test]
fn counting_alloc_positive_and_thread_isolation_probe() {
    let deadline = Instant::now() + Duration::from_secs(10);
    let (_, own) = count_allocs(|| black_box(Vec::<u64>::with_capacity(32)));
    assert!(
        own >= 1,
        "CountingAlloc must observe measuring-thread allocations"
    );

    const WORKER_ALLOCS: usize = 1_000;
    let go = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let worker_allocs = Arc::new(AtomicUsize::new(0));
    let worker = {
        let (go, stop, worker_allocs) = (
            Arc::clone(&go),
            Arc::clone(&stop),
            Arc::clone(&worker_allocs),
        );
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
    assert!(worker.join().is_ok());
    assert!(worker_allocs.load(Ordering::Acquire) >= WORKER_ALLOCS);
    assert_eq!(
        during, 0,
        "cross-thread allocations must not leak into this thread's count"
    );
}

#[test]
fn yoga_steady_state_clean_and_paint_only_frames_are_zero_alloc() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 2.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, label) = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(240.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(card).opacity(1.0);
        let label = tx.create();
        tx.edit::<TextContent>(label).text("Zero-alloc Yoga frame");
        tx.edit::<Typography>(label)
            .color(Rgba::BLACK)
            .font_size(16.0);
        tx.set_children(card, &[label]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, label)
    };

    assert_steady_state_zero_alloc(&mut store, &changes, card, label, vp);
}

/// Open and closed top-layer overlays must not reintroduce per-frame hoisting scans/allocations:
/// the O(N) hoist reconcile runs only when overlay rows, `display` or box topology change.
#[test]
fn yoga_steady_state_frames_with_open_and_closed_overlays_are_zero_alloc() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, label) = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(card).opacity(1.0);
        let label = tx.create();
        tx.edit::<TextContent>(label).text("Overlay host");
        tx.edit::<Typography>(label)
            .color(Rgba::BLACK)
            .font_size(14.0);
        let open_ov = tx.create();
        tx.edit::<Layout>(open_ov)
            .width(Length::points(200.0))
            .height(Length::points(90.0));
        tx.edit::<Overlay>(open_ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        let closed_ov = tx.create();
        tx.edit::<Layout>(closed_ov)
            .width(Length::points(160.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(closed_ov).layer(OverlayLayer::Popover);
        tx.set_children(card, &[label, open_ov, closed_ov]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, label)
    };
    assert_steady_state_zero_alloc(&mut store, &changes, card, label, vp);
}

/// Lays out `changes`, warms one paint-only commit, then asserts 32 clean frames and 32
/// paint-only frames perform 0 heap allocations.
fn assert_steady_state_zero_alloc(
    store: &mut NodeStore,
    changes: &ChangeSet,
    card: NodeId,
    label: NodeId,
    vp: Viewport,
) {
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga available");
    yoga.sync_changes(store, changes);
    assert!(yoga.compute_layout(store, NodeId::ROOT, vp));

    // Warm one paint-only commit so `ChangeSet` scratch buffers reach steady capacity.
    let mut paint_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).opacity(0.75);
        tx.edit::<Typography>(label).color(Rgba::WHITE);
        tx.commit_into(&mut paint_changes);
    }
    yoga.sync_changes(store, &paint_changes);
    assert!(!yoga.compute_layout(store, NodeId::ROOT, vp));

    let empty = ChangeSet::default();
    let (_, clean_allocs) = count_allocs(|| {
        for _ in 0..32 {
            yoga.sync_changes(store, &empty);
            assert!(!yoga.compute_layout(store, NodeId::ROOT, vp));
        }
    });
    assert_eq!(
        clean_allocs, 0,
        "clean Yoga frames must perform 0 heap allocations"
    );

    let (_, paint_allocs) = count_allocs(|| {
        for i in 0..32u32 {
            {
                let mut tx = store.tx();
                tx.edit::<Visual>(card)
                    .opacity(if i.is_multiple_of(2) { 0.5 } else { 0.9 });
                tx.edit::<Typography>(label).color(if i.is_multiple_of(2) {
                    Rgba::BLACK
                } else {
                    Rgba::WHITE
                });
                tx.commit_into(&mut paint_changes);
            }
            yoga.sync_changes(store, &paint_changes);
            assert!(!yoga.compute_layout(store, NodeId::ROOT, vp));
        }
    });
    assert_eq!(
        paint_allocs, 0,
        "paint-only Visual::opacity + Typography::color Yoga frames must perform 0 heap allocations"
    );
}

/// Open -> close -> open, structural (insert / remove a sibling), and leaf `display` toggles
/// next to a closed overlay: every frame (sync + layout) allocates 0 times once warm, the
/// `TopLayerIndex` recomputes only for frames that can change the hoisted set, and only those
/// re-attach hoisted overlays.
#[test]
fn yoga_overlay_open_close_structural_and_display_toggle_frames_are_zero_alloc() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (list, rows, with_spare, host, menu, popover) = {
        let mut tx = store.tx();
        let list = tx.create();
        let rows: Vec<NodeId> = (0..16)
            .map(|_| {
                let row = tx.create();
                tx.edit::<Layout>(row)
                    .width(Length::points(200.0))
                    .height(Length::points(20.0));
                row
            })
            .collect();
        let spare = tx.create();
        tx.edit::<Layout>(spare).height(Length::points(20.0));
        let host = tx.create();
        let menu = tx.create();
        tx.edit::<Overlay>(menu).layer(OverlayLayer::Menu);
        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.set_children(host, &[menu, popover]);
        tx.set_children(list, &rows);
        tx.set_children(NodeId::ROOT, &[list, host]);
        tx.commit_into(&mut changes);
        let mut with_spare = rows.clone();
        with_spare.push(spare);
        (list, rows, with_spare, host, menu, popover)
    };
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga available");
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(yoga.top_layer().hoisted(), &[popover]);

    // Commits `edit` (unmeasured) and returns the allocations of sync + layout.
    let mut frame = |yoga: &mut YogaLayoutEngine,
                     edit: &mut dyn FnMut(&mut nve_store::Transaction<'_>)| {
        let mut tx = store.tx();
        edit(&mut tx);
        tx.commit_into(&mut changes);
        let (ran, allocs) = count_allocs(|| {
            yoga.sync_changes(&store, &changes);
            yoga.compute_layout(&store, NodeId::ROOT, vp)
        });
        assert!(ran, "every lane frame must run a Yoga pass");
        (allocs, yoga.layout_of(rows[4]).map(|r| r.y))
    };
    // 4 warm-up frames, then 16 measured frames that must allocate 0 times.
    let mut lane = |yoga: &mut YogaLayoutEngine,
                    name: &str,
                    edit: &mut dyn FnMut(u32, &mut nve_store::Transaction<'_>)| {
        for i in 0..20u32 {
            let (allocs, _) = frame(yoga, &mut |tx| edit(i, tx));
            if i >= 4 {
                assert_eq!(allocs, 0, "{name} frame {i} allocated {allocs} times");
            }
        }
    };

    let (recomputes, reattach) = (
        yoga.top_layer().recompute_count(),
        yoga.hoist_reconcile_count(),
    );
    lane(&mut yoga, "open/close", &mut |i, tx| {
        let opts = if i % 2 == 0 {
            OverlayFlags::OPEN
        } else {
            OverlayFlags::empty()
        };
        tx.edit::<Overlay>(menu).options(opts);
    });
    assert_eq!(yoga.top_layer().recompute_count(), recomputes + 20);
    assert_eq!(
        yoga.hoist_reconcile_count(),
        reattach + 20,
        "each open/close re-attaches once"
    );
    assert_eq!(
        yoga.top_layer().hoisted(),
        &[popover],
        "the 20th frame closed the menu"
    );

    let (recomputes, reattach) = (
        yoga.top_layer().recompute_count(),
        yoga.hoist_reconcile_count(),
    );
    lane(&mut yoga, "structural", &mut |i, tx| {
        tx.set_children(list, if i % 2 == 0 { &with_spare } else { &rows });
    });
    assert_eq!(
        yoga.top_layer().recompute_count(),
        recomputes,
        "`list` is no overlay ancestor"
    );
    assert_eq!(yoga.hoist_reconcile_count(), reattach);

    let leaf = rows[3];
    lane(&mut yoga, "display toggle", &mut |i, tx| {
        let display = if i % 2 == 0 {
            nve_tables::tables::Display::None
        } else {
            nve_tables::tables::Display::Flex
        };
        tx.edit::<Layout>(leaf).display(display);
    });
    assert_eq!(
        yoga.top_layer().recompute_count(),
        recomputes,
        "leaf toggle skips the index"
    );
    assert_eq!(
        yoga.hoist_reconcile_count(),
        reattach,
        "leaf toggle skips hoist re-attachment"
    );

    // Positive control: hiding the overlays' ancestor recomputes and re-attaches.
    let (_, _) = frame(&mut yoga, &mut |tx| {
        tx.edit::<Layout>(host)
            .display(nve_tables::tables::Display::None);
    });
    assert_eq!(yoga.top_layer().recompute_count(), recomputes + 1);
    assert_eq!(yoga.hoist_reconcile_count(), reattach + 1);
    assert!(yoga.top_layer().hoisted().is_empty());
}
