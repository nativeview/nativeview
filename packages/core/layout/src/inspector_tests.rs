//! Unit tests for [`super::inspector`] data model, box-edge derivations, and heat decay.

use nve_engine::LayoutRect;
use nve_store::NodeId;

use super::{
    DEFAULT_FLASH_TTL, InspectorFlags, InspectorHeatTracker, MAX_FLASH_RECTS, ResolvedBoxEdges,
    SceneDirtyKind,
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
}
