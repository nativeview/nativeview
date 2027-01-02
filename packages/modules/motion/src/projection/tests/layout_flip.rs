//! `layout` / `layout_position` / `layout_preserve_aspect` FLIP: frame-0 inversion, settle,
//! radius compensation, nested inversion, ancestor transforms, scroll carry, mid-flight retarget,
//! and reduced motion.

use nativeview_abi::NodeId;
use nativeview_tables::tables::Transform;

use super::*;
use crate::projection::LayoutAnimMode::{Bounds, LocalPosition, Position, PreserveAspect};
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

#[test]
fn local_position_rides_with_parent_reflow_and_glides_on_in_place_widening() {
    let mut t = Harness::new();
    let (row, slot_left, slot_right) = t.commit(|tx| {
        let r = node(tx, NodeId::ROOT, None);
        let l = node(tx, r, layout(LocalPosition));
        let ri = node(tx, r, layout(LocalPosition));
        (r, l, ri)
    });
    t.rects.insert(row, rect(160.0, 850.0, 60.0, 40.0));
    t.rects.insert(slot_left, rect(160.0, 850.0, 30.0, 40.0));
    t.rects.insert(slot_right, rect(190.0, 850.0, 30.0, 40.0));
    t.layout();

    // Parent reflows across the viewport (e.g. responsive 1x6 -> 2x3 grid + font scale shrink):
    // local-position children must stay locked inside the parent with zero detached flight.
    t.rects.insert(row, rect(250.0, 420.0, 46.0, 30.0));
    t.rects.insert(slot_left, rect(250.0, 420.0, 23.0, 30.0));
    t.rects.insert(slot_right, rect(273.0, 420.0, 23.0, 30.0));
    t.layout();
    assert!(
        t.eng.pose(slot_left).is_none() && t.eng.pose(slot_right).is_none(),
        "parent reflow must not detach LocalPosition slots"
    );
    assert!(!t.eng.needs_tick(), "no spurious reflow flight");

    // Parent stays centered in place while widening by +18px (e.g. "9°" -> "10°"):
    // sibling slots glide horizontally from their previous positions.
    t.rects.insert(row, rect(241.0, 420.0, 64.0, 30.0));
    t.rects.insert(slot_left, rect(241.0, 420.0, 23.0, 30.0));
    t.rects.insert(slot_right, rect(282.0, 420.0, 23.0, 30.0));
    t.layout();
    let p_right = t.eng.pose(slot_right).expect("in-place widening starts a horizontal glide");
    assert!((p_right.flip.translate.0 - (-9.0)).abs() < 1e-3, "right slot starts at old x: {:?}", p_right.flip);
    assert!(p_right.flip.translate.1.abs() < 1e-3, "no vertical drift: {:?}", p_right.flip);

    // Mid-flight parent reflow shifts the live flight rigidly with the parent instead of detaching.
    t.tick(3);
    let vis_before = t.visual(slot_right);
    t.rects.insert(row, rect(141.0, 220.0, 64.0, 30.0));
    t.rects.insert(slot_left, rect(141.0, 220.0, 23.0, 30.0));
    t.rects.insert(slot_right, rect(182.0, 220.0, 23.0, 30.0));
    t.layout();
    assert_hero(
        t.visual(slot_right),
        HeroRect { x: vis_before.x - 100.0, y: vis_before.y - 200.0, ..vis_before },
        1e-2,
    );
    t.settle();
    assert_hero(t.visual(slot_right), h(rect(182.0, 220.0, 23.0, 30.0)), 1e-3);

    // Parent translates AND slot shifts horizontally in the same frame (e.g. card moves while a
    // digit is inserted): parent delta carries rigidly, only the +12px intra-parent shift glides.
    t.rects.insert(row, rect(241.0, 320.0, 64.0, 30.0));
    t.rects.insert(slot_left, rect(241.0, 320.0, 23.0, 30.0));
    t.rects.insert(slot_right, rect(294.0, 320.0, 23.0, 30.0));
    t.layout();
    let p_combo = t.eng.pose(slot_right).expect("intra-parent shift must animate despite parent move");
    assert!((p_combo.flip.translate.0 - (-12.0)).abs() < 1e-2, "only intra-parent dx glides: {:?}", p_combo.flip);
    assert!(p_combo.flip.translate.1.abs() < 1e-2, "parent dy carried cleanly: {:?}", p_combo.flip);
    t.settle();

    // Scroll-only layout pass must carry a running flight exactly once (no 2x double-shift).
    t.rects.insert(row, rect(241.0, 320.0, 80.0, 30.0));
    t.rects.insert(slot_right, rect(310.0, 320.0, 23.0, 30.0));
    t.layout();
    t.tick(2);
    let vis_pre_scroll = t.visual(slot_right);
    t.rects.insert(row, rect(241.0, 280.0, 80.0, 30.0));
    t.rects.insert(slot_right, rect(310.0, 280.0, 23.0, 30.0));
    t.eng.on_layout(
        &FakeLayout {
            store: &t.store,
            rects: &t.rects,
            offsets: &t.offsets,
            sticky: &t.sticky,
            overlay_deltas: &t.overlay_deltas,
        },
        true,
    );
    assert_hero(
        t.visual(slot_right),
        HeroRect { y: vis_pre_scroll.y - 40.0, ..vis_pre_scroll },
        1e-2,
    );
    t.settle();

    // Under a scaled ancestor (like a 3D-tilted OLED readout with scale_y = 0.8), parent reflow
    // maps layout delta through the ancestor linear matrix so visual position tracks rigidly.
    let (scaled_wrap, s_row, s_slot) = t.commit(|tx| {
        let w = node(tx, NodeId::ROOT, None);
        tx.edit::<Transform>(w).scale_y(0.8);
        let r = node(tx, w, None);
        let s = node(tx, r, layout(LocalPosition));
        (w, r, s)
    });
    t.rects.insert(scaled_wrap, rect(0.0, 0.0, 200.0, 200.0));
    t.rects.insert(s_row, rect(50.0, 50.0, 40.0, 30.0));
    t.rects.insert(s_slot, rect(50.0, 50.0, 20.0, 30.0));
    t.layout();
    t.rects.insert(s_row, rect(50.0, 100.0, 40.0, 30.0));
    t.rects.insert(s_slot, rect(50.0, 100.0, 20.0, 30.0));
    t.layout();
    assert!(
        t.eng.pose(s_slot).is_none() && !t.eng.needs_tick(),
        "scaled ancestor reflow must carry LocalPosition in viewport space with zero jump"
    );
}

#[test]
fn text_leaves_inherit_counter_scale_until_the_bounds_ancestor_is_removed() {
    use nativeview_tables::tables::TextContent;
    let mut t = Harness::new();
    let (parent, text) = t.commit(|tx| {
        let p = node(tx, NodeId::ROOT, layout(Bounds));
        let c = node(tx, p, None);
        tx.edit::<TextContent>(c).text("Read me");
        (p, c)
    });
    t.rects.insert(parent, rect(0.0, 0.0, 100.0, 100.0));
    t.rects.insert(text, rect(10.0, 20.0, 72.0, 14.0));
    t.layout();
    t.rects.insert(parent, rect(0.0, 0.0, 300.0, 50.0));
    t.layout();
    for _ in 0..24 {
        let v = t.visual(text);
        assert!((v.width - 72.0).abs() < 0.001 && (v.height - 14.0).abs() < 0.001);
        t.tick(1);
    }
    t.commit(|tx| write_layout_projection(tx, parent, None));
    assert_eq!(t.eng.tracked_len(), 0);
}

#[test]
fn adaptive_projection_is_opt_in_bounded_and_continuous_across_retargets() {
    let a = rect(0.0, 0.0, 20.0, 20.0);
    let b = rect(40.0, 30.0, 20.0, 20.0);
    let c = rect(-800.0, -600.0, 800.0, 800.0);
    let spec = crate::AdaptiveDurationSpec::PROJECTION;
    let (mut t, id) = single(Bounds, a);
    t.eng.set_adaptive_duration(Some(spec));
    t.rects.insert(id, b);
    t.layout();
    let seconds = t.eng.remaining_s();
    assert_eq!(seconds, crate::rect_transition_duration_ms(a, b, spec, MotionPreference::Full) as f32 / 1000.0);
    t.eng.tick(seconds * 0.2);
    let (pose, velocity) = (t.visual(id), t.velocity(id));
    t.rects.insert(id, c);
    t.layout();
    assert_hero(t.visual(id), pose, 1e-3);
    assert_eq!(t.velocity(id), velocity);
    assert!(t.eng.remaining_s() > seconds);
    assert_eq!(t.eng.remaining_s(), 0.38);
    t.eng.tick(0.38);
    assert!(!t.eng.is_flying(id));
    t.eng.set_adaptive_duration(None);
    t.rects.insert(id, a);
    t.layout();
    let flight = t.eng.flight_of(id).unwrap();
    assert_eq!(flight.spec(), LayoutProjection::new(Bounds).spring_or_default());
    assert_eq!(flight.settle_duration_s(), t.eng.remaining_s());
    t.eng.snap_all();
    t.eng.set_adaptive_duration(Some(crate::AdaptiveDurationSpec { min_ms: nativeview_abi::DurationMs(0), max_ms: nativeview_abi::DurationMs(0), ..spec }));
    t.rects.insert(id, b);
    t.layout();
    assert!(!t.eng.is_flying(id));
}

#[test]
fn adaptive_zero_duration_retarget_finishes_layout_and_radius_only_changes() {
    for moved in [true, false] {
        let (mut t, id) = single(Bounds, rect(0.0, 0.0, 80.0, 40.0));
        t.rects.insert(id, rect(200.0, 0.0, 80.0, 40.0));
        t.layout();
        t.tick(3);
        assert!(t.eng.is_flying(id));
        t.eng.set_adaptive_duration(Some(crate::AdaptiveDurationSpec {
            min_ms: nativeview_abi::DurationMs(0), max_ms: nativeview_abi::DurationMs(0), ..crate::AdaptiveDurationSpec::PROJECTION
        }));
        if moved {
            t.rects.insert(id, rect(-80.0, 200.0, 80.0, 40.0));
        } else {
            t.commit(|tx| radius(tx, id, 12.0));
        }
        t.layout();
        assert!(!t.eng.is_flying(id), "moved={moved}");
        assert!(!t.eng.needs_tick());
        assert!(t.eng.pose(id).is_none());
    }
}

#[test]
fn adaptive_retargets_fit_the_new_distance_in_both_directions_without_losing_velocity() {
    for (first, next) in [(900.0, -3.0), (3.0, 900.0)] {
        let (mut t, id) = single(Bounds, rect(0.0, 0.0, 16.0, 16.0));
        t.eng.set_adaptive_duration(Some(crate::AdaptiveDurationSpec::PROJECTION));
        t.rects.insert(id, rect(first, 0.0, 16.0, 16.0));
        t.layout();
        t.tick(2);
        let before = *t.eng.flight_of(id).unwrap();
        let target = rect(before.sample().current_rect.x + next, 0.0, 16.0, 16.0);
        t.rects.insert(id, target);
        t.layout();
        let flight = t.eng.flight_of(id).unwrap();
        assert_eq!(flight.sample().current_rect, before.sample().current_rect);
        assert_eq!(flight.velocity(), before.velocity());
        assert_ne!(flight.spec(), before.spec());
        assert!(before.velocity()[0].abs() > 0.0);
        let seconds = t.eng.remaining_s();
        let end = flight.eval_at(seconds.next_down()).0.current_rect;
        assert_hero(end, h(target), 0.01);
        assert!((flight.settle_duration_s() - seconds).abs() < 0.1 * seconds);
        t.eng.tick(seconds);
        assert!(!t.eng.is_flying(id));
    }
}
