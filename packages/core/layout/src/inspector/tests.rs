//! Unit tests for [`super::inspector`] data model, box-edge derivations, and heat decay.

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Direction, Layout};

#[cfg(feature = "taffy")]
use crate::TaffyStoreLayout;

use super::{
    CompactEdges, DEFAULT_FLASH_TTL, InspectorFlags, InspectorHeatTracker, LayoutWarningFlags,
    MAX_FLASH_RECTS, ResolvedBoxEdges, SceneDirtyKind, compute_layout_warnings, margin_edge_bands,
    resolve_fallback_box_edges,
};

#[test]
fn flags_bitops_and_truncation() {
    let f = InspectorFlags::BOX_MODEL | InspectorFlags::PICKER_MODE;
    assert!(f.is_enabled());
    assert!(f.contains(InspectorFlags::BOX_MODEL));
    assert!(!f.contains(InspectorFlags::PAINT_FLASHES));
    assert_eq!(f.toggle(InspectorFlags::PICKER_MODE), InspectorFlags::BOX_MODEL);
    assert_eq!(InspectorFlags::from_bits_truncate(0xFF), InspectorFlags::ALL);
    assert!(InspectorFlags::NONE.is_empty());
}

#[test]
fn resolved_box_edges_derives_exact_rings_and_clamps_negatives() {
    let border_box = LayoutRect {
        x: 20.0,
        y: 30.0,
        width: 100.0,
        height: 60.0,
    };
    let edges = ResolvedBoxEdges {
        margin: [10.0, 12.0, 8.0, 6.0],
        border: [2.0, 2.0, 2.0, 2.0],
        padding: [4.0, 8.0, 6.0, 10.0],
        content_w: 78.0,
        content_h: 46.0,
    };
    assert_eq!(
        edges.margin_box(border_box),
        LayoutRect {
            x: 14.0,
            y: 20.0,
            width: 118.0,
            height: 78.0,
        }
    );
    assert_eq!(
        edges.padding_box(border_box),
        LayoutRect {
            x: 22.0,
            y: 32.0,
            width: 96.0,
            height: 56.0,
        }
    );
    assert_eq!(
        edges.content_box(border_box),
        LayoutRect {
            x: 32.0,
            y: 36.0,
            width: 78.0,
            height: 46.0,
        }
    );

    let oversized = ResolvedBoxEdges {
        margin: [-200.0, 0.0, 0.0, 0.0],
        border: [100.0, 100.0, 100.0, 100.0],
        padding: [50.0, 50.0, 50.0, 50.0],
        content_w: 0.0,
        content_h: 0.0,
    };
    assert_eq!(oversized.margin_box(border_box).height, 0.0);
    assert_eq!(oversized.padding_box(border_box).width, 0.0);
    assert_eq!(oversized.content_box(border_box).width, 0.0);
}

#[test]
fn heat_tracker_caps_flashes_and_decays_to_idle() {
    let mut tracker = InspectorHeatTracker::new();
    tracker.begin_commit(512, SceneDirtyKind::PaintOnly);
    for i in 1..=300u32 {
        let id = NodeId::new(i, 1);
        tracker.record_dirty(id, SceneDirtyKind::PaintOnly);
        tracker.record_paint_reemit(id, SceneDirtyKind::PaintOnly);
    }
    assert_eq!(tracker.active_flashes().len(), MAX_FLASH_RECTS);
    assert!(tracker.needs_next_frame());
    assert_eq!(
        tracker.heat_of(NodeId::new(299, 1)).unwrap().dirty_commits,
        1
    );

    for _ in 0..(DEFAULT_FLASH_TTL - 1) {
        assert!(tracker.decay_frame());
    }
    assert!(!tracker.decay_frame());
    assert!(!tracker.needs_next_frame());
    assert!(tracker.active_flashes().is_empty());
}

#[test]
fn heat_tracker_handles_generation_recycle_and_removal() {
    let mut tracker = InspectorHeatTracker::new();
    let old_id = NodeId::new(5, 1);
    let new_id = NodeId::new(5, 2);
    tracker.begin_commit(16, SceneDirtyKind::LayoutOrTree);
    tracker.record_dirty(old_id, SceneDirtyKind::LayoutOrTree);
    assert_eq!(tracker.active_flashes(), &[old_id]);

    tracker.record_dirty(new_id, SceneDirtyKind::CompositeOnly);
    assert_eq!(tracker.active_flashes(), &[new_id]);
    assert!(tracker.heat_of(old_id).is_none());
    let h = tracker.heat_of(new_id).expect("new generation present");
    assert_eq!(h.dirty_commits, 1);
    assert_eq!(h.last_kind, SceneDirtyKind::CompositeOnly.as_u8());

    tracker.record_removed(new_id);
    assert!(tracker.active_flashes().is_empty());
    assert!(!tracker.needs_next_frame());
    assert!(tracker.heat_of(new_id).is_none());
}

#[test]
fn heat_tracker_disambiguates_gen0_and_never_sticks_past_flash_cap() {
    let mut tracker = InspectorHeatTracker::default();
    let gen0_untouched = NodeId::new(4, 0);
    let gen0_dirty = NodeId::new(2, 0);
    tracker.begin_commit(512, SceneDirtyKind::PaintOnly);
    // Untouched generation-0 slot must return None (no collision with NodeHeat::default()).
    assert!(tracker.heat_of(gen0_untouched).is_none());

    tracker.record_dirty(gen0_dirty, SceneDirtyKind::PaintOnly);
    assert_eq!(tracker.heat_of(gen0_dirty).unwrap().dirty_commits, 1);
    tracker.record_removed(gen0_dirty);
    assert!(tracker.heat_of(gen0_dirty).is_none());

    // Record > MAX_FLASH_RECTS nodes in one commit: capped nodes MUST NOT carry stuck ttl_frames > 0.
    for i in 1..=(MAX_FLASH_RECTS as u32 + 40) {
        tracker.record_dirty(NodeId::new(i, 0), SceneDirtyKind::LayoutOrTree);
    }
    assert_eq!(tracker.active_flashes().len(), MAX_FLASH_RECTS);
    let capped = tracker.heat_of(NodeId::new(MAX_FLASH_RECTS as u32 + 10, 0)).unwrap();
    assert_eq!(capped.ttl_frames, 0, "capped node outside active_flashes must have ttl_frames == 0");
    assert!(!capped.is_flashing());
    assert_eq!(capped.dirty_commits, 1);
    assert_eq!(capped.last_kind, SceneDirtyKind::LayoutOrTree.as_u8());

    while tracker.decay_frame() {}
    for i in 1..=(MAX_FLASH_RECTS as u32 + 40) {
        let h = tracker.heat_of(NodeId::new(i, 0)).unwrap();
        assert_eq!(h.ttl_frames, 0);
        assert!(!h.is_flashing());
    }
}

#[cfg(feature = "taffy")]
#[test]
fn taffy_box_edges_returns_none_before_first_capture_layout_pass() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let vp = Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 };
    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(320.0)).height(Length::points(240.0));
        let c = tx.create();
        tx.edit::<Layout>(c)
            .width(Length::points(120.0))
            .height(Length::points(60.0))
            .padding_left(Length::points(12.0));
        tx.set_children(NodeId::ROOT, &[c]);
        tx.commit_into(&mut changes);
        c
    };
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    // Enabling capture MUST NOT expose zeroed stale edges until `compute_layout` populates them.
    layout.set_capture_box_edges(true);
    assert!(layout.box_edges_of(card).is_none());

    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));
    let edges = layout.box_edges_of(card).expect("populated after compute_layout");
    assert_eq!(edges.padding[3], 12.0);
}

#[test]
fn negative_margin_bands_preserve_perpendicular_positive_margins_and_scroll_warnings() {
    let bb = LayoutRect { x: 50.0, y: 40.0, width: 100.0, height: 60.0 };
    let [top, right, bottom, left] = margin_edge_bands(bb, [-24.0, 10.0, 8.0, 16.0]);
    assert_eq!(top.height, 0.0);
    assert_eq!(left, LayoutRect { x: 34.0, y: 40.0, width: 16.0, height: 60.0 });
    assert_eq!(right, LayoutRect { x: 150.0, y: 40.0, width: 10.0, height: 60.0 });
    assert_eq!(bottom, LayoutRect { x: 34.0, y: 100.0, width: 126.0, height: 8.0 });
    assert_eq!(format!("{}", CompactEdges([8.0, 12.0, 8.0, 12.0])), "8/12");

    // ScrollView container (`is_scrollable = true`) MUST NOT emit false-positive OVERFLOW_CLIP.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.commit_into(&mut changes);
        n
    };
    let edges = ResolvedBoxEdges { content_w: 100.0, content_h: 400.0, ..ResolvedBoxEdges::default() };
    let vp = Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 };
    let w_scroll = compute_layout_warnings(&store, scroller, bb, bb, edges, vp, true, true);
    assert!(!w_scroll.contains(LayoutWarningFlags::OVERFLOW_CLIP));
    let w_hidden = compute_layout_warnings(&store, scroller, bb, bb, edges, vp, true, false);
    assert!(w_hidden.contains(LayoutWarningFlags::OVERFLOW_CLIP));
}

#[test]
fn resolve_fallback_box_edges_honors_inherited_rtl_logical_and_physical_padding() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (ancestor, safe_box) = {
        let mut tx = store.tx();
        let anc = tx.create();
        let sb = tx.create();
        tx.set_children(NodeId::ROOT, &[anc]);
        tx.set_children(anc, &[sb]);
        tx.edit::<Layout>(anc).direction(Direction::Rtl);
        tx.edit::<Layout>(sb)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(4.0))
            .padding_inline_logical(true)
            .padding_phys_left(59.0)
            .padding_phys_right(0.0);
        tx.commit_into(&mut changes);
        (anc, sb)
    };

    let bb = LayoutRect { x: 0.0, y: 0.0, width: 300.0, height: 100.0 };
    // Inherited RTL: physical left = end(4) + phys_left(59) = 63, physical right = start(16) + 0 = 16.
    let edges_rtl = resolve_fallback_box_edges(&store, safe_box, bb);
    assert_eq!(edges_rtl.padding, [0.0, 16.0, 0.0, 63.0]);
    assert_eq!(edges_rtl.content_w, 221.0);

    // Flip ancestor to LTR: physical left = start(16) + phys_left(59) = 75, physical right = end(4) = 4.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(ancestor).direction(Direction::Ltr);
        tx.commit_into(&mut changes);
    }
    let edges_ltr = resolve_fallback_box_edges(&store, safe_box, bb);
    assert_eq!(edges_ltr.padding, [0.0, 4.0, 0.0, 75.0]);
    assert_eq!(edges_ltr.content_w, 221.0);
}
