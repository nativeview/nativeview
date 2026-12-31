use super::*;
use crate::widgets::overlays::toast::island::{IslandToastPhysics, resolve_island_geometry};
use nativeview_abi::{DisplayCutout, SafeAreaInsets};

#[test]
fn rubber_band_monotonic_rising_friction_asymptote_and_axis_symmetry() {
    assert_eq!(corner_toast_rubber_band_offset(0.0, false, false), 0.0);
    assert_eq!(corner_toast_rubber_band_offset(0.0, true, false), 0.0);

    // Dismiss axis is strictly 1:1 in LTR (+x) and RTL (-x); compact is 1:1 both ways.
    for d in [1.0_f32, 32.5, 72.0, 240.0] {
        assert_eq!(corner_toast_rubber_band_offset(d, false, false), d);
        assert_eq!(corner_toast_rubber_band_offset(-d, true, false), -d);
        assert_eq!(corner_toast_rubber_band_offset(d, false, true), d);
        assert_eq!(corner_toast_rubber_band_offset(-d, false, true), -d);
    }

    // Reverse axis: strictly increasing, strictly bounded < 48px, strictly decreasing slope,
    // and rises smoothly past the old 18px flat clamp.
    let pulls = [5.0_f32, 10.0, 20.0, 40.0, 80.0, 120.0, 200.0, 400.0, 800.0, 2000.0];
    let mut prev_x = 0.0_f32;
    let mut prev_mag = 0.0_f32;
    let mut prev_slope = f32::INFINITY;
    for pull in pulls {
        let ltr = corner_toast_rubber_band_offset(-pull, false, false);
        let rtl = corner_toast_rubber_band_offset(pull, true, false);
        assert!(ltr < 0.0, "LTR reverse pull must displace negatively: {ltr}");
        assert!(
            (rtl + ltr).abs() < 1e-4,
            "RTL reverse pull must mirror LTR exactly ({rtl} vs {ltr})"
        );
        let mag = ltr.abs();
        assert!(
            mag > prev_mag && mag < CORNER_SWIPE_RUBBER_BAND_DIM_PX,
            "pull={pull}: mag={mag} must strictly rise below asymptote (prev={prev_mag})"
        );
        let slope = (mag - prev_mag) / (pull - prev_x);
        assert!(
            slope < prev_slope,
            "friction must strictly rise (slope={slope} >= prev={prev_slope} at pull={pull})"
        );
        prev_x = pull;
        prev_mag = mag;
        prev_slope = slope;
    }
    assert!(corner_toast_rubber_band_offset(-80.0, false, false).abs() > 18.0);
    assert!(corner_toast_rubber_band_offset(-120.0, false, false).abs() > 25.0);
}

#[test]
fn reverse_side_snap_back_flick_never_dismisses_in_corner_rtl_or_compact() {
    // Corner LTR: fast +vx snap-back flick while still on reverse side (dx <= 0) must NOT dismiss.
    for (dx, vx) in [(-90.0, 600.0), (-30.0, 500.0), (-1.0, 1200.0), (0.0, 600.0)] {
        assert!(
            !should_dismiss_corner_swipe(dx, vx, false, false),
            "LTR reverse-side snap-back (dx={dx}, vx={vx}) must not dismiss"
        );
    }
    assert!(should_dismiss_corner_swipe(
        1.0,
        CORNER_SWIPE_VELOCITY_PX_S,
        false,
        false
    ));

    // Corner RTL: fast -vx snap-back flick while still on reverse side (dx >= 0) must NOT dismiss.
    for (dx, vx) in [(90.0, -600.0), (30.0, -500.0), (1.0, -1200.0), (0.0, -600.0)] {
        assert!(
            !should_dismiss_corner_swipe(dx, vx, true, false),
            "RTL reverse-side snap-back (dx={dx}, vx={vx}) must not dismiss"
        );
    }
    assert!(should_dismiss_corner_swipe(
        -1.0,
        -CORNER_SWIPE_VELOCITY_PX_S,
        true,
        false
    ));

    // Compact bidirectional: snapping back toward center (including resting dx == 0.0) must NOT dismiss.
    assert!(!should_dismiss_corner_swipe(-20.0, 600.0, false, true));
    assert!(!should_dismiss_corner_swipe(20.0, -600.0, false, true));
    assert!(!should_dismiss_corner_swipe(0.0, 450.0, false, true));
    assert!(!should_dismiss_corner_swipe(0.0, -450.0, false, true));
    assert!(!should_dismiss_corner_swipe(-0.0, 500.0, false, true));
    assert!(!should_dismiss_corner_swipe(80.0, -250.0, false, true));
    assert!(!should_dismiss_corner_swipe(-80.0, 250.0, false, true));
    // Compact bidirectional: continuing flick or distance on either side DOES dismiss.
    assert!(should_dismiss_corner_swipe(-1.0, -450.0, false, true));
    assert!(should_dismiss_corner_swipe(1.0, 450.0, false, true));
    assert!(should_dismiss_corner_swipe(-20.0, -450.0, false, true));
    assert!(should_dismiss_corner_swipe(20.0, 450.0, false, true));
    assert!(should_dismiss_corner_swipe(-80.0, -10.0, false, true));
    assert!(should_dismiss_corner_swipe(80.0, 10.0, false, true));

    // Stateful end_drag check for corner LTR, corner RTL, and compact snap-back flicks.
    for (is_rtl, is_compact, dx, vx) in [
        (false, false, -90.0, 600.0),
        (true, false, 90.0, -600.0),
        (false, true, -20.0, 600.0),
        (false, true, 20.0, -600.0),
        (false, true, 0.0, 600.0),
        (false, true, 0.0, -600.0),
    ] {
        let mut phys = CornerToastSwipePhysics::new();
        phys.begin_drag(is_rtl, is_compact);
        let _ = phys.update_drag(dx, is_rtl, is_compact);
        assert!(
            !phys.end_drag(dx, vx, is_rtl, is_compact, true, false),
            "stateful snap-back (rtl={is_rtl}, compact={is_compact}, dx={dx}, vx={vx}) must not dismiss"
        );
    }
}

#[test]
fn end_drag_at_zero_delta_syncs_offset_and_avoids_phantom_spring_back() {
    // 1. Normal dismiss-axis drag returned to total_dx = 0.0 must settle immediately at 0.0.
    let mut phys = CornerToastSwipePhysics::new();
    phys.begin_drag(false, false);
    assert_eq!(phys.update_drag(60.0, false, false), 60.0);
    assert!(!phys.end_drag(0.0, -300.0, false, false, true, false));
    assert_eq!(phys.offset_x(), 0.0, "releasing at dx=0 must clear stale 60.0 offset");
    assert!(!phys.is_animating(), "releasing at dx=0 must not launch phantom spring");

    // 2. Reverse-axis drag returned to total_dx = 0.0 must settle immediately at 0.0.
    let mut rev = CornerToastSwipePhysics::new();
    rev.begin_drag(false, false);
    assert!(rev.update_drag(-120.0, false, false) < -18.0);
    assert!(!rev.end_drag(0.0, 500.0, false, false, true, false));
    assert_eq!(rev.offset_x(), 0.0, "reverse release at dx=0 must clear stale offset");
    assert!(!rev.is_animating(), "reverse release at dx=0 must not launch phantom spring");

    // 3. Re-grab mid-flight at +40, drag +30 (to +70), then release at total_dx = 0.0 ->
    //    must sync offset back to +40.0 (not stale +70.0) before springing back.
    let mut regrab = CornerToastSwipePhysics::new();
    regrab.begin_drag(false, false);
    assert_eq!(regrab.update_drag(40.0, false, false), 40.0);
    assert!(!regrab.end_drag(40.0, 0.0, false, false, true, false));
    let grabbed_at = regrab.offset_x();
    assert!((grabbed_at - 40.0).abs() < 1e-4);
    regrab.begin_drag(false, false);
    assert!((regrab.update_drag(30.0, false, false) - 70.0).abs() < 1e-4);
    assert!(!regrab.end_drag(0.0, -100.0, false, false, true, false));
    assert!(
        (regrab.offset_x() - grabbed_at).abs() < 1e-4,
        "re-grab release at total_dx=0 must sync offset back to {grabbed_at}, got {}",
        regrab.offset_x()
    );
    assert!(regrab.is_animating());
}

#[test]
fn critically_damped_return_spring_never_overshoots_or_exceeds_asymptote() {
    let base = CornerToastSwipePhysics::new();
    assert!(
        base.return_spring.damping_ratio() >= 1.0,
        "return spring must be critically or over-damped (got zeta={})",
        base.return_spring.damping_ratio()
    );

    // Reverse-axis pulls with arbitrary outward OR snap-back velocities (including extreme
    // synthetic velocities) must NEVER cross 0 into the dismiss axis or exceed 48 px.
    for is_rtl in [false, true] {
        let dir = if is_rtl { -1.0_f32 } else { 1.0_f32 };
        for raw_mag in [5.0_f32, 20.0, 60.0, 120.0, 400.0, 1500.0] {
            for vel_toward_dismiss in [
                -(f32::MAX * 0.5),
                -1_000_000.0_f32,
                -1500.0,
                -300.0,
                0.0,
                300.0,
                600.0,
                1200.0,
                3000.0,
                1_000_000.0,
            ] {
                let mut phys = CornerToastSwipePhysics::new();
                phys.begin_drag(is_rtl, false);
                let raw = -raw_mag * dir;
                let _ = phys.update_drag(raw, is_rtl, false);
                let dismissed =
                    phys.end_drag(raw, vel_toward_dismiss * dir, is_rtl, false, true, false);
                assert!(!dismissed);
                for step in 0..800 {
                    let along = phys.offset_x() * dir;
                    assert!(
                        along <= 0.0,
                        "reverse spring overshot into dismiss axis: rtl={is_rtl} raw={raw_mag} v={vel_toward_dismiss} step={step} offset={}",
                        phys.offset_x()
                    );
                    assert!(
                        phys.offset_x().abs() < CORNER_SWIPE_RUBBER_BAND_DIM_PX,
                        "reverse spring exceeded 48px asymptote: rtl={is_rtl} raw={raw_mag} v={vel_toward_dismiss} step={step} offset={}",
                        phys.offset_x()
                    );
                    if !phys.step(1.0 / 240.0) {
                        break;
                    }
                }
                assert!(!phys.is_animating());
                assert_eq!(phys.offset_x(), 0.0);
            }
        }

        // Aborted dismiss-side pull with sharp snap-back velocity must also return without
        // crossing 0 into the reverse side.
        let mut phys = CornerToastSwipePhysics::new();
        phys.begin_drag(is_rtl, false);
        let raw = 40.0 * dir;
        let _ = phys.update_drag(raw, is_rtl, false);
        assert!(!phys.end_drag(raw, -1000.0 * dir, is_rtl, false, true, false));
        for step in 0..800 {
            assert!(
                phys.offset_x() * dir >= 0.0,
                "aborted dismiss spring overshot past 0: rtl={is_rtl} step={step} offset={}",
                phys.offset_x()
            );
            if !phys.step(1.0 / 240.0) {
                break;
            }
        }
        assert!(!phys.is_animating());
        assert_eq!(phys.offset_x(), 0.0);
    }
}

#[test]
fn mid_flight_regrab_continuity_from_reverse_and_dismiss_axes() {
    for (is_rtl, is_compact, initial_raw) in [
        (false, false, -120.0_f32), // LTR reverse-axis rubber-band
        (true, false, 120.0_f32),   // RTL reverse-axis rubber-band
        (false, false, 50.0_f32),   // LTR dismiss-axis
        (true, false, -50.0_f32),   // RTL dismiss-axis
        (false, true, -50.0_f32),   // Compact bidirectional
    ] {
        let mut phys = CornerToastSwipePhysics::new();
        phys.begin_drag(is_rtl, is_compact);
        let _ = phys.update_drag(initial_raw, is_rtl, is_compact);
        assert!(!phys.end_drag(initial_raw, 0.0, is_rtl, is_compact, true, false));
        assert!(phys.is_animating());
        for _ in 0..3 {
            assert!(phys.step(1.0 / 60.0));
        }
        let mid = phys.offset_x();
        assert!(mid.abs() > 2.0, "expected mid-flight offset, got {mid}");

        phys.begin_drag(is_rtl, is_compact);
        assert!(phys.is_dragging() && !phys.is_animating());
        assert!(
            (phys.offset_x() - mid).abs() < 1e-4,
            "begin_drag jumped from {mid} to {}",
            phys.offset_x()
        );
        let zero_delta = phys.update_drag(0.0, is_rtl, is_compact);
        assert!(
            (zero_delta - mid).abs() < 1e-4,
            "update_drag(0) jumped from {mid} to {zero_delta} (rtl={is_rtl}, compact={is_compact}, init={initial_raw})"
        );
    }
}

#[test]
fn reduced_motion_nan_safety_rapid_toggling_opacity_and_island_downward_resistance() {
    // ReducedMotion: tracks finger during drag, snaps immediately on release & cancel.
    let mut phys = CornerToastSwipePhysics::new();
    phys.begin_drag(false, false);
    let rev = phys.update_drag(-100.0, false, false);
    assert!(rev < -18.0 && phys.is_dragging());
    assert!(!phys.end_drag(-100.0, 400.0, false, false, true, true));
    assert!(!phys.is_animating() && !phys.is_dragging() && phys.offset_x() == 0.0);

    phys.begin_drag(false, false);
    let _ = phys.update_drag(48.0, false, false);
    phys.cancel_drag(true, true);
    assert!(!phys.is_animating() && !phys.is_dragging() && phys.offset_x() == 0.0);

    // NaN / Inf safety everywhere.
    for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!should_dismiss_corner_swipe(odd, 600.0, false, false));
        assert!(!should_dismiss_corner_swipe(100.0, odd, false, false));
        assert!(!should_dismiss_corner_swipe(odd, 600.0, false, true));
        assert_eq!(corner_toast_rubber_band_offset(odd, false, false), 0.0);
        assert_eq!(corner_toast_rubber_band_offset(odd, false, true), 0.0);
        phys.begin_drag(false, false);
        assert!(phys.update_drag(odd, false, false).is_finite());
        assert!(!phys.end_drag(odd, odd, false, false, true, false));
        let _ = phys.step(odd);
        assert!(phys.offset_x().is_finite());
        assert!((0.25..=1.0).contains(&phys.opacity(false, false)));
    }

    // Rapid toggling and opacity bounds.
    for i in 0..20 {
        let rtl = i % 2 == 1;
        let dir = if rtl { -1.0 } else { 1.0 };
        phys.begin_drag(rtl, false);
        let _ = phys.update_drag(-120.0 * dir, rtl, false);
        let rev_op = phys.opacity(rtl, false);
        assert!((0.85..=1.0).contains(&rev_op), "reverse opacity={rev_op}");
        phys.cancel_drag(true, false);
        let _ = phys.step(1.0 / 60.0);
        phys.begin_drag(rtl, false);
        let _ = phys.update_drag(120.0 * dir, rtl, false);
        let dis_op = phys.opacity(rtl, false);
        assert!((0.25..=1.0).contains(&dis_op), "dismiss opacity={dis_op}");
        phys.reset();
        assert_eq!(phys.offset_x(), 0.0);
        assert!(!phys.is_dragging() && !phys.is_animating());
    }

    // IslandToastPhysics downward rubber-band resistance remains untouched.
    let geo = resolve_island_geometry(
        DisplayCutout::default(),
        SafeAreaInsets::ZERO,
        393.0,
        320.0,
        56.0,
    );
    let mut island = IslandToastPhysics::new();
    island.present(1, geo, false);
    let rest_y = island.frame().y;
    island.begin_drag(0.0, 0);
    island.update_drag(80.0, 80.0, 32);
    let pulled_dy = island.frame().y - rest_y;
    let expected_dy = RubberBandSpec::APPLE.forward(80.0, 120.0);
    assert!(
        (pulled_dy - expected_dy).abs() < 1e-3,
        "island downward resistance changed ({pulled_dy} vs {expected_dy})"
    );
    assert!(!island.end_drag());
}
