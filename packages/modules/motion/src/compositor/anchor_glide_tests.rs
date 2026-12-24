//! SkiaBackend + CompositorScene + MotionDriver parity tests for interruptible `anchor-fill`
//! geometry glide/morph (Finding #6): zero relayout, child lockstep, mid-flight hit-testing,
//! spring velocity interruption, scroll-only synchronous shift, hidden ancestor gating, and
//! `prefers-reduced-motion` snap & opt-out.

use nativeview_abi::{ColorRgba, EventSet, FlexDirection, InteractionEvent, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use crate::{
    EasingCurve, Motion, SpringSpec, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, Display, Interaction, Layout, Position, Responsive, Scroll,
    ScrollAxes, Visual,
};

use super::MotionDriver;

fn make_skia() -> SkiaBackend {
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 },
    );
    skia
}

fn assert_rect_near(actual: LayoutRect, expected: LayoutRect, eps: f32, label: &str) {
    assert!(
        (actual.x - expected.x).abs() <= eps
            && (actual.y - expected.y).abs() <= eps
            && (actual.width - expected.width).abs() <= eps
            && (actual.height - expected.height).abs() <= eps,
        "{label}: expected {expected:?}, got {actual:?} (eps={eps})"
    );
}

#[test]
fn skia_anchor_fill_glides_with_zero_relayout_child_lockstep_and_mid_flight_hit_test() {
    let mut skia = make_skia();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (t0, t1, pill, badge) = {
        let mut tx = store.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let spacer = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        let badge = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, spacer, t1]);
        tx.set_children(pill, &[badge]);

        tx.edit::<Layout>(bar).flex_direction(FlexDirection::Row).width(Length::points(360.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Responsive>(t0).anchor_name("t0");
        tx.edit::<Layout>(spacer).width(Length::points(140.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t1).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("t1");

        tx.edit::<Layout>(pill).position(Position::Absolute).padding_left(Length::points(6.0)).padding_top(Length::points(4.0));
        tx.edit::<Visual>(pill).background(ColorRgba::rgb(51, 128, 255).into());
        tx.edit::<Interaction>(pill).listeners(EventSet::EMPTY.with(InteractionEvent::Press));
        tx.edit::<Responsive>(pill)
            .anchor_target("t0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::new([
            TransitionSpec::inset(200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Width, 200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Height, 200).easing(EasingCurve::Linear),
        ])));

        tx.edit::<Layout>(badge).width(Length::points(12.0)).height(Length::points(12.0));
        tx.commit_into(&mut changes);
        (t0, t1, pill, badge)
    };

    // Initial mount: pill seeds cleanly at t0 (no fly-in from 0,0,0,0), display link sleeps.
    skia.commit(&store, &changes).expect("commit 0");
    assert!(!skia.needs_next_frame());
    let r0 = skia.layout_of(t0).unwrap();
    let r1 = skia.layout_of(t1).unwrap();
    assert_rect_near(skia.visual_rect_of(&store, pill).unwrap(), r0, 1e-3, "initial pill");

    // Retarget pill from t0 (0,0,60x30) to t1 (200,0,100x40).
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(pill).anchor_target("t1");
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("commit retarget");
    assert!(skia.needs_next_frame());
    // Commit frame holds starting rect r0 (zero 1-frame flash).
    assert_rect_near(skia.visual_rect_of(&store, pill).unwrap(), r0, 1e-3, "commit frame holds r0");
    assert_eq!(skia.scene().transform_for_node(pill).unwrap().base_x, r0.x);

    // Advance 100ms (50% linear midpoint -> x=100, w=80, h=35; badge at x=106, y=4).
    let layout_syncs_before = skia.scene().stats().layout_tree_syncs;
    assert!(skia.advance_animations(&store, 0.1));
    assert_eq!(
        skia.scene().stats().layout_tree_syncs,
        layout_syncs_before,
        "glide frames must NEVER trigger full layout_tree_syncs"
    );
    let mid_expected = LayoutRect { x: 100.0, y: 0.0, width: 80.0, height: 35.0 };
    assert_rect_near(skia.visual_rect_of(&store, pill).unwrap(), mid_expected, 1e-2, "50% visual rect");
    let tf_pill = skia.scene().transform_for_node(pill).unwrap();
    assert!((tf_pill.base_x - 100.0).abs() < 1e-2 && (tf_pill.width - 80.0).abs() < 1e-2);
    let tf_badge = skia.scene().transform_for_node(badge).unwrap();
    assert!(
        (tf_badge.base_x - 106.0).abs() < 1e-2 && (tf_badge.base_y - 4.0).abs() < 1e-2,
        "badge must translate in lockstep with gliding pill: {tf_badge:?}"
    );
    // Mid-flight hit-test hits gliding pill at midpoint (140, 17) and misses origin (30, 15) & destination (250, 20)!
    assert_eq!(skia.hit_test(&store, 140.0, 17.0), Some(pill));
    assert_eq!(skia.hit_test(&store, 30.0, 15.0), None);
    assert_eq!(skia.hit_test(&store, 250.0, 20.0), None);

    // Advance final 100ms -> settles cleanly to r1 and display link sleeps.
    assert!(!skia.advance_animations(&store, 0.1));
    assert!(!skia.needs_next_frame());
    assert_rect_near(skia.visual_rect_of(&store, pill).unwrap(), r1, 1e-3, "settled pill");
    assert_eq!(skia.hit_test(&store, 250.0, 20.0), Some(pill));
    let tf_badge_end = skia.scene().transform_for_node(badge).unwrap();
    assert!((tf_badge_end.base_x - (r1.x + 6.0)).abs() < 1e-3);
}

#[test]
fn skia_anchor_glide_spring_interruption_scroll_shift_hidden_and_reduced_motion() {
    let mut skia = make_skia();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (scroller, hidden_anc, hidden_pill, pill) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let a = tx.create();
        let b = tx.create();
        let tail = tx.create();
        let pill = tx.create();
        let h_anc = tx.create();
        let h_target = tx.create();
        let h_pill = tx.create();
        tx.set_children(NodeId::ROOT, &[sc, pill, h_anc]);
        tx.set_children(sc, &[a, b, tail]);
        tx.set_children(h_anc, &[h_target, h_pill]);

        tx.edit::<Layout>(sc).flex_direction(FlexDirection::Column).width(Length::points(200.0)).height(Length::points(120.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(a).width(Length::points(120.0)).height(Length::points(40.0)).flex_shrink(0.0);
        tx.edit::<Responsive>(a).anchor_name("sa");
        tx.edit::<Layout>(b).width(Length::points(120.0)).height(Length::points(40.0)).flex_shrink(0.0);
        tx.edit::<Responsive>(b).anchor_name("sb");
        tx.edit::<Layout>(tail).width(Length::points(120.0)).height(Length::points(400.0)).flex_shrink(0.0);

        tx.edit::<Layout>(pill).position(Position::Fixed);
        tx.edit::<Responsive>(pill).anchor_target("sa").anchor_placement(AnchorPlacement::Inset).anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::geometry_spring(SpringSpec::snappy())));

        // Hidden ancestor subtree must never seed (0,0,0,0) or fly in on reveal.
        tx.edit::<Layout>(h_anc).display(Display::None).padding_left(Length::points(80.0));
        tx.edit::<Layout>(h_target).width(Length::points(70.0)).height(Length::points(30.0));
        tx.edit::<Responsive>(h_target).anchor_name("ht");
        tx.edit::<Layout>(h_pill).position(Position::Absolute);
        tx.edit::<Responsive>(h_pill).anchor_target("ht").anchor_placement(AnchorPlacement::Inset).anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(h_pill).transitions(Some(&Transitions::geometry(200)));

        tx.commit_into(&mut changes);
        (sc, h_anc, h_pill, pill)
    };
    skia.commit(&store, &changes).expect("commit 0");
    assert!(!skia.needs_next_frame());

    // 1. Scroll-only update shifts pill synchronously without launching a spring!
    let _ = skia.set_scroll_offset(&store, scroller, 0.0, 25.0);
    assert!(!skia.needs_next_frame(), "scroll-only anchor update must NOT launch a spring");
    assert!((skia.visual_rect_of(&store, pill).unwrap().y + 25.0).abs() < 1e-2);

    // 2. Retarget sa -> sb, step 3 frames, interrupt back to sa -> preserves velocity (no snap!).
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(pill).anchor_target("sb");
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("to sb");
    for _ in 0..3 {
        assert!(skia.advance_animations(&store, 1.0 / 60.0));
    }
    let y_mid = skia.visual_rect_of(&store, pill).unwrap().y;
    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(pill).anchor_target("sa");
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("interrupt back to sa");
    let y_after_interrupt = skia.visual_rect_of(&store, pill).unwrap().y;
    assert!(
        (y_after_interrupt - y_mid).abs() < 1e-2,
        "mid-flight spring interruption must not snap: mid={y_mid}, after={y_after_interrupt}"
    );
    // Next tick carries positive downward momentum briefly before reversing toward sa!
    let _ = skia.advance_animations(&store, 1.0 / 240.0);
    let y_carry = skia.visual_rect_of(&store, pill).unwrap().y;
    assert!(y_carry > y_mid, "spring interruption must carry velocity before reversing: {y_mid} -> {y_carry}");

    // 3. Enabling reduced motion mid-flight snaps immediately to canonical rect.
    skia.set_reduce_animations(&store, true);
    assert!(!skia.needs_next_frame());
    assert!((skia.visual_rect_of(&store, pill).unwrap().y + 25.0).abs() < 1e-2);

    // 4. Reveal hidden ancestor -> h_pill seeds directly at h_target (no fly-in from 0,0,0,0).
    skia.set_reduce_animations(&store, false);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(hidden_anc).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("reveal hidden");
    assert!(!skia.needs_next_frame(), "revealing hidden ancestor must not fly in from (0,0,0,0)");
    let r_hp = skia.visual_rect_of(&store, hidden_pill).unwrap();
    assert!((r_hp.x - 80.0).abs() < 1e-2 && (r_hp.width - 70.0).abs() < 1e-2);
}

#[test]
fn in_place_redefine_transitions_refreshes_rect_specs_and_cancels_active_glide() {
    use nativeview_store::wire::WireDecoder;
    use super::tests::build_redefine_resource_frame;

    let mut skia = make_skia();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (t0, t1, pill, badge) = {
        let mut tx = store.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let spacer = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        let badge = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, spacer, t1]);
        tx.set_children(pill, &[badge]);

        tx.edit::<Layout>(bar).flex_direction(FlexDirection::Row).width(Length::points(360.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Responsive>(t0).anchor_name("rt0");
        tx.edit::<Layout>(spacer).width(Length::points(140.0)).height(Length::points(40.0));
        tx.edit::<Layout>(t1).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("rt1");

        tx.edit::<Layout>(pill).position(Position::Absolute).padding_left(Length::points(6.0));
        tx.edit::<Responsive>(pill)
            .anchor_target("rt0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        // Start with 0ms instant transition.
        tx.edit::<Motion>(pill).transitions_ephemeral(&Transitions::new([
            TransitionSpec::inset(0),
            TransitionSpec::new(TransitionProperty::Width, 0),
            TransitionSpec::new(TransitionProperty::Height, 0),
        ]));
        tx.edit::<Layout>(badge).width(Length::points(10.0)).height(Length::points(10.0));
        tx.commit_into(&mut changes);
        (t0, t1, pill, badge)
    };
    skia.commit(&store, &changes).expect("initial commit");
    let r0 = skia.layout_of(t0).unwrap();
    let r1 = skia.layout_of(t1).unwrap();

    // 1. Redefine `Transitions` in-place (0 touched nodes) to 200ms linear geometry -> next retarget glides!
    let tr_rid = store.row::<Motion>(pill).transitions();
    let linear_geom = Transitions::new([
        TransitionSpec::inset(200).easing(EasingCurve::Linear),
        TransitionSpec::new(TransitionProperty::Width, 200).easing(EasingCurve::Linear),
        TransitionSpec::new(TransitionProperty::Height, 200).easing(EasingCurve::Linear),
    ]);
    let frame = build_redefine_resource_frame(tr_rid, &linear_geom);
    let mut dec = WireDecoder::default();
    {
        let mut tx = store.tx();
        dec.apply(&mut tx, &frame).expect("redefine Transitions");
        tx.commit_into(&mut changes);
    }
    assert!(changes.created.is_empty() && changes.touched.is_empty());
    skia.commit(&store, &changes).expect("redef commit");

    {
        let mut tx = store.tx();
        tx.edit::<Responsive>(pill).anchor_target("rt1");
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("retarget to rt1");
    assert!(skia.needs_next_frame(), "in-place redefined Transitions must refresh cached rect_specs");
    assert_rect_near(skia.visual_rect_of(&store, pill).unwrap(), r0, 1e-2, "holds r0 on commit");
    assert!(skia.advance_animations(&store, 0.1));
    assert!((skia.visual_rect_of(&store, pill).unwrap().x - 100.0).abs() < 1e-2);
    assert!((skia.scene().transform_for_node(badge).unwrap().base_x - 106.0).abs() < 1e-2);

    // 2. Redefine `Transitions` in-place to empty mid-glide -> cancels active glide & descendant overrides!
    let clear_frame = build_redefine_resource_frame(tr_rid, &Transitions::new([]));
    {
        let mut tx = store.tx();
        dec.apply(&mut tx, &clear_frame).expect("clear Transitions");
        tx.commit_into(&mut changes);
    }
    assert!(changes.created.is_empty() && changes.touched.is_empty());
    skia.commit(&store, &changes).expect("clear commit");
    assert!(!skia.needs_next_frame(), "clearing Transitions in-place must cancel active rect glide");
    assert_rect_near(skia.visual_rect_of(&store, pill).unwrap(), r1, 1e-2, "pill snapped to r1");
    assert!((skia.scene().transform_for_node(badge).unwrap().base_x - (r1.x + 6.0)).abs() < 1e-2);
}
