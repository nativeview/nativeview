//! Strict `CountingAlloc` zero-allocation guards for `nativeview-layout`'s Visual Layout Inspector:
//!
//! 1. **Disabled (default)**: `TaffyStoreLayout::box_edges_capacity() == 0`, `box_edges_of == None`,
//!    and steady-state commits + `compute_layout` perform **0 heap allocations**.
//! 2. **Exact Taffy capture**: `set_capture_box_edges(true)` captures exact resolved `margin: auto`,
//!    percentage padding, and `Visual::border_width`, and turning capture OFF shrinks capacity back
//!    to `0`.
//! 3. **Enabled steady-state heat tracker**: 64 dirty + paint re-emits + `decay_frame` perform
//!    **0 heap allocations** after warm-up.
//!
//! Run with `--test-threads=1`.

nativeview_test_support::install_counting_allocator!();
#[allow(dead_code)]
#[path = "support/hoisted_tree.rs"]
mod hoisted_tree;

use nativeview_test_support::count_allocs;
use hoisted_tree::{build_hoisted_tree, commit_paint_frame, VIEWPORT};
use nativeview_engine::Viewport;
use nativeview_layout::{InspectorHeatTracker, SceneDirtyKind, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{core_realization_order, FlexDirection, Layout, Visual};

#[test]
fn taffy_box_edges_disabled_zero_alloc_and_zero_capacity() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let tree = build_hoisted_tree(&mut store, &mut changes);

    layout.sync_changes(&store, &changes);
    layout.compute_layout(&store, NodeId::ROOT, VIEWPORT);
    assert!(!layout.capture_box_edges());
    assert_eq!(layout.box_edges_capacity(), 0);
    assert!(layout.box_edges_of(tree.cards[0]).is_none());

    for i in 0..8 {
        commit_paint_frame(&mut store, &mut changes, &tree, i);
        layout.sync_changes(&store, &changes);
        assert!(!layout.compute_layout(&store, NodeId::ROOT, VIEWPORT));
    }

    let (_, allocs) = count_allocs(|| {
        for i in 8..208 {
            commit_paint_frame(&mut store, &mut changes, &tree, i);
            layout.sync_changes(&store, &changes);
            assert!(!layout.compute_layout(&store, NodeId::ROOT, VIEWPORT));
        }
    });
    assert_eq!(allocs, 0, "disabled inspector must cause 0 allocations");
    assert_eq!(layout.box_edges_capacity(), 0);
}

#[test]
fn taffy_box_edges_captures_margin_auto_and_shrinks_on_disable() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let vp = Viewport {
        width: 400.0,
        height: 200.0,
        scale_factor: 1.0,
    };

    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .height(Length::points(80.0))
            .margin_top(Length::points(12.0))
            .margin_bottom(Length::points(10.0))
            .margin_left(Length::AUTO)
            .margin_right(Length::AUTO)
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(14.0))
            .padding_bottom(Length::points(6.0))
            .padding_left(Length::points(10.0));
        tx.edit::<Visual>(card).border_width(2.0);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        card
    };

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(layout.box_edges_capacity(), 0);
    assert!(layout.box_edges_of(card).is_none());

    // Turn ON -> next compute_layout populates exact Taffy resolved margin: auto (100px each side).
    layout.set_capture_box_edges(true);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));
    let rect = layout.layout_of(card).expect("card rect");
    assert_eq!(rect.x, 100.0);
    assert_eq!(rect.y, 12.0);
    assert_eq!(rect.width, 200.0);
    assert_eq!(rect.height, 80.0);

    let edges = layout.box_edges_of(card).expect("captured Taffy edges");
    assert_eq!(edges.margin, [12.0, 100.0, 10.0, 100.0]);
    assert_eq!(edges.border, [2.0, 2.0, 2.0, 2.0]);
    assert_eq!(edges.padding, [8.0, 14.0, 6.0, 10.0]);
    assert_eq!(edges.margin_box(rect).x, 0.0);
    assert_eq!(edges.margin_box(rect).width, 400.0);
    assert_eq!(edges.content_box(rect).width, 200.0 - 4.0 - 24.0);
    assert_eq!(edges.content_box(rect).height, 80.0 - 4.0 - 14.0);

    // Turn OFF -> clears & shrinks capacity back to 0 B.
    layout.set_capture_box_edges(false);
    assert_eq!(layout.box_edges_capacity(), 0);
    assert!(layout.box_edges_of(card).is_none());
}

#[test]
fn heat_tracker_steady_state_64_flashes_zero_allocs() {
    let mut tracker = InspectorHeatTracker::new();
    let ids: Vec<NodeId> = (1..=64u32).map(|i| NodeId::new(i, 1)).collect();
    tracker.ensure_capacity(128);

    // Warm up
    tracker.begin_commit(128, SceneDirtyKind::PaintOnly);
    for &id in &ids {
        tracker.record_dirty(id, SceneDirtyKind::PaintOnly);
        tracker.record_paint_reemit(id, SceneDirtyKind::PaintOnly);
    }
    while tracker.decay_frame() {}

    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            tracker.begin_commit(128, SceneDirtyKind::PaintOnly);
            for &id in &ids {
                tracker.record_dirty(id, SceneDirtyKind::PaintOnly);
                tracker.record_paint_reemit(id, SceneDirtyKind::PaintOnly);
            }
            for _ in 0..20 {
                let _ = tracker.decay_frame();
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "InspectorHeatTracker steady-state 64-flash cycle must allocate 0 bytes"
    );
    assert!(!tracker.needs_next_frame());
}
