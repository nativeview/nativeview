//! `layout_id` shared elements: top-layer promotion, mount/unmount ordering and the departed TTL,
//! 3-way velocity continuity, scrubbing, cross-fade with ownership stacks, `ClipMorph`,
//! `LiveTransfer`, and reduced-motion modes.

use nativeview_abi::NodeId;
use nativeview_physics::alpha_compensated_crossfade;

use super::*;
use crate::projection::{ReducedMotionSharedMode, SharedContentMode, SharedLayer, SharedTransitionMode};
use crate::spring::MotionPreference;

const THUMB: LayoutRect = LayoutRect { x: 16.0, y: 40.0, width: 80.0, height: 80.0 };
const HERO: LayoutRect = LayoutRect { x: 0.0, y: 0.0, width: 390.0, height: 260.0 };
const OTHER: LayoutRect = LayoutRect { x: 200.0, y: 500.0, width: 120.0, height: 120.0 };

fn cfg() -> SharedElementConfig {
    SharedElementConfig::new()
}

/// Mounts the source `a` (laid out at `THUMB`) and returns it.
fn with_source(t: &mut Harness, c: SharedElementConfig) -> NodeId {
    let a = t.commit(|tx| node(tx, NodeId::ROOT, shared("card", c)));
    t.rects.insert(a, THUMB);
    t.layout();
    a
}

fn mount_target(t: &mut Harness, c: SharedElementConfig, remove: Option<NodeId>) -> NodeId {
    let b = t.commit(|tx| {
        if let Some(r) = remove {
            let kids: Vec<_> = tx.store().children(NodeId::ROOT).iter().copied().filter(|&k| k != r).collect();
            tx.set_children(NodeId::ROOT, &kids);
            tx.remove(r);
        }
        node(tx, NodeId::ROOT, shared("card", c))
    });
    t.rects.insert(b, HERO);
    t.layout();
    b
}

fn remove(t: &mut Harness, id: NodeId) {
    t.commit(|tx| {
        let kids: Vec<_> = tx.store().children(NodeId::ROOT).iter().copied().filter(|&k| k != id).collect();
        tx.set_children(NodeId::ROOT, &kids);
        tx.remove(id);
    });
    t.layout();
}

#[test]
fn same_frame_swap_flies_from_the_source_in_the_top_layer_and_clears_promotion_on_settle() {
    let mut t = Harness::new();
    let a = with_source(&mut t, cfg());
    let _ = t.eng.drain_changed(|_| {});
    let b = mount_target(&mut t, cfg(), Some(a));
    assert_hero(t.visual(b), h(THUMB), 1e-3);
    assert!(t.eng.pose(b).is_some_and(|p| p.promote), "frame 0 is already promoted");
    assert!(t.eng.drain_changed(|_| {}), "promotion set changed");
    t.settle();
    assert!(t.eng.pose(b).is_none());
    assert!(t.eng.drain_changed(|_| {}), "un-promotion is reported");
    assert!(!t.eng.has_promotions());
}

#[test]
fn in_place_flights_keep_the_stacking_order_and_fly_the_same_path() {
    let fly = |layer| {
        let c = cfg().layer(layer);
        let mut t = Harness::new();
        let a = with_source(&mut t, c);
        let b = mount_target(&mut t, c, Some(a));
        let promoted = t.eng.pose(b).is_some_and(|p| p.promote);
        let mut path = vec![t.visual(b)];
        for _ in 0..8 {
            t.eng.tick(DT);
            path.push(t.visual(b));
        }
        t.settle();
        (promoted, path, t.eng.has_promotions())
    };
    let (top, top_path, _) = fly(SharedLayer::TopLayer);
    let (in_place, in_place_path, left_promoted) = fly(SharedLayer::InPlace);
    assert!(top && !in_place, "only top-layer flights are promoted");
    assert!(!left_promoted);
    for (a, b) in top_path.iter().zip(&in_place_path) {
        assert_hero(*b, *a, 1e-3);
    }
    assert_hero(in_place_path[0], h(THUMB), 1e-3);
}

#[test]
fn mount_before_unmount_and_unmount_before_mount_fly_the_same_path() {
    // Mount first: the source is still mounted (and covered, hence hidden) when the target lands.
    let mut t1 = Harness::new();
    let a1 = with_source(&mut t1, cfg());
    let b1 = mount_target(&mut t1, cfg(), None);
    assert_eq!(t1.opacity(a1), 0.0, "the covered source is hidden");
    remove(&mut t1, a1);
    // Unmount first, mount 100 ms later (inside the default 150 ms TTL).
    let mut t2 = Harness::new();
    let a2 = with_source(&mut t2, cfg());
    remove(&mut t2, a2);
    for _ in 0..12 {
        t2.eng.tick(DT);
    }
    let b2 = mount_target(&mut t2, cfg(), None);
    for frame in 0..60 {
        assert_hero(t1.visual(b1), t2.visual(b2), 1e-3);
        if frame == 0 {
            assert_hero(t2.visual(b2), h(THUMB), 1e-3);
        }
        t1.tick(1);
        t2.tick(1);
    }
}

#[test]
fn expired_or_missing_sources_never_fly_from_the_origin() {
    let mut t = Harness::new();
    let lone = mount_target(&mut t, cfg(), None);
    assert!(t.eng.pose(lone).is_none(), "nothing to match: no flight from (0, 0, 0, 0)");
    let a = with_source(&mut t, cfg().departed_ttl_ms(50));
    remove(&mut t, lone);
    remove(&mut t, a);
    assert!(t.eng.needs_tick(), "the TTL clock runs while a snapshot is matchable");
    for _ in 0..12 {
        t.eng.tick(DT);
    }
    assert!(!t.eng.needs_tick(), "expired snapshots stop the clock");
    let b = mount_target(&mut t, cfg(), None);
    assert!(t.eng.pose(b).is_none());
}

#[test]
fn three_way_handoff_keeps_position_and_velocity() {
    let mut t = Harness::new();
    let a = with_source(&mut t, cfg());
    let b = mount_target(&mut t, cfg(), Some(a));
    t.tick(10);
    let (vis, vel) = (t.visual(b), t.velocity(b));
    assert!(vel.iter().any(|v| v.abs() > 1.0), "B is moving: {vel:?}");
    let c = t.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(b);
        node(tx, NodeId::ROOT, shared("card", cfg()))
    });
    t.rects.insert(c, OTHER);
    t.layout();
    assert_hero(t.visual(c), vis, 1e-3);
    assert_eq!(t.velocity(c), vel, "C continues B's live 4-axis velocity");
    t.settle();
    assert_hero(t.visual(c), h(OTHER), 1e-3);
}

#[test]
fn scrub_poses_the_flight_and_release_springs_with_finger_velocity() {
    let mut t = Harness::new();
    let a = with_source(&mut t, cfg());
    let b = mount_target(&mut t, cfg(), Some(a));
    let key = Key64::of("card");
    assert!(t.eng.scrub_shared(key, 0.5, (12.0, -4.0)));
    let want = h(THUMB).lerp(h(HERO), 0.5);
    assert_hero(t.visual(b), HeroRect { x: want.x + 12.0, y: want.y - 4.0, ..want }, 1e-3);
    t.tick(10);
    assert_hero(t.visual(b), HeroRect { x: want.x + 12.0, y: want.y - 4.0, ..want }, 1e-3);
    assert!(t.eng.release_shared(key, 0.0, 900.0, false));
    assert!(t.velocity(b)[1] > 800.0, "seeded with the finger velocity");
    t.settle();
    assert_hero(t.visual(b), h(THUMB), 1e-2);
    assert!(t.eng.pose(b).is_some() && !t.eng.needs_tick(), "a cancelled flight holds at its source");
    assert!(!t.eng.scrub_shared(Key64::of("nope"), 0.5, (0.0, 0.0)));
}

#[test]
fn cross_fade_flies_both_elements_with_compensated_alpha_then_hides_the_covered_source() {
    let mut t = Harness::new();
    let fade = cfg().transition(SharedTransitionMode::CrossFade);
    let a = with_source(&mut t, fade);
    let b = mount_target(&mut t, fade, None);
    let morph = crate::SharedSurfaceMorph::new(Key64::of("card")).bridge_blur(true);
    let mut saw_mid = false;
    for _ in 0..200 {
        if !t.eng.needs_tick() {
            break;
        }
        assert_hero(t.visual(a), t.visual(b), 1e-2);
        assert!(t.eng.pose(a).is_some_and(|p| p.promote && p.inert));
        assert!(!t.eng.pose(b).is_some_and(|p| p.inert));
        let p = t.eng.flight_of(b).unwrap().sample().progress.clamp(0.0, 1.0);
        assert_eq!(morph.blur_px(&t.eng, a), morph.blur_px(&t.eng, b));
        let (src, dst) = alpha_compensated_crossfade(p);
        assert!((t.opacity(a) - src).abs() < 1e-5 && (t.opacity(b) - dst).abs() < 1e-5);
        let coverage = 1.0 - (1.0 - t.opacity(a)) * (1.0 - t.opacity(b));
        assert!((coverage - 1.0).abs() < 1e-5, "no mid-flight dip: {coverage}");
        saw_mid |= p > 0.3 && p < 0.7;
        t.tick(1);
    }
    assert!(saw_mid);
    assert_eq!(t.opacity(a), 0.0, "the covered owner stays hidden");
    assert!(t.eng.pose(a).unwrap().inert);
    assert!(t.eng.pose(b).is_none());
    // Popping the top owner reveals the source, which flies back from the departed target.
    remove(&mut t, b);
    assert_eq!(t.opacity(a), 1.0);
    assert_hero(t.visual(a), h(HERO), 1e-3);
    t.settle();
    assert_hero(t.visual(a), h(THUMB), 1e-3);
}

#[test]
fn layout_groups_isolate_identical_local_ids() {
    let mut t = Harness::new();
    let in_group = |g: &str| Some(LayoutProjection {
        layout_id: Key64::of(g).combine(Key64::of("pill")),
        ..LayoutProjection::new(LayoutAnimMode::None)
    });
    let a = t.commit(|tx| node(tx, NodeId::ROOT, in_group("tabs-a")));
    t.rects.insert(a, THUMB);
    t.layout();
    let b = t.commit(|tx| node(tx, NodeId::ROOT, in_group("tabs-b")));
    t.rects.insert(b, HERO);
    t.layout();
    assert!(t.eng.pose(b).is_none() && t.eng.pose(a).is_none(), "different groups never match");
}

#[test]
fn clip_morph_scales_uniformly_and_animates_the_clip() {
    let mut t = Harness::new();
    let clip = cfg().content(SharedContentMode::ClipMorph);
    let a = with_source(&mut t, clip);
    let b = mount_target(&mut t, clip, Some(a));
    let mut last_clip_w = 0.0;
    for frame in 0..40 {
        let pose = t.eng.pose(b).copied().expect("flying");
        let tf = pose.transform(None).unwrap();
        assert!((tf.scale_x - tf.scale_y).abs() < 1e-5, "uniform: {tf:?}");
        let (c, _) = pose.clip.expect("clipped");
        let shown = (c.width * tf.scale_x, c.height * tf.scale_y);
        let flying = t.eng.flight_of(b).unwrap().sample().current_rect;
        assert!((shown.0 - flying.width).abs() < 1e-2 && (shown.1 - flying.height).abs() < 1e-2, "frame {frame}");
        if frame == 0 {
            assert!((shown.0 - 80.0).abs() < 1e-3 && (shown.1 - 80.0).abs() < 1e-3);
        }
        assert!(c.width >= last_clip_w - 1e-3, "the clip opens up");
        last_clip_w = c.width;
        t.tick(1);
    }
}

/// Reparents a `LiveTransfer` element laid out with `layer`; returns whether its flight is
/// promoted to the top layer and that it flies from its old box.
fn live_transfer(layer: SharedLayer) -> bool {
    let mut t = Harness::new();
    let (x, y, v) = t.commit(|tx| {
        let x = node(tx, NodeId::ROOT, None);
        let y = node(tx, NodeId::ROOT, None);
        let v = node(tx, x, shared("video", cfg().content(SharedContentMode::LiveTransfer).layer(layer)));
        (x, y, v)
    });
    t.rects.insert(x, rect(0.0, 0.0, 200.0, 200.0));
    t.rects.insert(y, rect(0.0, 300.0, 400.0, 300.0));
    t.rects.insert(v, rect(10.0, 10.0, 160.0, 90.0));
    t.layout();
    t.commit(|tx| {
        tx.set_children(x, &[]);
        tx.set_children(y, &[v]);
    });
    t.rects.insert(v, rect(0.0, 300.0, 400.0, 225.0));
    t.layout();
    let promoted = t.eng.pose(v).expect("flying").promote;
    assert_hero(t.visual(v), h(rect(10.0, 10.0, 160.0, 90.0)), 1e-3);
    t.settle();
    assert!(t.eng.pose(v).is_none());
    promoted
}

#[test]
fn live_transfer_flies_a_reparented_node_in_its_configured_layer() {
    assert!(live_transfer(SharedLayer::TopLayer), "top-layer transfer is promoted");
    assert!(!live_transfer(SharedLayer::InPlace), "in-place transfer keeps the stacking order");
}

#[test]
fn reduced_motion_shared_modes() {
    let mut t = Harness::new();
    t.eng.set_preference(MotionPreference::Reduce);
    let a = with_source(&mut t, cfg());
    let b = mount_target(&mut t, cfg(), Some(a));
    assert!(t.eng.pose(b).is_none(), "Instant: appears in place");

    let fade = cfg().reduced_motion(ReducedMotionSharedMode::CrossFade);
    let mut t = Harness::new();
    t.eng.set_preference(MotionPreference::Reduce);
    let a = with_source(&mut t, fade);
    let b = mount_target(&mut t, fade, None);
    assert_hero(t.visual(b), h(HERO), 1e-3);
    assert_hero(t.visual(a), h(THUMB), 1e-3);
    assert_eq!((t.opacity(a), t.opacity(b)), (1.0, 0.0), "fade starts on the source");
    let frames = (super::super::REDUCED_MOTION_FADE_MS as f32 / 1000.0 / DT).ceil() as usize;
    t.tick(frames / 2);
    assert!(t.opacity(b) > 0.9 && t.opacity(a) > 0.0, "{} {}", t.opacity(a), t.opacity(b));
    t.tick(frames);
    assert!(!t.eng.needs_tick());
    assert_eq!((t.opacity(a), t.opacity(b)), (0.0, 1.0));
    assert!(t.eng.pose(b).is_none_or(|p| !p.promote), "no movement, no promotion");
}

#[test]
fn closing_flight_tracks_scaled_scroll_without_teleporting_the_live_surface() {
    use nativeview_tables::tables::Transform;
    let mut t = Harness::new();
    let (page, thumb) = t.commit(|tx| {
        let page = node(tx, NodeId::ROOT, None);
        tx.edit::<Transform>(page).scale_x(1.5).scale_y(2.0);
        (page, node(tx, page, shared("card", cfg())))
    });
    t.rects.insert(page, rect(0.0, 0.0, 300.0, 600.0));
    t.rects.insert(thumb, OTHER);
    t.layout();
    let detail = mount_target(&mut t, cfg(), None);
    t.settle();
    t.scroll(page, 8.0, 120.0);
    let mut destination = t.visual(thumb);
    remove(&mut t, detail);
    assert_hero(t.visual(thumb), h(HERO), 0.001);
    t.tick(7);
    let (before, velocity) = (t.visual(thumb), t.velocity(thumb));
    t.scroll(page, 16.0, 145.0);
    destination.x -= 12.0;
    destination.y -= 50.0;
    assert_hero(t.visual(thumb), before, 0.001);
    assert_eq!(t.velocity(thumb), velocity);
    t.eng.scrub_shared(Key64::of("card"), 1.0, (0.0, 0.0));
    assert_hero(t.visual(thumb), destination, 0.001);
}

#[test]
fn shared_surface_blur_uses_the_scrubbed_flight_clock() {
    let mut t = Harness::new();
    let morph = crate::SharedSurfaceMorph::new(Key64::of("card")).bridge_blur(true);
    let source = with_source(&mut t, cfg());
    let target = mount_target(&mut t, cfg(), Some(source));
    assert_eq!(morph.blur_px(&t.eng, target), 0.0);
    assert!(t.eng.scrub_shared(morph.projection().layout_id, 0.5, (0.0, 0.0)));
    assert!((morph.blur_px(&t.eng, target) - 2.0).abs() < 0.001);
    t.eng.set_preference(MotionPreference::Reduce);
    assert_eq!(morph.blur_px(&t.eng, target), 0.0);
}

#[test]
fn adaptive_shared_geometry_pauses_during_scrubbing_and_restarts_at_the_finger() {
    let mut t = Harness::new();
    let spec = crate::AdaptiveDurationSpec::PROJECTION;
    t.eng.set_adaptive_duration(Some(spec));
    let source = with_source(&mut t, cfg());
    let owner = mount_target(&mut t, cfg(), Some(source));
    let key = Key64::of("card");
    let seconds = t.eng.remaining_s();
    assert_eq!(seconds, crate::rect_transition_duration_ms(THUMB, HERO, spec, MotionPreference::Full) as f32 / 1000.0);
    assert!(t.eng.scrub_shared(key, 0.75, (2.0, -4.0)));
    let paused = t.visual(owner);
    assert_eq!(t.eng.remaining_s(), 0.0);
    t.eng.tick(1.0);
    assert_hero(t.visual(owner), paused, 1e-3);
    assert!(t.eng.release_shared(key, 100.0, -200.0, true));
    assert_eq!(t.velocity(owner)[..2], [100.0, -200.0]);
    assert!(t.eng.remaining_s() > 0.0 && t.eng.remaining_s() < seconds);
    t.eng.tick(seconds);
    assert!(!t.eng.is_flying(owner));
    assert!(t.eng.launch_shared_with_velocity(key, h(HERO), h(OTHER), 10.0, -20.0));
    assert!(t.eng.remaining_s() <= 0.38);
    t.eng.set_preference(MotionPreference::Reduce);
    assert!(!t.eng.is_flying(owner));
}

#[test]
fn adaptive_shared_cancel_holds_the_source_and_reduced_motion_skips_even_fades() {
    let mut t = Harness::new();
    t.eng.set_adaptive_duration(Some(crate::AdaptiveDurationSpec::PROJECTION));
    let source = with_source(&mut t, cfg());
    let owner = mount_target(&mut t, cfg(), Some(source));
    let key = Key64::of("card");
    assert!(t.eng.scrub_shared(key, 0.6, (24.0, -16.0)));
    assert!(t.eng.release_shared_progress(key, -2.0, false));
    let dt = t.eng.remaining_s();
    assert!(dt > 0.0 && dt <= 0.38);
    t.eng.tick(dt);
    assert_hero(t.visual(owner), h(THUMB), 1e-3);
    assert!(!t.eng.needs_tick());
    t.eng.set_preference(MotionPreference::Reduce);
    let fade = cfg().reduced_motion(ReducedMotionSharedMode::CrossFade);
    let next = mount_target(&mut t, fade, None);
    assert_eq!(t.eng.remaining_s(), 0.0);
    assert!(!t.eng.is_flying(next));
    assert_eq!(t.opacity(next), 1.0);
}

fn adaptive_swap() -> (Harness, NodeId, Key64) {
    let mut t = Harness::new();
    t.eng.set_adaptive_duration(Some(crate::AdaptiveDurationSpec::PROJECTION));
    let source = with_source(&mut t, cfg());
    let owner = mount_target(&mut t, cfg(), Some(source));
    (t, owner, Key64::of("card"))
}

#[test]
fn adaptive_zero_area_release_at_destination_with_velocity_finishes_synchronously() {
    let (mut t, owner, key) = adaptive_swap();
    let zero = h(rect(10.0, 20.0, 0.0, 0.0));
    t.eng.set_adaptive_duration(Some(crate::AdaptiveDurationSpec {
        min_ms: nativeview_abi::DurationMs(0), ..crate::AdaptiveDurationSpec::PROJECTION
    }));
    assert!(t.eng.launch_shared_with_velocity(key, h(THUMB), zero, 0.0, 0.0));
    assert!(t.eng.scrub_shared(key, 1.0, (0.0, 0.0)));
    assert!(t.eng.release_shared(key, 1500.0, -1000.0, true));
    assert!(!t.eng.is_flying(owner));
    assert!(!t.eng.has_promotions());
}

#[test]
fn adaptive_instant_release_resolves_forward_and_cancel_without_a_tick() {
    for commit in [true, false] {
        let (mut t, owner, key) = adaptive_swap();
        assert!(t.eng.scrub_shared(key, 0.4, (17.0, -43.0)));
        t.eng.set_adaptive_duration(Some(crate::AdaptiveDurationSpec {
            min_ms: nativeview_abi::DurationMs(0), max_ms: nativeview_abi::DurationMs(0), ..crate::AdaptiveDurationSpec::PROJECTION
        }));
        assert!(t.eng.release_shared_progress(key, -3.0, commit));
        assert_eq!(t.eng.is_flying(owner), !commit);
        assert!(!t.eng.needs_tick());
        assert_hero(t.visual(owner), h(if commit { HERO } else { THUMB }), 1e-3);
        if !commit {
            assert_eq!(t.velocity(owner), [0.0; 4]);
        }
    }
}

#[test]
fn adaptive_early_settle_of_cancelled_flight_holds_the_exact_source() {
    let (mut t, owner, key) = adaptive_swap();
    assert!(t.eng.scrub_shared(key, 0.6, (3.0, 12.0)));
    assert!(t.eng.release_shared(key, 600.0, 100.0, false));
    t.eng.tick(0.01);
    t.eng.settle_running();
    let held = t.eng.flight_of(owner).unwrap();
    assert_eq!(held.sample().current_rect, held.from_rect());
    assert_eq!(held.velocity(), [0.0; 4]);
    assert!(!held.is_scrubbing() && held.is_settled() && !t.eng.needs_tick());
}

#[test]
fn adaptive_velocity_only_launch_fits_the_deadline_and_keeps_finger_velocity() {
    let (mut t, owner, key) = adaptive_swap();
    let target = h(HERO);
    assert!(t.eng.launch_shared_with_velocity(key, target, target, 2400.0, -1600.0));
    let f = t.eng.flight_of(owner).unwrap();
    assert_eq!(f.velocity(), [2400.0, -1600.0, 0.0, 0.0]);
    assert!(f.eval_at(0.01).0.current_rect.x > target.x);
    assert_hero(f.eval_at(t.eng.remaining_s().next_down()).0.current_rect, target, 0.01);
}

#[test]
fn adaptive_carried_handoff_retimes_all_axes_from_the_live_pose() {
    for departed in [true, false] {
        let (mut t, owner, _) = adaptive_swap();
        t.tick(3);
        let before = *t.eng.flight_of(owner).unwrap();
        if departed {
            remove(&mut t, owner);
        }
        let next = t.commit(|tx| node(tx, NodeId::ROOT, shared("card", cfg())));
        t.rects.insert(next, OTHER);
        t.layout();
        let f = t.eng.flight_of(next).unwrap();
        assert_eq!(f.velocity(), before.velocity());
        assert_eq!(f.sample().current_rect, before.sample().current_rect);
        assert_ne!(f.spec(), before.spec());
        assert_hero(f.eval_at(t.eng.remaining_s().next_down()).0.current_rect, h(OTHER), 0.01);
    }
}

#[test]
fn adaptive_scrub_release_retimes_from_finger_pose_before_deadline() {
    for commit in [true, false] {
        let (mut t, owner, key) = adaptive_swap();
        let previous = t.eng.flight_of(owner).unwrap().spec();
        assert!(t.eng.scrub_shared(key, 0.5, (200.0, 17.0)));
        let pose = t.eng.flight_of(owner).unwrap().sample().current_rect;
        assert!(t.eng.release_shared(key, 1800.0, -1200.0, commit));
        let f = t.eng.flight_of(owner).unwrap();
        assert_eq!(f.sample().current_rect, pose);
        assert_eq!(f.velocity()[..2], [1800.0, -1200.0]);
        assert_ne!(f.spec(), previous);
        let target = if commit { h(HERO) } else { h(THUMB) };
        assert_hero(f.eval_at(t.eng.remaining_s().next_down()).0.current_rect, target, 0.01);
    }
}
