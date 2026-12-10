//! Regressions from the Slice 2B/2C review: hidden owners, layout-reported scroll, `ClipMorph`
//! corner radius, destination moves without a box change, cross-fade scrubbing under reduced
//! motion, partner hand-off, and dropping held flights.

use nativeview_abi::NodeId;
use nativeview_tables::tables::Transform;

use super::*;
use crate::projection::{ReducedMotionSharedMode, SharedContentMode, SharedTransitionMode};
use crate::spring::MotionPreference;

const THUMB: LayoutRect = LayoutRect { x: 16.0, y: 40.0, width: 80.0, height: 80.0 };
const HERO: LayoutRect = LayoutRect { x: 0.0, y: 0.0, width: 390.0, height: 260.0 };

fn mount(t: &mut Harness, cfg: SharedElementConfig, at: Option<LayoutRect>) -> NodeId {
    let n = t.commit(|tx| node(tx, NodeId::ROOT, shared("card", cfg)));
    if let Some(r) = at {
        t.rects.insert(n, r);
    }
    t.layout();
    n
}

#[test]
fn a_hidden_owner_neither_covers_the_visible_one_nor_keeps_the_engine_ticking() {
    let mut t = Harness::new();
    let a = mount(&mut t, SharedElementConfig::new(), Some(THUMB));
    let hidden = mount(&mut t, SharedElementConfig::new(), None);
    assert_eq!(t.opacity(a), 1.0, "the visible owner stays visible");
    assert!(t.eng.pose(hidden).is_none());
    assert!(!t.eng.needs_tick(), "no pending match while hidden");
    // Once shown it becomes the lead and flies from the visible owner, which it then covers.
    t.rects.insert(hidden, HERO);
    t.layout();
    assert_hero(t.visual(hidden), h(THUMB), 1e-3);
    assert_eq!(t.opacity(a), 0.0);
    // Hiding the lead again reveals the source, which flies back.
    t.rects.remove(&hidden);
    t.layout();
    assert_eq!(t.opacity(a), 1.0);
    assert!(t.eng.pose(a).is_some_and(|p| p.promote), "return flight");
}

#[test]
fn scroll_offsets_reported_by_layout_carry_running_flights() {
    let mut t = Harness::new();
    let (s, a) = t.commit(|tx| {
        let s = node(tx, NodeId::ROOT, None);
        let a = node(tx, s, layout(LayoutAnimMode::Bounds));
        (s, a)
    });
    t.rects.insert(s, rect(0.0, 0.0, 300.0, 300.0));
    t.rects.insert(a, rect(0.0, 0.0, 50.0, 50.0));
    t.layout();
    t.rects.insert(a, rect(0.0, 200.0, 50.0, 50.0));
    t.layout();
    t.tick(5);
    let (v0, vis0) = (t.velocity(a), t.visual(a));
    // The renderer scrolled and reports it during the next layout pass only.
    t.offsets.insert(s, [0.0, 40.0]);
    t.layout();
    assert_eq!(t.velocity(a), v0);
    assert_hero(t.visual(a), HeroRect { y: vis0.y - 40.0, ..vis0 }, 1e-3);
}

#[test]
fn clip_morph_lets_the_rounded_clip_own_the_corners() {
    let mut t = Harness::new();
    let cfg = SharedElementConfig::new().content(SharedContentMode::ClipMorph);
    let a = mount(&mut t, cfg, Some(THUMB));
    let b = t.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(a);
        let b = node(tx, NodeId::ROOT, shared("card", cfg));
        radius(tx, b, 24.0);
        b
    });
    t.rects.insert(b, HERO);
    t.layout();
    let pose = t.eng.pose(b).copied().expect("flying");
    assert!(pose.clip.is_some());
    assert_eq!((pose.radius, pose.radius_xy), (Some(0.0), Some((0.0, 0.0))));
    t.settle();
    assert!(t.eng.pose(b).is_none(), "the authored radius returns on settle");
}

#[test]
fn an_ancestor_transform_change_retargets_a_running_flight() {
    let mut t = Harness::new();
    let (g, a) = t.commit(|tx| {
        let g = node(tx, NodeId::ROOT, None);
        let a = node(tx, g, layout(LayoutAnimMode::Bounds));
        (g, a)
    });
    t.rects.insert(g, rect(0.0, 0.0, 400.0, 300.0));
    t.rects.insert(a, rect(0.0, 0.0, 50.0, 50.0));
    t.layout();
    t.rects.insert(a, rect(200.0, 0.0, 50.0, 50.0));
    t.layout();
    t.tick(4);
    let v = t.velocity(a);
    t.commit(|tx| {
        tx.edit::<Transform>(g).translate_y(100.0);
    });
    t.layout();
    assert_eq!(t.velocity(a), v, "retargeted, not restarted");
    t.settle();
    assert_hero(t.visual(a), h(rect(200.0, 100.0, 50.0, 50.0)), 1e-3);
}

#[test]
fn scrubbing_a_reduced_motion_cross_fade_moves_its_opacity() {
    let mut t = Harness::new();
    t.eng.set_preference(MotionPreference::Reduce);
    let cfg = SharedElementConfig::new().reduced_motion(ReducedMotionSharedMode::CrossFade);
    let _a = mount(&mut t, cfg, Some(THUMB));
    let b = mount(&mut t, cfg, Some(HERO));
    assert!(t.eng.scrub_shared(Key64::of("card"), 0.25, (0.0, 0.0)));
    let (_, dst) = nativeview_physics::alpha_compensated_crossfade(0.25);
    assert!((t.opacity(b) - dst).abs() < 1e-5);
    t.tick(30);
    assert!((t.opacity(b) - dst).abs() < 1e-5, "paused while scrubbing");
    assert!(t.eng.release_shared(Key64::of("card"), 0.0, 0.0, true));
    t.settle();
    assert_eq!(t.opacity(b), 1.0);
}

#[test]
fn taking_over_a_cross_fading_flight_releases_its_partner() {
    let mut t = Harness::new();
    let fade = SharedElementConfig::new().transition(SharedTransitionMode::CrossFade);
    let a = mount(&mut t, fade, Some(THUMB));
    let b = mount(&mut t, fade, Some(HERO));
    t.tick(5);
    assert!(t.opacity(a) > 0.0, "A cross-fades along");
    let c = t.commit(|tx| {
        let kids: Vec<_> = tx.store().children(NodeId::ROOT).iter().copied().filter(|&k| k != b).collect();
        tx.set_children(NodeId::ROOT, &kids);
        tx.remove(b);
        node(tx, NodeId::ROOT, shared("card", SharedElementConfig::new()))
    });
    t.rects.insert(c, rect(200.0, 400.0, 100.0, 100.0));
    t.layout();
    assert_eq!(t.opacity(a), 0.0, "A is covered again, no longer following a dead flight");
    t.settle();
    assert_eq!(t.opacity(a), 0.0);
}

#[test]
fn drop_ends_a_flight_held_at_its_source() {
    let mut t = Harness::new();
    let a = mount(&mut t, SharedElementConfig::new(), Some(THUMB));
    let b = t.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(a);
        node(tx, NodeId::ROOT, shared("card", SharedElementConfig::new()))
    });
    t.rects.insert(b, HERO);
    t.layout();
    let key = Key64::of("card");
    assert!(t.eng.scrub_shared(key, 0.5, (0.0, 0.0)));
    assert!(t.eng.release_shared(key, 0.0, 0.0, false));
    t.settle();
    assert!(t.eng.pose(b).is_some_and(|p| p.promote), "held at the source");
    assert!(t.eng.drop_shared(key));
    assert!(t.eng.pose(b).is_none() && !t.eng.has_promotions());
}

/// Removing the lead reveals the laid-out source with no layout pass to follow (the commit's
/// layout runs nothing for it); matching it on the next tick resolves its return flight's pose
/// right away, so a command applied on that tick (or a `dt == 0` tick) sees a resolved pose.
#[test]
fn matching_a_revealed_owner_resolves_its_pose_without_a_layout_pass() {
    let mut t = Harness::new();
    let a = mount(&mut t, SharedElementConfig::new(), Some(THUMB));
    let lead = mount(&mut t, SharedElementConfig::new(), Some(HERO));
    t.settle();
    assert_eq!(t.opacity(a), 0.0, "covered");
    t.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[a]);
        tx.remove(lead);
    });
    assert!(t.eng.has_pending_match(), "the revealed source waits for its match");
    assert!(t.eng.match_revealed());
    assert!(t.eng.pose(a).is_some_and(|p| p.promote), "return flight resolved by the match itself");
    assert_eq!(t.opacity(a), 1.0);
    assert!(!t.eng.tick(0.0), "nothing left for a zero-length tick");
    assert!(t.eng.pose(a).is_some(), "and the pose stays resolved");
}

/// A payload with an unknown `SharedLayer` (`2`) or a reserved header bit (`1 << 17`) is
/// rejected, never decoded into a default layer.
#[test]
fn layout_projection_payloads_reject_unknown_layers_and_reserved_bits() {
    use nativeview_abi::Key64;
    use nativeview_store::FlatResource;
    let spec = LayoutProjection {
        layout_id: Key64::of("card"),
        shared: SharedElementConfig::new().layer(crate::projection::SharedLayer::InPlace),
        ..LayoutProjection::new(LayoutAnimMode::Bounds)
    };
    let mut words = Vec::new();
    assert!(spec.write_words(&mut words));
    let bytes = |w: &[u32]| w.iter().flat_map(|x| x.to_ne_bytes()).collect::<Vec<u8>>();
    assert_eq!(LayoutProjection::decode_bytes(&bytes(&words)), Some(spec), "round trip");
    for (bits, what) in [(2u32 << 20, "unknown layer"), (1 << 17, "reserved bit")] {
        let mut bad = words.clone();
        bad[0] = (bad[0] & !(0xF << 20)) | bits;
        assert_eq!(LayoutProjection::decode_bytes(&bytes(&bad)), None, "{what}");
    }
}
