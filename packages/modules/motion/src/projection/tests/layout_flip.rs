//! `layout` / `layout_position` / `layout_preserve_aspect` FLIP: frame-0 inversion, settle,
//! radius compensation, nested inversion, ancestor transforms, scroll carry, mid-flight retarget,
//! and reduced motion.

use nativeview_abi::NodeId;
use nativeview_tables::tables::Transform;

use super::*;
use crate::projection::LayoutAnimMode::{Bounds, Position, PreserveAspect};
use crate::spring::MotionPreference;

fn single(mode: LayoutAnimMode, from: LayoutRect) -> (Harness, NodeId) {
    let mut t = Harness::new();
    let a = t.commit(|tx| node(tx, NodeId::ROOT, layout(mode)));
    t.rects.insert(NodeId::ROOT, rect(0.0, 0.0, 400.0, 300.0));
    t.rects.insert(a, from);
    t.layout();
    (t, a)
}

#[test]
fn bounds_move_starts_at_the_old_box_on_frame_zero_and_settles_to_identity() {
    let (mut t, a) = single(Bounds, rect(0.0, 0.0, 100.0, 50.0));
    assert!(t.eng.pose(a).is_none(), "first layout seeds without animating");
    t.rects.insert(a, rect(200.0, 100.0, 100.0, 50.0));
    t.layout();
    assert_hero(t.visual(a), h(rect(0.0, 0.0, 100.0, 50.0)), 1e-3);
    assert!(t.eng.needs_tick());
    t.tick(6);
    let mid = t.visual(a);
    assert!(mid.x > 1.0 && mid.x < 199.0 && mid.y > 0.5 && mid.y < 99.5, "mid-flight {mid:?}");
    t.settle();
    assert!(t.eng.pose(a).is_none());
    let mut settled = Vec::new();
    t.eng.drain_settled(|id| settled.push(id));
    assert_eq!(settled, vec![a], "the settle is reported once");
    assert!(!t.eng.has_poses());
}

#[test]
fn bounds_resize_scales_and_compensates_the_corner_radius() {
    let mut t = Harness::new();
    let a = t.commit(|tx| {
        let a = node(tx, NodeId::ROOT, layout(Bounds));
        radius(tx, a, 10.0);
        a
    });
    t.rects.insert(a, rect(0.0, 0.0, 100.0, 100.0));
    t.layout();
    t.rects.insert(a, rect(0.0, 0.0, 200.0, 50.0));
    t.layout();
    assert_hero(t.visual(a), h(rect(0.0, 0.0, 100.0, 100.0)), 1e-3);
    let pose = t.eng.pose(a).copied().expect("posed");
    let tf = pose.transform(None).unwrap();
    assert!((tf.scale_x - 0.5).abs() < 1e-4 && (tf.scale_y - 2.0).abs() < 1e-4, "{tf:?}");
    // Scaled by (0.5, 2): the published radius 20 paints as (10, 40); the short axis stays 10.
    assert!((pose.radius.unwrap() - 20.0).abs() < 1e-3, "{:?}", pose.radius);
}

#[test]
fn position_mode_moves_without_scaling() {
    let (mut t, a) = single(Position, rect(0.0, 0.0, 100.0, 100.0));
    t.rects.insert(a, rect(100.0, 40.0, 50.0, 50.0));
    t.layout();
    for _ in 0..30 {
        let tf = t.eng.pose(a).and_then(|p| p.transform(None)).unwrap_or(Transform2D::IDENTITY);
        assert_eq!((tf.scale_x, tf.scale_y), (1.0, 1.0));
        t.tick(1);
    }
    let v = t.visual(a);
    assert!((v.width - 50.0).abs() < 1e-4, "size snaps immediately");
}

#[test]
fn preserve_aspect_child_keeps_a_net_scale_of_one_inside_a_scaling_parent() {
    let mut t = Harness::new();
    let (p, c) = t.commit(|tx| {
        let p = node(tx, NodeId::ROOT, layout(Bounds));
        let c = node(tx, p, layout(PreserveAspect));
        (p, c)
    });
    t.rects.insert(p, rect(0.0, 0.0, 100.0, 100.0));
    t.rects.insert(c, rect(10.0, 10.0, 20.0, 20.0));
    t.layout();
    t.rects.insert(p, rect(0.0, 0.0, 300.0, 50.0));
    t.rects.insert(c, rect(10.0, 10.0, 20.0, 20.0));
    t.layout();
    for frame in 0..40 {
        let v = t.visual(c);
        assert!((v.width - 20.0).abs() < 1e-3 && (v.height - 20.0).abs() < 1e-3, "frame {frame}: {v:?}");
        t.tick(1);
    }
}

#[test]
fn nested_bounds_child_lands_exactly_on_its_old_box_through_the_parent_pose() {
    let mut t = Harness::new();
    let (p, c) = t.commit(|tx| {
        let p = node(tx, NodeId::ROOT, layout(Bounds));
        let c = node(tx, p, layout(Bounds));
        (p, c)
    });
    t.rects.insert(p, rect(0.0, 0.0, 200.0, 200.0));
    t.rects.insert(c, rect(20.0, 20.0, 40.0, 40.0));
    t.layout();
    t.rects.insert(p, rect(50.0, 0.0, 100.0, 300.0));
    t.rects.insert(c, rect(60.0, 200.0, 80.0, 20.0));
    t.layout();
    assert_hero(t.visual(p), h(rect(0.0, 0.0, 200.0, 200.0)), 1e-3);
    assert_hero(t.visual(c), h(rect(20.0, 20.0, 40.0, 40.0)), 1e-2);
    t.settle();
    assert_hero(t.visual(c), h(rect(60.0, 200.0, 80.0, 20.0)), 1e-3);
}

#[test]
fn ancestor_transform_is_inverted_so_frame_zero_matches_the_old_visual_box() {
    let mut t = Harness::new();
    let (g, a) = t.commit(|tx| {
        let g = node(tx, NodeId::ROOT, None);
        tx.edit::<Transform>(g).scale_x(2.0).scale_y(2.0).translate_x(15.0);
        let a = node(tx, g, layout(Bounds));
        (g, a)
    });
    t.rects.insert(g, rect(0.0, 0.0, 200.0, 200.0));
    t.rects.insert(a, rect(0.0, 0.0, 40.0, 40.0));
    t.layout();
    let before = t.visual(a);
    t.rects.insert(a, rect(100.0, 60.0, 40.0, 40.0));
    t.layout();
    assert_hero(t.visual(a), before, 1e-3);
    t.settle();
    assert!(t.eng.pose(a).is_none());
}

#[test]
fn scrolling_carries_a_flight_without_touching_its_velocity() {
    let mut t = Harness::new();
    let (s, a) = t.commit(|tx| {
        let s = node(tx, NodeId::ROOT, None);
        let a = node(tx, s, layout(Bounds));
        (s, a)
    });
    t.rects.insert(s, rect(0.0, 0.0, 300.0, 300.0));
    t.rects.insert(a, rect(0.0, 0.0, 50.0, 50.0));
    t.layout();
    t.rects.insert(a, rect(0.0, 200.0, 50.0, 50.0));
    t.layout();
    t.tick(5);
    let (v0, vis0) = (t.velocity(a), t.visual(a));
    assert!(t.scroll(s, 0.0, 30.0));
    assert_eq!(t.velocity(a), v0, "scroll never restarts or damps the springs");
    assert_hero(t.visual(a), HeroRect { y: vis0.y - 30.0, ..vis0 }, 1e-3);
    t.settle();
    assert_hero(t.visual(a), h(rect(0.0, 170.0, 50.0, 50.0)), 1e-3);
}

#[test]
fn mid_flight_layout_change_retargets_with_live_velocity() {
    let (mut t, a) = single(Bounds, rect(0.0, 0.0, 100.0, 100.0));
    t.rects.insert(a, rect(300.0, 0.0, 100.0, 100.0));
    t.layout();
    t.tick(8);
    let (v, vis) = (t.velocity(a), t.visual(a));
    assert!(v[0] > 10.0, "moving right: {v:?}");
    t.rects.insert(a, rect(0.0, 200.0, 60.0, 60.0));
    t.layout();
    assert_eq!(t.velocity(a), v, "A -> B -> C keeps the live velocity");
    assert_hero(t.visual(a), vis, 1e-3);
    t.settle();
    assert_hero(t.visual(a), h(rect(0.0, 200.0, 60.0, 60.0)), 1e-3);
}

#[test]
fn reduced_motion_snaps_layout_changes_and_running_flights() {
    let (mut t, a) = single(Bounds, rect(0.0, 0.0, 100.0, 100.0));
    t.rects.insert(a, rect(300.0, 0.0, 100.0, 100.0));
    t.layout();
    t.tick(3);
    assert!(t.eng.pose(a).is_some());
    t.eng.set_preference(MotionPreference::Reduce);
    assert!(t.eng.pose(a).is_none(), "a running flight snaps");
    t.rects.insert(a, rect(0.0, 0.0, 100.0, 100.0));
    t.layout();
    assert!(t.eng.pose(a).is_none() && !t.eng.needs_tick(), "no new flight");
}

#[test]
fn hidden_nodes_drop_their_flight() {
    let (mut t, a) = single(Bounds, rect(0.0, 0.0, 100.0, 100.0));
    t.rects.insert(a, rect(300.0, 0.0, 100.0, 100.0));
    t.layout();
    t.rects.remove(&a);
    t.layout();
    assert!(t.eng.pose(a).is_none() && !t.eng.needs_tick());
    t.rects.insert(a, rect(0.0, 0.0, 100.0, 100.0));
    t.layout();
    assert!(t.eng.pose(a).is_none(), "re-shown nodes seed instead of flying from a stale box");
}
