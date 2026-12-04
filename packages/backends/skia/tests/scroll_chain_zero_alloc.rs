//! Strict `CountingAlloc` zero-allocation guard (`[INV:bench-and-alloc-guards]`) proving
//! `SkiaBackend::{apply_scroll_chain, step_scroll_physics}` + `CompositorScene::update_scroll`
//! perform **0 heap allocations** in steady state with the default `InstantScrollPhysics` engine.

use std::hint::black_box;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::{ScrollInputKind, ScrollTouchPhase};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Layout, Position, Scroll, ScrollAxes, Visual};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn skia_instant_scroll_chain_and_compositor_update_are_zero_alloc_steady_state() {
    let ((), probe) = count_allocs(|| {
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
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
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

    // Warm up scroll HashMap and compositor scroll scratch once.
    let _ = backend.set_scroll_offset(&store, scroller, 0.0, 200.0);
    let _ = backend.apply_scroll_chain(&store, scroller, 0.0, 40.0, ScrollInputKind::Instant);

    let ((), allocs) = count_allocs(|| {
        for i in 0..64u64 {
            let dy = if i % 2 == 0 { 24.0 } else { -24.0 };
            let out = backend.apply_scroll_chain(
                &store,
                scroller,
                0.0,
                dy,
                ScrollInputKind::SmoothPixels {
                    phase: ScrollTouchPhase::Moved,
                    timestamp_ms: 100 + i * 8,
                },
            );
            black_box(out);
            black_box(backend.step_scroll_physics(&store, 1.0 / 120.0));
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state SkiaBackend instant scroll chain + CompositorScene::update_scroll must perform 0 heap allocs, saw {allocs}"
    );
    assert!(!backend.needs_next_frame());
}
