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

#[test]
fn canonical_viewport_rects_include_sticky_overlay_and_scaled_scroller_deltas() {
    let mut t = Harness::new();
    // 1. Sticky offset on a node shifts its canonical viewport rect cleanly.
    let (scroller, sticky_header, item) = t.commit(|tx| {
        let s = node(tx, NodeId::ROOT, None);
        let h = node(tx, s, None);
        let item = node(tx, h, layout(LayoutAnimMode::Bounds));
        (s, h, item)
    });
    t.rects.insert(scroller, rect(0.0, 0.0, 300.0, 400.0));
    t.rects.insert(sticky_header, rect(0.0, 20.0, 300.0, 40.0));
    t.rects.insert(item, rect(10.0, 24.0, 80.0, 30.0));
    t.offsets.insert(scroller, [0.0, 100.0]);
    t.sticky.insert(sticky_header, [0.0, 100.0]);
    t.layout();
    let v = t.eng.static_view(t.eng.slot_of(item).unwrap()).unwrap();
    assert!((v.y - 24.0).abs() < 1e-3, "sticky +100 cancels scroll -100 (got y={})", v.y);

    // 2. Overlay-origin delta shifts a descendant and isolates it from outer scroll/transforms.
    let (outer_scroll, overlay_root, ov_child) = t.commit(|tx| {
        let os = node(tx, NodeId::ROOT, None);
        tx.edit::<Transform>(os).scale_x(2.0).scale_y(2.0);
        let ov = node(tx, os, None);
        let c = node(tx, ov, layout(LayoutAnimMode::Bounds));
        (os, ov, c)
    });
    t.rects.insert(outer_scroll, rect(0.0, 0.0, 400.0, 400.0));
    t.rects.insert(overlay_root, rect(10.0, 10.0, 120.0, 80.0));
    t.rects.insert(ov_child, rect(20.0, 30.0, 50.0, 20.0));
    t.offsets.insert(outer_scroll, [0.0, 75.0]);
    t.overlay_deltas.insert(overlay_root, [140.0, 90.0]);
    t.layout();
    let ov_v = t.eng.static_view(t.eng.slot_of(ov_child).unwrap()).unwrap();
    assert!((ov_v.x - 160.0).abs() < 1e-3 && (ov_v.y - 120.0).abs() < 1e-3, "got {ov_v:?}");

    // 3. Node inside a 2x scaled scroller uses exact scaled viewport scroll delta (-100) for its
    // canonical viewport rect and unscaled scroll (-50) for its promoted top-layer parent map.
    let (scaled_sc, src) = t.commit(|tx| {
        let sc = node(tx, NodeId::ROOT, None);
        tx.edit::<Transform>(sc).scale_x(2.0).scale_y(2.0);
        let a = node(tx, sc, layout(LayoutAnimMode::Bounds));
        (sc, a)
    });
    t.rects.insert(scaled_sc, rect(0.0, 0.0, 200.0, 200.0));
    t.rects.insert(src, rect(10.0, 100.0, 40.0, 40.0));
    t.offsets.insert(scaled_sc, [0.0, 50.0]);
    t.layout();
    let src_slot = t.eng.slot_of(src).unwrap();
    let pm_non_promoted = t.eng.parent_map(src_slot, false, false);
    let pm_promoted = t.eng.parent_map(src_slot, true, true);
    assert!(
        (pm_non_promoted[5] - (-200.0)).abs() < 1e-3,
        "2x scale around center (100,100) + scaled scroll -100 yields ty=-200, got {}",
        pm_non_promoted[5]
    );
    assert!(
        (pm_promoted[5] - (-50.0)).abs() < 1e-3,
        "promoted parent_map matches LaidOutScene::promoted_box (untransformed scroll -50), got {}",
        pm_promoted[5]
    );
}

#[test]
fn nested_projecting_sticky_header_and_child_scroll_without_double_counting() {
    for scale in [1.0f32, 2.0] {
        let mut t = Harness::new();
        let (scroller, header, child) = t.commit(|tx| {
            let s = node(tx, NodeId::ROOT, None);
            let h = node(tx, s, layout(LayoutAnimMode::Bounds));
            if (scale - 1.0).abs() > 1e-3 {
                tx.edit::<Transform>(h).scale_x(scale).scale_y(scale);
            }
            let c = node(tx, h, layout(LayoutAnimMode::Bounds));
            (s, h, c)
        });
        t.rects.insert(scroller, rect(0.0, 0.0, 300.0, 400.0));
        t.rects.insert(header, rect(0.0, 20.0, 100.0, 100.0)); // center (50, 70)
        t.rects.insert(child, rect(50.0, 70.0, 10.0, 10.0)); // center (55, 75), +5,+5 from header center
        t.layout();

        let h_slot = t.eng.slot_of(header).unwrap();
        let c_slot = t.eng.slot_of(child).unwrap();

        // Step 1: scroll=50, header sticky=30 -> header pins at y=0 (net viewport shift -20).
        t.offsets.insert(scroller, [0.0, 50.0]);
        t.sticky.insert(header, [0.0, 30.0]);
        let offsets = |id: NodeId| {
            (
                t.sticky.get(&id).copied().unwrap_or([0.0; 2]),
                t.overlay_deltas.get(&id).copied(),
            )
        };
        t.eng.set_scroll_offset_with_offsets(scroller, 0.0, 50.0, offsets);
        let hv1 = t.eng.static_view(h_slot).unwrap();
        let cv1 = t.eng.static_view(c_slot).unwrap();
        // Header effective box is (0, 50, 100, 100) scrolled by -50 => (0, 0, 100, 100), center (50, 50).
        // Child center is +5,+5 from header center, scaled by `scale` => (50 + 5*scale, 50 + 5*scale).
        assert!((hv1.y - 0.0).abs() < 1e-3, "scale={scale}: step1 header y={}", hv1.y);
        let expect_c_cx = 50.0 + 5.0 * scale;
        let expect_c_cy = 50.0 + 5.0 * scale;
        assert!(
            ((cv1.x + cv1.width * 0.5) - expect_c_cx).abs() < 1e-3
                && ((cv1.y + cv1.height * 0.5) - expect_c_cy).abs() < 1e-3,
            "scale={scale}: step1 child={cv1:?}, expected center=({expect_c_cx}, {expect_c_cy})"
        );
        assert!(
            t.eng.pose(header).is_none_or(|p| !p.has_transform())
                && t.eng.pose(child).is_none_or(|p| !p.has_transform()),
            "scale={scale}: step1 poses must stay settled without spurious FLIP"
        );

        // Step 2: scroll=100, header sticky=80 -> header stays pinned at y=0 (net delta 0!).
        t.offsets.insert(scroller, [0.0, 100.0]);
        t.sticky.insert(header, [0.0, 80.0]);
        let offsets2 = |id: NodeId| {
            (
                t.sticky.get(&id).copied().unwrap_or([0.0; 2]),
                t.overlay_deltas.get(&id).copied(),
            )
        };
        t.eng.set_scroll_offset_with_offsets(scroller, 0.0, 100.0, offsets2);
        let hv2 = t.eng.static_view(h_slot).unwrap();
        let cv2 = t.eng.static_view(c_slot).unwrap();
        assert!((hv2.y - 0.0).abs() < 1e-3, "scale={scale}: step2 pinned header y={}", hv2.y);
        assert!(
            ((cv2.x + cv2.width * 0.5) - expect_c_cx).abs() < 1e-3
                && ((cv2.y + cv2.height * 0.5) - expect_c_cy).abs() < 1e-3,
            "scale={scale}: step2 pinned child={cv2:?}, expected center=({expect_c_cx}, {expect_c_cy})"
        );
        assert!(
            t.eng.pose(header).is_none_or(|p| !p.has_transform())
                && t.eng.pose(child).is_none_or(|p| !p.has_transform()),
            "scale={scale}: step2 poses must stay settled while pinned"
        );
    }
}

#[test]
fn non_projecting_scaled_sticky_ancestor_uses_outer_transforms_only() {
    let mut t = Harness::new();
    let (outer, mid, item) = t.commit(|tx| {
        let o = node(tx, NodeId::ROOT, None);
        tx.edit::<Transform>(o).scale_x(3.0).scale_y(3.0);
        let m = node(tx, o, None);
        tx.edit::<Transform>(m).scale_x(2.0).scale_y(2.0);
        let i = node(tx, m, layout(LayoutAnimMode::Bounds));
        (o, m, i)
    });
    t.rects.insert(outer, rect(0.0, 0.0, 0.0, 0.0)); // scales 3x around (0, 0)
    t.rects.insert(mid, rect(0.0, 0.0, 100.0, 100.0)); // scales 2x around (50, 50)
    t.rects.insert(item, rect(50.0, 50.0, 10.0, 10.0)); // center (55, 55), +5,+5 from mid center
    t.sticky.insert(mid, [0.0, 100.0]);
    t.layout();

    let slot = t.eng.slot_of(item).unwrap();
    let v1 = t.eng.static_view(slot).unwrap();
    // Mid's sticky (+100) is scaled ONLY by outer (3x -> +300), NOT by mid's own 2x!
    // Mid scales item center (55,55) -> (60,60), + sticky (0,100) -> (60,160), outer 3x -> (180,480).
    assert!(
        ((v1.x + v1.width * 0.5) - 180.0).abs() < 1e-3
            && ((v1.y + v1.height * 0.5) - 480.0).abs() < 1e-3,
        "expected center (180, 480), got {v1:?}"
    );

    // Updating sticky from 100 -> 150 via set_scroll_offset_with_offsets shifts by outer 3x * 50 = +150 -> (180, 630).
    t.sticky.insert(mid, [0.0, 150.0]);
    let offsets = |id: NodeId| {
        (
            t.sticky.get(&id).copied().unwrap_or([0.0; 2]),
            t.overlay_deltas.get(&id).copied(),
        )
    };
    t.eng.set_scroll_offset_with_offsets(outer, 0.0, 0.0, offsets);
    let v2 = t.eng.static_view(slot).unwrap();
    assert!(
        ((v2.x + v2.width * 0.5) - 180.0).abs() < 1e-3
            && ((v2.y + v2.height * 0.5) - 630.0).abs() < 1e-3,
        "expected center (180, 630), got {v2:?}"
    );
}
