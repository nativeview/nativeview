//! Pass 3 adversarial edge-case regressions for [`IslandToastPhysics`].

use nativeview_abi::DisplayCutout;
use nativeview_interop::SafeAreaInsets;

use super::*;

#[test]
fn island_reduced_motion_during_collapsing_freezes_geometry_without_pop_and_hides_when_faded() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );

    // (a) Mid-collapse with opacity still > 0: enabling ReducedMotion freezes current visual rect
    // (must NOT pop back out to `geom.expanded`), then cross-fades cleanly to Hidden.
    let mut phys = IslandToastPhysics::new();
    phys.present(1, geom, false);
    phys.begin_drag(80.0, 0);
    phys.update_drag(-30.0, 50.0, 16);
    assert!(phys.end_drag_with_velocity(-30.0, -900.0, true));
    assert_eq!(phys.phase(), IslandToastPhase::Collapsing);
    for _ in 0..4 {
        assert!(phys.step(1.0 / 60.0));
    }
    let before = phys.frame();
    assert!(
        before.width < geom.expanded.width - 10.0 && before.opacity > 0.05,
        "expected mid-collapse state before toggling reduced motion, got {before:?}"
    );
    phys.set_reduced_motion(true);
    let after = phys.frame();
    assert_eq!(phys.phase(), IslandToastPhase::Collapsing);
    assert_eq!(after.width, before.width, "must freeze width without popping to expanded");
    assert_eq!(after.height, before.height, "must freeze height without popping to expanded");
    assert_eq!(after.x, before.x, "must freeze x without popping");
    assert_eq!(after.y, before.y, "must freeze y without popping");
    for _ in 0..240 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
        assert_eq!(phys.frame().width, before.width);
    }
    assert_eq!(phys.phase(), IslandToastPhase::Hidden);

    // (b) Mid-collapse after opacity already settled at 0.0 while geometry still moves:
    // enabling ReducedMotion snaps to collapsed and transitions immediately to Hidden.
    let mut faded = IslandToastPhysics::new();
    faded.present(2, geom, false);
    faded.begin_drag(80.0, 0);
    faded.update_drag(-30.0, 50.0, 16);
    assert!(faded.end_drag_with_velocity(-30.0, -2400.0, true));
    let mut caught_faded_collapse = false;
    for _ in 0..240 {
        if !faded.step(1.0 / 60.0) {
            break;
        }
        if faded.phase() == IslandToastPhase::Collapsing
            && faded.opacity.is_settled(&faded.fade_spring)
            && faded.content_opacity.is_settled(&faded.fade_spring)
        {
            caught_faded_collapse = true;
            break;
        }
    }
    assert!(caught_faded_collapse, "expected opacity to settle before high-velocity geometry");
    faded.set_reduced_motion(true);
    assert_eq!(faded.phase(), IslandToastPhase::Hidden);
    assert!(!faded.is_mounted());
    assert_eq!(faded.frame().width, geom.collapsed.width);
}

#[test]
fn island_sync_geometry_during_drag_applies_on_release_and_cancel() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom1 = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        300.0,
        52.0,
    );
    let geom2 = resolve_island_geometry(
        DisplayCutout::dynamic_island(844.0),
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        844.0,
        388.0,
        82.0,
    );

    // (a) Live zero-delta release after mid-drag sync_geometry must morph to geom2.expanded.
    let mut zero = IslandToastPhysics::new();
    zero.present(1, geom1, false);
    zero.begin_drag(80.0, 0);
    zero.sync_geometry(geom2);
    assert!(!zero.end_drag_with_velocity(0.0, 0.0, true));
    assert!(zero.is_animating(), "mid-drag geometry change must animate to new rect on release");
    for _ in 0..240 {
        if !zero.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(zero.phase(), IslandToastPhase::Open);
    assert!((zero.frame().width - geom2.expanded.width).abs() < 0.5);
    assert!((zero.frame().height - geom2.expanded.height).abs() < 0.5);
    assert!((zero.frame().x - geom2.expanded.x).abs() < 0.5);

    // (b) Live cancel_drag(true) after downward pull + mid-drag sync_geometry settles at geom2.
    let mut cancelled = IslandToastPhysics::new();
    cancelled.present(2, geom1, false);
    cancelled.begin_drag(80.0, 0);
    cancelled.update_drag(80.0, 160.0, 16);
    cancelled.sync_geometry(geom2);
    cancelled.cancel_drag(true);
    for _ in 0..240 {
        if !cancelled.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(cancelled.phase(), IslandToastPhase::Open);
    assert!((cancelled.frame().width - geom2.expanded.width).abs() < 0.5);
    assert!((cancelled.frame().y - geom2.expanded.y).abs() < 0.5);

    // (c) ReducedMotion mid-drag sync_geometry snaps immediately on release & cancel.
    let mut rm = IslandToastPhysics::new();
    rm.set_reduced_motion(true);
    rm.present(3, geom1, false);
    rm.begin_drag(80.0, 0);
    rm.update_drag(60.0, 140.0, 16);
    rm.sync_geometry(geom2);
    assert!(!rm.end_drag_with_velocity(60.0, 0.0, true));
    assert_eq!(rm.phase(), IslandToastPhase::Open);
    assert_eq!(rm.frame().width, geom2.expanded.width);
    assert_eq!(rm.frame().height, geom2.expanded.height);
    assert_eq!(rm.frame().y, geom2.expanded.y);
}

#[test]
fn island_drag_overflow_and_non_finite_stay_finite() {
    assert_eq!(island_drag_visual(f32::NAN), 0.0);
    assert_eq!(island_drag_visual(f32::INFINITY), 0.0);
    assert_eq!(island_drag_visual(f32::NEG_INFINITY), 0.0);

    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );
    let mut phys = IslandToastPhysics::new();
    phys.present(1, geom, false);
    // Overflow `drag_origin_raw + dy` to -inf after mid-spring re-grab.
    phys.begin_drag(80.0, 0);
    phys.update_drag(-f32::MAX * 0.6, 0.0, 16);
    assert!(!phys.finish_drag_with_velocity(-f32::MAX * 0.6, 0.0, true, false));
    phys.begin_drag(0.0, 100);
    let before_y = phys.frame().y;
    assert!(before_y.is_finite());
    phys.update_drag(-f32::MAX * 0.6, 0.0, 116);
    assert!(phys.frame().y.is_finite(), "overflowing drag_origin_raw + dy must stay finite");
    assert_eq!(phys.frame().y, before_y);
    assert!(!phys.end_drag_with_velocity(-f32::MAX * 0.6, 0.0, true));
    assert!(phys.frame().y.is_finite());

    // Overflow `step_dy = effective_dy - raw_drag_y` to +inf must also stay finite.
    let mut step_ov = IslandToastPhysics::new();
    step_ov.present(2, geom, false);
    step_ov.begin_drag(80.0, 0);
    step_ov.update_drag(-f32::MAX * 0.75, 0.0, 16);
    let mid_y = step_ov.frame().y;
    step_ov.update_drag(f32::MAX * 0.75, 0.0, 32);
    assert!(step_ov.frame().y.is_finite());
    assert_eq!(step_ov.frame().y, mid_y);
}

#[test]
fn island_would_dismiss_drag_and_finish_drag_with_velocity_gate_collapse_without_fling_or_blink() {
    let di = DisplayCutout::dynamic_island(393.0);
    let geom = resolve_island_geometry(
        di,
        SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0),
        393.0,
        340.0,
        60.0,
    );

    // (a) Pure predicate `would_dismiss_drag` handles idle, sub-threshold, non-finite, and active.
    let mut sub = IslandToastPhysics::new();
    sub.present(1, geom, false);
    assert!(!sub.would_dismiss_drag(-40.0, -2400.0), "idle phase must not report dismiss");
    sub.begin_drag(80.0, 0);
    sub.update_drag(-10.0, 70.0, 16);
    assert!(!sub.would_dismiss_drag(-10.0, 0.0));
    assert!(!sub.would_dismiss_drag(f32::NAN, -2400.0));
    assert!(sub.would_dismiss_drag(-40.0, 0.0));
    assert!(sub.would_dismiss_drag(-5.0, -600.0));
    assert!(!sub.finish_drag_with_velocity(-10.0, 0.0, true, false));
    assert_eq!(sub.phase(), IslandToastPhase::Expanding);

    // (b) Keeping island active (`allow_collapse = false`) on fast upward fling stays active,
    // preserves opacity 1.0, and returns monotonically to rest_y without flinging off-screen.
    let mut rej = IslandToastPhysics::new();
    rej.present(1, geom, false);
    let rest_y = rej.frame().y;
    rej.begin_drag(80.0, 0);
    rej.update_drag(-40.0, 40.0, 16);
    assert!(rej.would_dismiss_drag(-40.0, -2400.0));
    assert!(!rej.finish_drag_with_velocity(-40.0, -2400.0, true, false));
    assert_eq!(rej.active_id(), Some(1));
    assert_eq!(rej.phase(), IslandToastPhase::Expanding);
    assert_eq!(rej.frame().opacity, 1.0);
    let mut prev_y = rej.frame().y;
    for _ in 0..240 {
        if !rej.step(1.0 / 60.0) {
            break;
        }
        let y = rej.frame().y;
        assert!(
            y >= prev_y - 1e-4,
            "return must move monotonically toward rest_y ({y} vs {prev_y})"
        );
        assert!(
            y <= rest_y + 1e-3,
            "return must not overshoot below rest_y ({y} vs {rest_y})"
        );
        assert_eq!(rej.frame().opacity, 1.0);
        prev_y = y;
    }
    assert_eq!(rej.phase(), IslandToastPhase::Open);
    assert!((rej.frame().y - rest_y).abs() < 1e-2);

    // (c) `allow_collapse = false` under ReducedMotion snaps immediately at opacity == 1.0,
    // while `allow_collapse = true` collapses cleanly.
    let mut rm = IslandToastPhysics::new();
    rm.set_reduced_motion(true);
    rm.present(1, geom, false);
    rm.begin_drag(80.0, 0);
    rm.update_drag(-40.0, 40.0, 16);
    assert!(!rm.finish_drag_with_velocity(-40.0, -2400.0, true, false));
    assert_eq!(rm.phase(), IslandToastPhase::Open);
    assert_eq!(rm.frame().y, rest_y);
    assert_eq!(rm.frame().opacity, 1.0);

    rm.begin_drag(80.0, 100);
    rm.update_drag(-40.0, 40.0, 116);
    assert!(rm.finish_drag_with_velocity(-40.0, -2400.0, true, true));
    assert_eq!(rm.phase(), IslandToastPhase::Collapsing);
}
