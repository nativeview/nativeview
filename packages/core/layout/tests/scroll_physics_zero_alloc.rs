//! Strict `CountingAlloc` zero-allocation guards (`[INV:bench-and-alloc-guards]`) for Tier-1
//! scroll chaining, closed-form scroll physics stepping, and Layer-1 scroll anchoring.

nativeview_test_support::install_counting_allocator!();

use std::hint::black_box;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, ScrollInputKind, ScrollPhysicsProfile, ScrollTouchPhase, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
};

use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

fn build_nested_3_scrollers() -> (NodeStore, LaidOutScene, [NodeId; 3]) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        let outer = tx.create();
        let mid = tx.create();
        let inner = tx.create();
        let leaf = tx.create();

        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(outer)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(outer)
            .axes(ScrollAxes::Both)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Auto);

        tx.edit::<Layout>(mid)
            .width(Length::points(400.0))
            .height(Length::points(900.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(mid)
            .axes(ScrollAxes::Both)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Auto);

        tx.edit::<Layout>(inner)
            .width(Length::points(400.0))
            .height(Length::points(1400.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(inner)
            .axes(ScrollAxes::Both)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Auto);

        tx.edit::<Layout>(leaf)
            .width(Length::points(800.0))
            .height(Length::points(2200.0))
            .flex_shrink(0.0);

        tx.set_children(inner, &[leaf]);
        tx.set_children(mid, &[inner]);
        tx.set_children(outer, &[mid]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        [outer, mid, inner]
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 400.0,
        height: 400.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    (store, scene, ids)
}

#[test]
fn scroll_chain_and_physics_120hz_are_zero_alloc_steady_state() {
    assert_counts_only_this_thread();
    // Positive probe: ensure `count_allocs` observes real heap allocations.
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe > 0, "CountingAlloc failed positive probe");

    let (store, mut scene, [outer, mid, inner]) = build_nested_3_scrollers();

    // Warm up hash map slots, momentum clamped scratch, and rubber-band spring scratch once.
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 200.0);
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -25.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -40.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 30,
        },
    );
    for _ in 0..300 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        if !active {
            break;
        }
    }
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 200.0);

    // Guard 1: Steady-state 3-nested `apply_scroll_chain` -> 0 allocs.
    let (_, chain_allocs) = count_allocs(|| {
        for i in 0..64u64 {
            let phase = match i {
                0 => ScrollTouchPhase::Started,
                63 => ScrollTouchPhase::Ended,
                _ => ScrollTouchPhase::Moved,
            };
            let dy = if i < 32 { 18.0 } else { -24.0 };
            let out = scene.apply_scroll_chain(
                &store,
                inner,
                0.0,
                dy,
                ScrollInputKind::SmoothPixels {
                    phase,
                    timestamp_ms: 1000 + i * 8,
                },
            );
            black_box(out);
        }
    });
    assert_eq!(
        chain_allocs, 0,
        "steady-state nested apply_scroll_chain must perform 0 heap allocs, saw {chain_allocs}"
    );

    // Guard 2: Steady-state 120-frame momentum + boundary impact + spring settle -> 0 allocs.
    assert!(scene.has_active_scroll_physics());
    let (_, step_allocs) = count_allocs(|| {
        for _ in 0..300 {
            let (active, changed) = scene.step_scroll_physics(&store, 1.0 / 120.0);
            black_box((active, changed));
            if !active {
                break;
            }
        }
    });
    assert_eq!(
        step_allocs, 0,
        "steady-state 120 Hz step_scroll_physics must perform 0 heap allocs, saw {step_allocs}"
    );
    assert!(
        !scene.has_active_scroll_physics(),
        "physics must settle to Idle within 2.5s"
    );
}

#[test]
fn scroll_anchor_capture_and_reconcile_1k_is_zero_alloc_steady_state() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, rows) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(480.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(320.0))
            .height(Length::points(480.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let mut kids = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(320.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            kids.push(r);
        }
        tx.set_children(sc, &kids);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, kids)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 320.0,
        height: 480.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 2000.0);
    let _ = scene.reconcile_scroll_offsets(&store);

    // Warm up one height-change commit (above viewport) so anchor capture + reconcile scratch
    // buffers reach steady-state capacity.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rows[10]).height(Length::points(64.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);

    // Steady-state capture_scroll_anchors + reconcile_scroll_offsets must perform 0 allocs
    // (external Taffy relayout runs outside the allocation guard).
    let mut allocs = 0usize;
    for i in 0..32u32 {
        let h = if i % 2 == 0 { 48.0 } else { 72.0 };
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(rows[10]).height(Length::points(h));
            tx.commit_into(&mut changes);
        }
        scene.layout_engine_mut().sync_changes(&store, &changes);
        let (_, cap_allocs) = count_allocs(|| {
            scene.capture_scroll_anchors(&store);
        });
        let vp = scene.viewport();
        let ran = scene.layout_engine_mut().compute_layout_with_interaction(
            &store,
            NodeId::ROOT,
            vp,
            None,
        );
        assert!(ran);
        let (changed_len, rec_allocs) =
            count_allocs(|| scene.reconcile_scroll_offsets(&store).len());
        assert_eq!(changed_len, 1);
        allocs += cap_allocs + rec_allocs;
    }
    assert_eq!(
        allocs, 0,
        "steady-state Layer-1 scroll anchor capture + reconcile must perform 0 heap allocs, saw {allocs}"
    );
}
