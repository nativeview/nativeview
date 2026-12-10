//! Regressions from the FLIP / shared-element review: a tracked node gaining a shared key needs a
//! layout pass, between-commit box refreshes never consume a reparent, the longest flight's
//! spring is reported for pre-sampling adapters, and `ProjectionHandle::drop_shared`.

use nativeview_physics::SpringSpec;

use super::*;
use crate::projection::{ProjectionCommand, ProjectionHandle};

const THUMB: LayoutRect = LayoutRect { x: 16.0, y: 40.0, width: 80.0, height: 80.0 };
const HERO: LayoutRect = LayoutRect { x: 0.0, y: 0.0, width: 390.0, height: 260.0 };

#[test]
fn gaining_or_changing_a_layout_id_needs_a_layout_pass() {
    let mut t = Harness::new();
    let a = t.commit(|tx| node(tx, NodeId::ROOT, layout(LayoutAnimMode::Bounds)));
    t.rects.insert(a, THUMB);
    t.layout();
    assert!(!t.eng.needs_layout());
    t.commit(|tx| write_layout_projection(tx, a, shared("card", SharedElementConfig::new())));
    assert!(t.eng.needs_layout(), "the new key is claimed at the next layout");
    t.layout();
    assert!(!t.eng.needs_layout());
    t.commit(|tx| write_layout_projection(tx, a, shared("other", SharedElementConfig::new())));
    assert!(t.eng.needs_layout(), "a changed key is claimed again");
    t.layout();
    // An unrelated spec edit (same key) needs nothing.
    let cfg = SharedElementConfig::new().departed_ttl_ms(10);
    t.commit(|tx| write_layout_projection(tx, a, shared("other", cfg)));
    assert!(!t.eng.needs_layout());
}

#[test]
fn refreshing_rects_before_a_commit_keeps_the_reparent_for_the_layout_pass() {
    let mut t = Harness::new();
    let (left, right, card) = t.commit(|tx| {
        let left = node(tx, NodeId::ROOT, None);
        let right = node(tx, NodeId::ROOT, None);
        let card = node(tx, left, shared("card", SharedElementConfig::new()));
        (left, right, card)
    });
    t.rects.insert(left, rect(0.0, 0.0, 200.0, 400.0));
    t.rects.insert(right, rect(200.0, 0.0, 200.0, 400.0));
    t.rects.insert(card, THUMB);
    t.layout();
    // The store commits the move first; the DOM still shows the previous frame, which the
    // adapter re-reads (the page scrolled by 10 px meanwhile).
    t.commit(|tx| {
        tx.set_children(left, &[]);
        tx.set_children(right, &[card]);
    });
    let scrolled = rect(THUMB.x, THUMB.y - 10.0, THUMB.width, THUMB.height);
    t.eng.refresh_rects(|id| (id == card).then_some(scrolled));
    assert!(t.eng.pose(card).is_none(), "a refresh starts nothing");
    t.rects.insert(card, rect(260.0, 120.0, 80.0, 80.0));
    t.layout();
    let p = t.eng.pose(card).copied().expect("LiveTransfer flight");
    assert!(p.promote, "the reparented shared node flies in the top layer");
    assert_hero(t.visual(card), h(scrolled), 1e-3);
}

#[test]
fn refreshed_rects_shift_flights_instead_of_starting_new_ones() {
    let mut t = Harness::new();
    let a = t.commit(|tx| node(tx, NodeId::ROOT, layout(LayoutAnimMode::Bounds)));
    t.rects.insert(a, rect(0.0, 0.0, 50.0, 50.0));
    t.layout();
    t.rects.insert(a, rect(0.0, 200.0, 50.0, 50.0));
    t.layout();
    t.tick(5);
    let (v0, vis0) = (t.velocity(a), t.visual(a));
    t.rects.insert(a, rect(0.0, 160.0, 50.0, 50.0));
    t.eng.refresh_rects(|_| Some(rect(0.0, 160.0, 50.0, 50.0)));
    assert_eq!(t.velocity(a), v0, "velocity untouched");
    assert!((t.visual(a).y - (vis0.y - 40.0)).abs() < 1e-3, "carried by the scroll");
    // A resting node whose box only scrolled does not animate at the next layout.
    t.settle();
    t.eng.refresh_rects(|_| Some(rect(0.0, 100.0, 50.0, 50.0)));
    t.rects.insert(a, rect(0.0, 100.0, 50.0, 50.0));
    t.layout();
    assert!(t.eng.pose(a).is_none());
}

#[test]
fn the_longest_flight_reports_its_spring() {
    let mut t = Harness::new();
    let slow = SpringSpec { stiffness: 40.0, ..SpringSpec::snappy() };
    let (a, b) = t.commit(|tx| {
        let a = node(tx, NodeId::ROOT, layout(LayoutAnimMode::Bounds));
        let b = node(tx, NodeId::ROOT, Some(LayoutProjection { spring: Some(slow), ..LayoutProjection::new(LayoutAnimMode::Bounds) }));
        (a, b)
    });
    assert_eq!(t.eng.longest_flight_spring(), None);
    t.rects.insert(a, rect(0.0, 0.0, 50.0, 50.0));
    t.rects.insert(b, rect(0.0, 100.0, 50.0, 50.0));
    t.layout();
    t.rects.insert(a, rect(300.0, 0.0, 50.0, 50.0));
    t.rects.insert(b, rect(300.0, 100.0, 50.0, 50.0));
    t.layout();
    assert_eq!(t.eng.longest_flight_spring(), Some(slow));
}

#[test]
fn handle_drop_shared_ends_the_flight() {
    let mut t = Harness::new();
    let a = t.commit(|tx| node(tx, NodeId::ROOT, shared("card", SharedElementConfig::new())));
    t.rects.insert(a, THUMB);
    t.layout();
    let b = t.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(a);
        node(tx, NodeId::ROOT, shared("card", SharedElementConfig::new()))
    });
    t.rects.insert(b, HERO);
    t.layout();
    let key = Key64::of("card");
    assert!(t.eng.has_shared_flight(key));
    assert_eq!(ProjectionCommand::Drop { layout_id: key }.layout_id(), key);
    let handle = ProjectionHandle::default();
    handle.drop_shared(key);
    assert!(handle.apply_to(&mut t.eng));
    assert!(!t.eng.has_shared_flight(key) && t.eng.pose(b).is_none());
}

#[test]
fn changing_a_layout_id_mid_cross_fade_drops_the_flight_and_the_partner() {
    use crate::projection::SharedTransitionMode;
    let fade = SharedElementConfig::new().transition(SharedTransitionMode::CrossFade);
    let start = |t: &mut Harness| {
        let a = t.commit(|tx| node(tx, NodeId::ROOT, shared("card", fade)));
        t.rects.insert(a, THUMB);
        t.layout();
        let b = t.commit(|tx| node(tx, NodeId::ROOT, shared("card", fade)));
        t.rects.insert(b, HERO);
        t.layout();
        t.tick(5);
        assert!(t.eng.pose(a).is_some_and(|p| p.opacity.is_some_and(|o| o > 0.0)), "A cross-fades along");
        (a, b)
    };
    // The source leaves the key: it stops following, and the lead flies on without fading it.
    let mut t = Harness::new();
    let (a, b) = start(&mut t);
    t.commit(|tx| write_layout_projection(tx, a, shared("other", fade)));
    assert!(t.eng.pose(a).is_none_or(|p| p.opacity.is_none()), "no stale follow pose");
    assert!(t.eng.pose(b).is_some_and(|p| p.opacity.is_none() && p.promote), "the lead keeps flying, unfaded");
    // The lead leaves the key: its shared flight ends and the source is released.
    let mut t = Harness::new();
    let (a, b) = start(&mut t);
    t.commit(|tx| write_layout_projection(tx, b, layout(LayoutAnimMode::Bounds)));
    assert!(!t.eng.is_flying(b) && t.eng.pose(b).is_none(), "the shared flight ended");
    assert!(t.eng.pose(a).is_none_or(|p| p.opacity.is_none()), "the source no longer follows a dead flight");
}
