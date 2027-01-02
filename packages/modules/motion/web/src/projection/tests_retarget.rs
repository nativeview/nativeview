//! Projection retargeting and zero-currentTime wall-clock fallback tests.

use nativeview_motion::{LayoutAnimMode, LayoutProjection, SharedElementConfig};
use nativeview_store::NodeId;

use super::tests::{anim, child, parse, rect, shared, Page};

#[test]
fn zero_current_time_commits_advance_by_wall_time_and_settle() {
    let mut p = Page::new();
    let (a, _) = p.commit(
        None,
        |tx| child(tx, Some(LayoutProjection::new(LayoutAnimMode::Position))),
        |p, &a| p.set(a, rect(0.0, 0.0, 40.0, 20.0)),
    );
    p.now_ms = 16.0;
    let (_, plan0) = p.commit(
        None,
        |tx| tx.set_children(NodeId::ROOT, &[a]),
        |p, _| p.set(a, rect(160.0, 0.0, 40.0, 20.0)),
    );
    let tx0 = parse(&anim(&plan0, a).frames[0].transform)[0];
    assert!((tx0 + 160.0).abs() < 1e-2, "expected initial inversion -160px, got {tx0}");

    // Simulate 60fps sibling commits where newly launched WAAPI animations report `currentTime == 0.0`.
    let mut last_plan = plan0;
    for _ in 0..80 {
        p.now_ms += 16.666;
        let (_, plan) = p.commit(
            Some(0.0),
            |tx| tx.set_children(NodeId::ROOT, &[a]),
            |_, _| {},
        );
        last_plan = plan;
    }
    assert!(
        last_plan.is_empty(),
        "repeated 60fps commits with currentTime == 0.0 must advance by wall time and settle, got {last_plan:?}"
    );
}

#[test]
fn wall_time_fallback_respects_time_scale_and_ignores_non_finite_clocks() {
    let mut p = Page::new();
    p.web.set_time_scale(0.25);
    let (a, _) = p.commit(
        None,
        |tx| child(tx, Some(LayoutProjection::new(LayoutAnimMode::Position))),
        |p, &a| p.set(a, rect(0.0, 0.0, 40.0, 20.0)),
    );
    p.now_ms = 100.0;
    let (_, plan0) = p.commit(
        None,
        |tx| tx.set_children(NodeId::ROOT, &[a]),
        |p, _| p.set(a, rect(160.0, 0.0, 40.0, 20.0)),
    );
    let tx0 = parse(&anim(&plan0, a).frames[0].transform)[0];

    // A non-finite timestamp must not poison `clock_ms` or stall subsequent commits.
    p.now_ms = f64::NAN;
    let (_, plan_nan) = p.commit(Some(0.0), |tx| tx.set_children(NodeId::ROOT, &[a]), |_, _| {});
    let tx_nan = parse(&anim(&plan_nan, a).frames[0].transform)[0];
    assert!((tx_nan - tx0).abs() < 1e-2, "NaN clock should advance by 0 without corrupting pose");

    // 400ms of wall time at 0.25x = 100ms of flight time: must advance partway, not settle yet.
    p.now_ms = 500.0;
    let (_, plan_slow) = p.commit(Some(0.0), |tx| tx.set_children(NodeId::ROOT, &[a]), |_, _| {});
    let tx_slow = parse(&anim(&plan_slow, a).frames[0].transform)[0];
    assert!(
        tx_slow > tx0 + 10.0 && tx_slow < -5.0,
        "0.25x wall-time fallback should advance partway (tx0={tx0}, tx_slow={tx_slow})"
    );
}

#[test]
fn moving_a_placeholder_retargets_the_flight_without_moving_its_live_center() {
    let mut p = Page::new();
    let cfg = SharedElementConfig::new();
    p.commit(None, |tx| child(tx, shared(cfg)), |p, &n| p.set(n, rect(10.0, 0.0, 50.0, 40.0)));
    let (detail, _) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &n| p.set(n, rect(20.0, 200.0, 200.0, 120.0)));
    let mut state = p.web.state();
    state.advance(70.0, Some(0.07));
    let before = *state.engine.flight_of(detail).unwrap();
    state.engine.refresh_rects(|n| (n == detail).then_some(rect(20.0, 128.0, 200.0, 120.0)));
    let after = state.engine.flight_of(detail).unwrap();
    assert_eq!(before.sample().current_rect, after.sample().current_rect);
    assert_eq!(after.to_rect().y, 128.0);
    let next = super::plan_projection(&state.engine);
    let planned = anim(&next, detail);
    assert_eq!(planned.layout.unwrap().y, 128.0);
    assert!(planned.promote);
}

fn adaptive_page() -> (Page, NodeId, nativeview_abi::Key64) {
    let mut page = Page::new();
    let cfg = SharedElementConfig::new();
    page.web.set_adaptive_duration(Some(nativeview_motion::AdaptiveDurationSpec::PROJECTION));
    page.commit(None, |tx| child(tx, shared(cfg)), |p, &n| p.set(n, rect(10.0, 0.0, 50.0, 40.0)));
    let (id, _) = page.commit(None, |tx| child(tx, shared(cfg)), |p, &n| p.set(n, rect(20.0, 200.0, 200.0, 120.0)));
    (page, id, nativeview_abi::Key64::of("photo"))
}

#[test]
fn adaptive_zero_duration_release_never_plans_a_promoted_midair_hold() {
    let (page, id, key) = adaptive_page();
    let mut state = page.web.state();
    let engine = &mut state.engine;
    engine.set_adaptive_duration(Some(nativeview_motion::AdaptiveDurationSpec {
        min_ms: nativeview_abi::DurationMs(0), max_ms: nativeview_abi::DurationMs(0), ..nativeview_motion::AdaptiveDurationSpec::PROJECTION
    }));
    assert!(engine.scrub_shared(key, 0.5, (12.0, 16.0)));
    assert!(engine.release_shared(key, -500.0, 900.0, true));
    let plan = super::plan_projection(engine);
    assert!(!plan.iter().any(|a| a.node == id && a.duration_ms == 0.0 && a.hold_promote));
    assert!(engine.pose(id).is_none());
}

#[test]
fn adaptive_cancelled_web_plan_always_ends_at_the_exact_source_transform() {
    let (page, id, key) = adaptive_page();
    let mut state = page.web.state();
    let engine = &mut state.engine;
    assert!(engine.scrub_shared(key, 0.0, (0.0, 0.0)));
    let source = anim(&super::plan_projection(engine), id).frames[0].transform.clone();
    for ms in [1, 7, 11, 33, 61, 110, 197, 211, 300, 372] {
        engine.set_adaptive_duration(Some(nativeview_motion::AdaptiveDurationSpec {
            min_ms: nativeview_abi::DurationMs(ms), max_ms: nativeview_abi::DurationMs(ms), ..nativeview_motion::AdaptiveDurationSpec::PROJECTION
        }));
        assert!(engine.scrub_shared(key, 0.74, (31.0, -87.0)));
        assert!(engine.release_shared(key, 3600.0, -2100.0, false));
        let plan = super::plan_projection(engine);
        let flight = anim(&plan, id);
        assert!(flight.hold_promote);
        assert_eq!(flight.frames.last().unwrap().transform, source, "duration {ms} ms");
    }
}
