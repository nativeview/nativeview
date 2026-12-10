//! Comprehensive numerical stability, sanitization, continuity, and edge-case tests for
//! `nativeview-physics`.

use nativeview_physics::{
    CubicBezier, DecaySpec, DecayState, EasingCurve, RubberBandSpec, SmoothWheelSpec, SpringSpec,
    SpringState, StepPosition, VelocityTracker, VelocityTrackerConfig,
};

#[test]
fn spring_from_raw_sanitization_matches_new_and_extreme_constructors_stay_finite() {
    let raw = SpringSpec::from_raw(0.0, -1.0, 0.0);
    let new = SpringSpec::new(0.0, -1.0, 0.0);
    assert_eq!(raw.angular_frequency(), new.angular_frequency());
    assert_eq!(raw.damping_ratio(), new.damping_ratio());
    assert_eq!(raw.settle_duration_s(), new.settle_duration_s());
    assert_eq!(
        SpringState::new(0.0, 100.0).eval_at(&raw, 0.016),
        SpringState::new(0.0, 100.0).eval_at(&new, 0.016)
    );

    // Extreme high omega must never overflow stiffness to Inf and keeps zeta = 1.
    let hi = SpringSpec::from_omega(1e20);
    assert!(hi.stiffness.is_finite() && hi.damping.is_finite());
    assert!((hi.damping_ratio() - 1.0).abs() < 1e-5);
    assert!(hi.settle_duration_s().is_finite());
    let mut hi_state = SpringState::new(0.0, 100.0);
    assert!(hi_state.step(&hi, 0.016));
    assert_eq!(hi_state.value, 100.0);

    // Extreme low omega must never underflow below MIN_STIFFNESS and break critical damping.
    let lo = SpringSpec::from_omega(1e-3);
    assert!(lo.stiffness.is_finite() && lo.damping.is_finite());
    assert!(
        (lo.damping_ratio() - 1.0).abs() < 1e-5,
        "from_omega(1e-3) broke critical damping: zeta={}",
        lo.damping_ratio()
    );

    // Huge response_s / duration_s keep stiffness >= MIN_STIFFNESS and finite parameters.
    let slow_ratio = SpringSpec::from_damping_ratio(1.0, 1e9);
    assert!(slow_ratio.stiffness.is_finite() && (slow_ratio.damping_ratio() - 1.0).abs() < 1e-5);
    let slow_bounce = SpringSpec::from_duration_bounce(1e9, 0.0);
    assert!(slow_bounce.stiffness.is_finite() && (slow_bounce.damping_ratio() - 1.0).abs() < 1e-5);
    let huge_zeta = SpringSpec::from_damping_ratio(1e38, 0.01);
    assert!(huge_zeta.damping.is_finite() && huge_zeta.settle_duration_s().is_finite());
}

#[test]
fn spring_settle_duration_is_continuous_across_critical_damping() {
    let response = 0.35_f32;
    let at_one = SpringSpec::from_damping_ratio(1.0, response).settle_duration_s();

    for eps in [1e-3_f32, 1e-6_f32] {
        let below = SpringSpec::from_damping_ratio(1.0 - eps, response).settle_duration_s();
        let above = SpringSpec::from_damping_ratio(1.0 + eps, response).settle_duration_s();
        let rel_below = ((below - at_one) / at_one).abs();
        let rel_above = ((above - at_one) / at_one).abs();
        let limit = if eps <= 1e-5 { 1e-4 } else { 5e-3 };
        assert!(
            rel_below < limit && rel_above < limit,
            "discontinuity at zeta = 1 ± {eps}: below={below}, at_one={at_one}, above={above}"
        );
    }
}

#[test]
fn negative_nan_inf_dt_are_safe_noops_across_solvers() {
    let spring = SpringSpec::snappy();
    let s = SpringState::with_velocity(12.0, 34.0, 100.0);
    for bad_dt in [-1.0_f32, -0.0, 0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(s.eval_at(&spring, bad_dt), (12.0, 34.0));
    }

    let decay = DecaySpec::apple();
    for bad_dt in [-1.0_f32, -0.0, 0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut ds = DecayState::new(15.0, 500.0);
        assert!(!ds.step(&decay, bad_dt));
        assert_eq!(ds.value, 15.0);
        assert_eq!(ds.velocity, 500.0);
    }

    let wheel = SmoothWheelSpec::apple();
    for bad_dt in [-1.0_f32, -0.0, 0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(wheel.step(10.0, 100.0, bad_dt), (10.0, false));
        // Already within eps snaps to target even on non-positive/non-finite dt.
        assert_eq!(wheel.step(99.9, 100.0, bad_dt), (100.0, true));
    }
}

#[test]
fn decay_spec_sanitizes_deceleration_clamps_max_velocity_and_avoids_overflow_and_neg_zero() {
    // Invalid deceleration_per_ms (<= 0, >= 1, NaN, Inf) falls back to DEFAULT_DECELERATION_PER_MS.
    let default_rate = DecaySpec::apple().decay_rate();
    for bad_d in [-0.5_f32, 0.0, 1.0, 1.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let spec = DecaySpec::new(bad_d, 10.0, 6000.0);
        assert_eq!(spec.decay_rate(), default_rate, "bad_d={bad_d}");
    }

    // Large finite inputs never leak f32::INFINITY from evaluate, projected_distance, or time_to_reach.
    let huge = DecaySpec::new(0.99999, 1.0, f32::MAX);
    let (x, v) = huge.evaluate(f32::MAX, f32::MAX, 1.0);
    assert!(x.is_finite() && v.is_finite(), "evaluate leaked non-finite: ({x}, {v})");
    let proj = huge.projected_distance(f32::MAX);
    assert!(proj.is_finite() && proj > 0.0, "projected_distance leaked non-finite: {proj}");
    let proj_neg = huge.projected_distance(-f32::MAX);
    assert!(proj_neg.is_finite() && proj_neg < 0.0);

    // time_to_reach at target == start_pos must return +0.0, never -0.0.
    let apple = DecaySpec::apple();
    let t0 = apple
        .time_to_reach(50.0, 1000.0, 50.0)
        .expect("already at target");
    assert_eq!(t0, 0.0);
    assert!(t0.is_sign_positive(), "time_to_reach returned -0.0");

    // max_velocity clamping agrees across evaluate, stop_time_s, projected_distance, time_to_reach,
    // and DecayState::step when input velocity exceeds max_velocity.
    let over_v = 25_000.0_f32;
    let d_proj = apple.projected_distance(over_v);
    let t_stop = apple.stop_time_s(over_v);
    let (x_end, v_end) = apple.evaluate(0.0, over_v, t_stop);
    assert!(
        (x_end - d_proj).abs() < 1e-2,
        "evaluate({t_stop})={x_end} != projected_distance={d_proj}"
    );
    assert!((v_end - apple.stop_velocity_eps).abs() < 1e-2);
    // Target beyond clamped max_velocity reach must be unreachable in time_to_reach.
    assert!(apple.time_to_reach(0.0, over_v, d_proj + 500.0).is_none());
    let mid_t = apple
        .time_to_reach(0.0, over_v, d_proj * 0.5)
        .expect("half projected distance is reachable");
    let (mid_x, _) = apple.evaluate(0.0, over_v, mid_t);
    assert!((mid_x - d_proj * 0.5).abs() < 1e-2);
    // DecayState::step matches evaluate with clamped velocity.
    let mut st = DecayState::new(0.0, over_v);
    st.step(&apple, 0.25);
    let (eval_x, eval_v) = apple.evaluate(0.0, over_v, 0.25);
    assert!((st.value - eval_x).abs() < 1e-3);
    assert!((st.velocity - eval_v).abs() < 1e-2);
}

#[test]
fn rubber_band_handles_large_finite_inputs_and_asymptote_clamping() {
    let rb = RubberBandSpec::APPLE;
    assert_eq!(rb.forward(1e37, 400.0), 400.0);
    assert_eq!(rb.forward(-1e37, 400.0), -400.0);
    assert_eq!(rb.forward(f32::MAX, 400.0), 400.0);

    // Inverse must never overflow `v * d` for large finite viewports, and clamps visual >= 0.95 * D.
    let inv_large_vp = rb.inverse(1e19, 1e20);
    assert!(inv_large_vp.is_finite() && inv_large_vp > 0.0);
    let inv_at_clamp = rb.inverse(380.0, 400.0); // 0.95 * 400
    let inv_above_clamp = rb.inverse(400.0, 400.0);
    let inv_far_above = rb.inverse(1e30, 400.0);
    assert!(inv_at_clamp.is_finite());
    assert_eq!(inv_above_clamp, inv_at_clamp);
    assert_eq!(inv_far_above, inv_at_clamp);
    assert!(rb.inverse(f32::MAX, f32::MAX).is_finite());
}

#[test]
fn smooth_wheel_converges_at_large_targets_without_ulp_stall() {
    for spec in [
        SmoothWheelSpec::apple(),
        SmoothWheelSpec::default_smooth(),
        SmoothWheelSpec::windows(),
    ] {
        for target in [1e6_f32, 1e7_f32, -1e7_f32] {
            for dt in [1.0 / 60.0_f32, 1.0 / 120.0_f32] {
                let mut pos = target - 100.0 * target.signum();
                let mut settled = false;
                for _ in 0..2_000 {
                    let (next, done) = spec.step(pos, target, dt);
                    pos = next;
                    if done {
                        settled = true;
                        break;
                    }
                }
                assert!(settled, "stalled for target={target} dt={dt} at pos={pos}");
                assert_eq!(pos, target);
            }
        }
    }
}

#[test]
fn velocity_tracker_ignores_backward_timestamps_and_recovers_from_non_finite_seed() {
    let mut t = VelocityTracker::new(VelocityTrackerConfig::DRAG);
    t.start(1000);
    t.record_at(16.0, 1016);
    let v_before = t.velocity();
    assert!((v_before - 1000.0).abs() < 1e-2);
    assert_eq!(t.last_timestamp_ms(), Some(1016));

    // Backward timestamp must neither rewind last_ms nor corrupt velocity.
    t.record_at(500.0, 900);
    assert_eq!(t.velocity(), v_before);
    assert_eq!(t.last_timestamp_ms(), Some(1016));

    // with_velocity(NaN / Inf) must never poison velocity() or subsequent record_dt().
    for bad_v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut seeded = VelocityTracker::with_velocity(VelocityTrackerConfig::SCROLL, bad_v);
        assert!(seeded.velocity().is_finite());
        assert_eq!(seeded.velocity(), 0.0);
        seeded.record_dt(16.0, 16);
        assert!(seeded.velocity().is_finite());
        assert!((seeded.velocity() - 1000.0).abs() < 1e-2);
    }
}

#[test]
fn step_easing_matches_css_level_1_at_boundaries_and_edge_counts() {
    // CSS Easing Functions Level 1 §2.3.1 at t = 0.0 and t = 1.0:
    assert_eq!(EasingCurve::steps(4, StepPosition::JumpStart).evaluate(0.0), 0.25);
    assert!((EasingCurve::steps(4, StepPosition::JumpBoth).evaluate(0.0) - 0.20).abs() < 1e-6);
    assert_eq!(EasingCurve::steps(4, StepPosition::JumpEnd).evaluate(0.0), 0.0);
    assert_eq!(EasingCurve::steps(4, StepPosition::JumpNone).evaluate(0.0), 0.0);

    // Negative / NaN -> 0.0; >= 1.0 -> 1.0 for every position.
    for pos in StepPosition::ALL {
        let curve = EasingCurve::steps(4, pos);
        assert_eq!(curve.evaluate(-0.01), 0.0);
        assert_eq!(curve.evaluate(f32::NAN), 0.0);
        assert_eq!(curve.evaluate(1.0), 1.0);
        assert_eq!(curve.evaluate(1.5), 1.0);
        // -0.0 must never produce -0.0 output.
        let at_neg_zero = curve.evaluate(-0.0);
        assert!(at_neg_zero >= 0.0 && at_neg_zero.is_sign_positive());
    }

    // count = 0 and JumpNone(1) sanitize cleanly without NaN/Inf.
    for pos in StepPosition::ALL {
        let z = EasingCurve::steps(0, pos);
        for t in [0.0_f32, 0.25, 0.5, 0.99, 1.0] {
            let y = z.evaluate(t);
            assert!(y.is_finite() && (0.0..=1.0).contains(&y), "pos={pos:?} t={t} y={y}");
        }
    }
    let jn1 = EasingCurve::steps(1, StepPosition::JumpNone);
    assert_eq!(jn1.evaluate(0.0), 0.0);
    assert_eq!(jn1.evaluate(0.25), 0.0);
    assert_eq!(jn1.evaluate(0.75), 1.0);
    assert_eq!(jn1.evaluate(1.0), 1.0);
}

#[test]
fn cubic_bezier_is_accurate_on_flat_dx_curves_and_extreme_y() {
    // CubicBezier(0, 1, 0, 1): x(u) = u^3, y(u) = 1 - (1 - u)^3.
    let c1 = CubicBezier::new(0.0, 1.0, 0.0, 1.0);
    let t1 = 5e-8_f32;
    let u1 = f64::from(t1).cbrt();
    let expected_y1 = (1.0 - (1.0 - u1).powi(3)) as f32;
    let actual_y1 = c1.evaluate(t1);
    assert!(
        (actual_y1 - expected_y1).abs() < 1e-6,
        "flat-dx at origin: actual={actual_y1} expected={expected_y1}"
    );

    // CubicBezier(1, 0, 0, 1): x(u) = 0.5 + 4(u - 0.5)^3, y(u) = 3u^2 - 2u^3.
    let c2 = CubicBezier::new(1.0, 0.0, 0.0, 1.0);
    let t2 = 0.5_f32 + 1e-7_f32;
    let du2 = ((f64::from(t2) - 0.5) / 4.0).cbrt();
    let u2 = 0.5 + du2;
    let expected_y2 = (3.0 * u2 * u2 - 2.0 * u2 * u2 * u2) as f32;
    let actual_y2 = c2.evaluate(t2);
    assert!(
        (actual_y2 - expected_y2).abs() < 1e-6,
        "flat-dx inflection: actual={actual_y2} expected={expected_y2}"
    );

    // Extreme finite y control points never return Inf/NaN.
    let huge_y = CubicBezier::new(0.25, f32::MAX, 0.75, f32::MAX).evaluate(0.5);
    assert!(huge_y.is_finite());
}

#[test]
fn scroll_and_view_timelines_match_css_scroll_driven_ranges_and_edge_cases() {
    use nativeview_physics::{
        evaluate_keyframes, EasingCurve, KeyframeStop, ScrollTimeline, ViewTimeline,
        ViewTimelineRange,
    };

    // ScrollTimeline full, sub-range, inverted, non-scrollable, and NaN.
    let full = ScrollTimeline::FULL;
    assert_eq!(full.progress(0.0, 1200.0, 400.0), 0.0);
    assert!((full.progress(400.0, 1200.0, 400.0) - 0.5).abs() < 1e-6);
    assert_eq!(full.progress(800.0, 1200.0, 400.0), 1.0);
    assert_eq!(full.progress(100.0, 400.0, 400.0), 0.0, "non-scrollable container returns 0");
    assert_eq!(full.progress(f32::NAN, 1200.0, 400.0), 0.0);

    let sub = ScrollTimeline::new(0.25, 0.75);
    assert_eq!(sub.progress(200.0, 1200.0, 400.0), 0.0);
    assert!((sub.progress(400.0, 1200.0, 400.0) - 0.5).abs() < 1e-6);
    assert_eq!(sub.progress(600.0, 1200.0, 400.0), 1.0);

    let inv = ScrollTimeline::FULL.inverted(true);
    assert_eq!(inv.progress(0.0, 1200.0, 400.0), 1.0);
    assert_eq!(inv.progress(800.0, 1200.0, 400.0), 0.0);

    // Inverted insets (`start_fraction > end_fraction`) must return 0.0 and never jump early to 1.0.
    let inverted_range = ScrollTimeline::new(0.7, 0.5);
    assert_eq!(inverted_range.progress(0.0, 1200.0, 400.0), 0.0);
    assert_eq!(inverted_range.progress(450.0, 1200.0, 400.0), 0.0);
    assert_eq!(inverted_range.progress(800.0, 1200.0, 400.0), 0.0);
    // Degenerate zero-width range compares against `start_fraction`.
    let step_range = ScrollTimeline::new(0.5, 0.5);
    assert_eq!(step_range.progress(399.0, 1200.0, 400.0), 0.0);
    assert_eq!(step_range.progress(400.0, 1200.0, 400.0), 1.0);

    // RTL horizontal scroll offsets run from 0.0 (inline-start / right) down to -max_scroll (inline-end / left).
    assert_eq!(full.progress_rtl(0.0, 1200.0, 400.0), 0.0);
    assert_eq!(full.progress_rtl(50.0, 1200.0, 400.0), 0.0, "RTL positive overscroll clamps to 0");
    assert!((full.progress_rtl(-400.0, 1200.0, 400.0) - 0.5).abs() < 1e-6);
    assert_eq!(full.progress_rtl(-800.0, 1200.0, 400.0), 1.0);
    assert_eq!(full.progress_rtl(-950.0, 1200.0, 400.0), 1.0);
    assert!((sub.progress_rtl(-400.0, 1200.0, 400.0) - 0.5).abs() < 1e-6);

    // ViewTimeline: subject [500, 700] (size 200) inside viewport of size 500.
    // Cover: enters at scroll 0 (500 - 500), exits at scroll 700 -> span 700.
    let cover = ViewTimeline::new(ViewTimelineRange::Cover);
    assert_eq!(cover.progress(500.0, 200.0, 0.0, 500.0), 0.0);
    assert!((cover.progress(500.0, 200.0, 350.0, 500.0) - 0.5).abs() < 1e-5);
    assert_eq!(cover.progress(500.0, 200.0, 700.0, 500.0), 1.0);

    // Entry: leading enters at scroll 0, trailing enters at scroll 200.
    let entry = ViewTimeline::new(ViewTimelineRange::Entry);
    assert_eq!(entry.progress(500.0, 200.0, 0.0, 500.0), 0.0);
    assert!((entry.progress(500.0, 200.0, 100.0, 500.0) - 0.5).abs() < 1e-5);
    assert_eq!(entry.progress(500.0, 200.0, 200.0, 500.0), 1.0);

    // Contain: fully contained from scroll 200..=500 (span 300).
    let contain = ViewTimeline::new(ViewTimelineRange::Contain);
    assert_eq!(contain.progress(500.0, 200.0, 200.0, 500.0), 0.0);
    assert!((contain.progress(500.0, 200.0, 350.0, 500.0) - 0.5).abs() < 1e-5);
    assert_eq!(contain.progress(500.0, 200.0, 500.0, 500.0), 1.0);

    // Oversized subject (size 800 > viewport 500): contain spans when subject fills viewport (scroll 500..=800).
    assert_eq!(contain.progress(500.0, 800.0, 500.0, 500.0), 0.0);
    assert!((contain.progress(500.0, 800.0, 650.0, 500.0) - 0.5).abs() < 1e-5);
    assert_eq!(contain.progress(500.0, 800.0, 800.0, 500.0), 1.0);

    // Exit: leading exits at scroll 500, trailing exits at scroll 700.
    let exit = ViewTimeline::new(ViewTimelineRange::Exit);
    assert_eq!(exit.progress(500.0, 200.0, 500.0, 500.0), 0.0);
    assert!((exit.progress(500.0, 200.0, 600.0, 500.0) - 0.5).abs() < 1e-5);
    assert_eq!(exit.progress(500.0, 200.0, 700.0, 500.0), 1.0);

    // KeyframeStop evaluation.
    let stops = [
        KeyframeStop::eased(0.2, 0.0, EasingCurve::EaseOut),
        KeyframeStop::linear(0.8, 100.0),
    ];
    assert_eq!(evaluate_keyframes(&[], 0.5), 0.0);
    assert_eq!(evaluate_keyframes(&stops, 0.0), 0.0);
    assert!(evaluate_keyframes(&stops, 0.5) > 50.0, "EaseOut must be ahead of linear midpoint");
    assert_eq!(evaluate_keyframes(&stops, 1.0), 100.0);
}

#[test]
fn flip_flight_geometry_mid_flight_reversal_scrub_and_reduced_motion() {
    use nativeview_physics::{FlipFlight4D, HeroRect, SpringSpec};

    let from = HeroRect::new(20.0, 60.0, 100.0, 100.0, 16.0);
    let to = HeroRect::new(0.0, 0.0, 400.0, 200.0, 0.0);
    let mut flight = FlipFlight4D::new(from, to, SpringSpec::snappy());

    // At t = 0: FLIP maps `to` (center 200,100; 400x200) onto `from` (center 70,110; 100x100).
    let start = flight.sample();
    assert!((start.translate_x - (-130.0)).abs() < 1e-3);
    assert!((start.translate_y - 10.0).abs() < 1e-3);
    assert!((start.scale_x - 0.25).abs() < 1e-4);
    assert!((start.scale_y - 0.5).abs() < 1e-4);
    assert_eq!(start.top_left_translate(to), (20.0, 60.0));
    assert!(!start.is_identity());

    // Advance mid-flight, verify positive velocity, then reverse mid-air preserving live velocity.
    for _ in 0..8 {
        let _ = flight.step(1.0 / 60.0);
    }
    let vel_before = flight.velocity();
    assert!(
        vel_before[0] > 0.0 && vel_before[1] < 0.0 && vel_before[2] > 0.0 && vel_before[3] > 0.0,
        "flight should move toward `to` mid-air: {vel_before:?}"
    );
    flight.reverse();
    assert!(!flight.is_forward());
    assert_eq!(flight.velocity(), vel_before, "mid-flight reversal must preserve exact live velocity");
    while !flight.is_settled() {
        let _ = flight.step(1.0 / 60.0);
    }
    let returned = flight.sample();
    assert!((returned.progress - 0.0).abs() < 1e-3);
    assert!((returned.scale_x - 0.25).abs() < 1e-3);

    // Interactive swipe-back scrub -> release with forward velocity settles cleanly to identity.
    let mid = flight.scrub(0.5, (0.0, 0.0));
    assert!(!flight.is_settled(), "scrubbing flight is never settled");
    assert!((mid.border_radius - 8.0).abs() < 1e-3);
    flight.release(260.0, -20.0, true);
    while !flight.is_settled() {
        let _ = flight.step(1.0 / 60.0);
    }
    assert!(flight.sample().is_identity(), "settled forward flight must reach identity FLIP transform");

    // Reduced motion snaps instantaneously without intermediate spring motion.
    let mut rm = FlipFlight4D::new(from, to, SpringSpec::bouncy()).with_reduced_motion(true);
    assert!(rm.is_settled());
    assert!(rm.sample().is_identity());
    rm.reverse();
    assert!(rm.is_settled());
    assert!((rm.sample().progress - 0.0).abs() < 1e-6);
}

#[test]
fn stylus_tilt_geometry_pressure_curve_prediction_and_palm_rejection_edge_cases() {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

    use nativeview_physics::{
        pressure_to_stroke_width, tilt_to_azimuth_altitude, PalmRejectionConfig,
        PalmRejectionFilter, StylusPredictorConfig, StylusSample, StylusStrokePredictor,
    };

    // 1. W3C Pointer Events Level 3 tilt -> (azimuth, altitude) cardinal checks + sanitization.
    let (az0, alt0) = tilt_to_azimuth_altitude(0.0, 0.0);
    assert_eq!(az0, 0.0);
    assert!((alt0 - FRAC_PI_2).abs() < 1e-5);

    let (az_e, alt_e) = tilt_to_azimuth_altitude(45.0, 0.0);
    assert!(az_e.abs() < 1e-4 && (alt_e - FRAC_PI_4).abs() < 1e-4);

    let (az_s, alt_s) = tilt_to_azimuth_altitude(0.0, 45.0);
    assert!((az_s - FRAC_PI_2).abs() < 1e-4 && (alt_s - FRAC_PI_4).abs() < 1e-4);

    let (az_w, alt_w) = tilt_to_azimuth_altitude(-45.0, 0.0);
    assert!((az_w - PI).abs() < 1e-4 && (alt_w - FRAC_PI_4).abs() < 1e-4);

    let (az_n, alt_n) = tilt_to_azimuth_altitude(0.0, -45.0);
    assert!((az_n - 1.5 * PI).abs() < 1e-4 && (alt_n - FRAC_PI_4).abs() < 1e-4);

    // Tiny negative tiltY with +tiltX must wrap cleanly into [0, TAU) (never == TAU).
    let (az_wrap, alt_wrap) = tilt_to_azimuth_altitude(45.0, -1e-20);
    assert!((0.0..TAU).contains(&az_wrap) && alt_wrap.is_finite());
    let (az_nan, alt_nan) = tilt_to_azimuth_altitude(f32::NAN, f32::INFINITY);
    assert!(az_nan.is_finite() && alt_nan.is_finite());

    // 2. Pressure-to-stroke-width shaping + clamping.
    assert!((pressure_to_stroke_width(0.0, 1.0, 9.0, 1.0) - 1.0).abs() < 1e-6);
    assert!((pressure_to_stroke_width(1.0, 1.0, 9.0, 2.0) - 9.0).abs() < 1e-6);
    assert!((pressure_to_stroke_width(0.5, 2.0, 10.0, 1.0) - 6.0).abs() < 1e-6);
    assert!(pressure_to_stroke_width(0.5, 2.0, 10.0, 0.5) > 6.0);
    assert!(pressure_to_stroke_width(0.5, 2.0, 10.0, 2.0) < 6.0);
    // Swapped bounds & NaN inputs remain finite and >= min.
    let safe_w = pressure_to_stroke_width(f32::NAN, 8.0, 2.0, -1.0);
    assert!((safe_w - 8.0).abs() < 1e-6);

    // 3. 240 Hz linear stroke prediction accuracy + horizon cap + max_prediction_dp clamp.
    let mut pred = StylusStrokePredictor::new(StylusPredictorConfig::INK_240HZ);
    assert!(pred.predict(8_000).is_none());
    // Constant velocity: 400 dp/s along +X, 240 Hz (~4000 us per step).
    for i in 0..5u64 {
        let t = i * 4_000;
        let x = i as f32 * 1.6; // 1.6 dp / 0.004 s = 400 dp/s
        assert!(pred.push(StylusSample::new(t, x, 10.0, 0.5, 0.0, 0.0)));
    }
    assert_eq!(pred.sample_count(), 4);
    // Duplicate/non-monotonic timestamps are rejected and return false.
    assert!(!pred.push(StylusSample::new(16_000, 999.0, 999.0, 1.0, 0.0, 0.0)));
    assert!(!pred.push(StylusSample::new(12_000, 999.0, 999.0, 1.0, 0.0, 0.0)));
    assert_eq!(pred.sample_count(), 4);
    // Horizon 0 still reports live instantaneous speed.
    let p0 = pred.predict(0).expect("predict(0)");
    assert!((p0.speed_dp_per_s - 400.0).abs() < 1.0 && p0.confidence == 1.0);

    let p8 = pred.predict(8_000).expect("prediction after 5 samples");
    // 8 ms at 400 dp/s = +3.2 dp ahead of x = 6.4 -> 9.6 dp.
    assert!((p8.x - 9.6).abs() < 0.05, "expected ~9.6, got {}", p8.x);
    assert!((p8.y - 10.0).abs() < 1e-3);
    assert!((p8.confidence - 1.0).abs() < 1e-4);

    // Sharp 180° hairpin reversal attenuates confidence to 0.25 and prevents wild overshoot.
    pred.push(StylusSample::new(20_000, 4.8, 10.0, 0.5, 0.0, 0.0));
    let p_rev = pred.predict(8_000).expect("prediction after reversal");
    assert!((p_rev.confidence - 0.25).abs() < 1e-4, "got {}", p_rev.confidence);
    assert!(p_rev.x < 4.8 && (4.8 - p_rev.x) < 1.2, "overshot reversal: {}", p_rev.x);

    // Pause > pause_reset_us resets history cleanly so old stroke never contaminates new stroke.
    pred.push(StylusSample::new(100_000, 200.0, 300.0, 0.7, 0.0, 0.0));
    assert_eq!(pred.sample_count(), 1);
    let p_single = pred.predict(8_000).expect("single sample");
    assert_eq!((p_single.x, p_single.y, p_single.confidence), (200.0, 300.0, 0.0));

    // Extreme displacement hits hard max_prediction_dp clamp without overflow or NaN.
    pred.push(StylusSample::new(104_000, 200_000.0, 300.0, 0.7, 0.0, 0.0));
    let p_clamped = pred.predict(12_000).expect("clamped");
    assert!(p_clamped.x.is_finite() && p_clamped.y.is_finite());
    assert!(
        (p_clamped.x - 200_000.0) <= StylusPredictorConfig::INK_240HZ.max_prediction_dp + 1e-2,
        "exceeded max_prediction_dp: delta={}",
        p_clamped.x - 200_000.0
    );

    // 4. Palm rejection: contact size, active pen, post-lift grace window + exclusion radius.
    let mut palm = PalmRejectionFilter::new(PalmRejectionConfig::TABLET);
    assert!(!palm.is_pen_active());
    // Normal finger touch accepted when no pen has been seen.
    assert!(!palm.should_reject_touch(10_000, 100.0, 100.0, 12.0, 12.0));
    // Large palm contact rejected even without active pen.
    assert!(palm.should_reject_touch(10_000, 100.0, 100.0, 32.0, 14.0));
    // Active pen rejects all touch contacts regardless of distance.
    palm.note_pen_active(20_000, 300.0, 300.0);
    assert!(palm.is_pen_active());
    assert!(palm.should_reject_touch(21_000, 900.0, 900.0, 8.0, 8.0));
    // After pen lift: within 300 ms grace AND inside 180 dp radius -> rejected.
    palm.note_pen_inactive(50_000);
    assert!(!palm.is_pen_active());
    assert!(palm.should_reject_touch(150_000, 400.0, 350.0, 10.0, 10.0));
    // Within 300 ms grace BUT far outside 180 dp exclusion radius -> deliberate off-hand touch accepted.
    assert!(!palm.should_reject_touch(150_000, 700.0, 700.0, 10.0, 10.0));
    // After 300 ms grace expires -> touch right next to old nib accepted again.
    assert!(!palm.should_reject_touch(400_000, 305.0, 305.0, 10.0, 10.0));
    // Out-of-order touch older than last_pen_us is NOT rejected as elapsed == 0.
    assert!(!palm.should_reject_touch(10_000, 300.0, 300.0, 10.0, 10.0));
    // Non-finite touch coordinates during grace do not spuriously reject.
    assert!(!palm.should_reject_touch(150_000, f32::NAN, 300.0, 10.0, 10.0));
    // Zero/negative exclusion radius disables spatial post-lift rejection (never rejects whole screen).
    let mut zero_r = PalmRejectionFilter::new(PalmRejectionConfig {
        pen_exclusion_radius_dp: 0.0,
        ..PalmRejectionConfig::TABLET
    });
    zero_r.note_pen_active(20_000, 300.0, 300.0);
    zero_r.note_pen_inactive(50_000);
    assert!(!zero_r.should_reject_touch(100_000, 300.0, 300.0, 10.0, 10.0));
}

#[test]
fn vrr_frame_pacer_and_touch_input_predictor_handle_hysteresis_reversals_and_non_finite_inputs() {
    use nativeview_physics::{
        TouchInputPredictor, VrrFramePacer, VrrFramePacerConfig, VrrTier,
    };

    // Instant ramp-up to 120 Hz on active gesture, hysteresis holds 120 Hz until cooldown elapses.
    let mut pacer = VrrFramePacer::new(VrrFramePacerConfig::PROMOTION_120HZ);
    let r_fast = pacer.update(10_000, 800.0, true, false);
    assert_eq!(pacer.current_tier(), VrrTier::ProMotion120Hz);
    assert_eq!(r_fast.preferred_hz, 120.0);
    // Out-of-order earlier timestamp is a safe no-op.
    let r_back = pacer.update(5_000, 0.0, false, false);
    assert_eq!(r_back.preferred_hz, 120.0);
    // Still within 200 ms cooldown -> stays at 120 Hz (zero flicker).
    let r_hold = pacer.update(100_000, 0.0, false, false);
    assert_eq!(r_hold.preferred_hz, 120.0);
    // Past one 200 ms cooldown with 0 motion -> steps smoothly down one tier at a time
    // (ProMotion120Hz -> Smooth90Hz -> Standard60Hz -> LowPower30Hz -> Idle24Hz).
    let r_90 = pacer.update(250_000, 0.0, false, false);
    assert_eq!(pacer.current_tier(), VrrTier::Smooth90Hz);
    assert_eq!(r_90.preferred_hz, 90.0);
    let r_60 = pacer.update(450_000, 0.0, false, false);
    assert_eq!(pacer.current_tier(), VrrTier::Standard60Hz);
    assert_eq!(r_60.preferred_hz, 60.0);
    let r_30 = pacer.update(650_000, 0.0, false, false);
    assert_eq!(pacer.current_tier(), VrrTier::LowPower30Hz);
    assert_eq!(r_30.preferred_hz, 30.0);
    let r_idle = pacer.update(850_000, 0.0, false, false);
    assert_eq!(pacer.current_tier(), VrrTier::Idle24Hz);
    assert_eq!(r_idle.preferred_hz, 24.0);
    // Display panel clamp: 60 Hz external monitor caps current_tier cleanly to Standard60Hz (60 Hz).
    pacer.set_display_hz_bounds(30.0, 60.0);
    let r_ext = pacer.update(900_000, 1200.0, true, false);
    assert_eq!(pacer.current_tier(), VrrTier::Standard60Hz);
    assert_eq!(r_ext.preferred_hz, 60.0);

    // TouchInputPredictor: constant 600 dp/s at 120 Hz predicts ~+5 dp one frame ahead.
    let mut tp = TouchInputPredictor::default();
    assert!(!tp.push(0, f32::NAN, 0.0));
    for i in 0..5u64 {
        assert!(tp.push(i * 8_333, i as f32 * 5.0, 10.0));
    }
    // Non-monotonic timestamp rejected.
    assert!(!tp.push(10_000, 999.0, 0.0));
    let pred = tp.predict_for_refresh_hz(120.0, 1.0).expect("touch prediction");
    assert!((pred.x - 25.0).abs() < 0.5, "expected ~25.0, got {}", pred.x);
    assert!(pred.confidence > 0.5);
    // Sharp direction reversal damps velocity immediately and reports confidence == 0.0.
    assert!(tp.push(5 * 8_333, 15.0, 10.0));
    let pred_rev = tp.predict_for_refresh_hz(120.0, 1.0).expect("reversal prediction");
    assert!(pred_rev.x <= 15.0, "reversal overshot forward: {}", pred_rev.x);
    assert_eq!(pred_rev.confidence, 0.0, "immediate reversal must report confidence 0.0");
}
