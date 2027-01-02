use super::*;

#[test]
fn adaptive_duration_scales_monotonically_and_caps() {
    let spec = AdaptiveDurationSpec::OVERLAY;
    let small = adaptive_duration_ms(12.0, 40.0 * 40.0, spec, MotionPreference::Full);
    let medium = adaptive_duration_ms(120.0, 200.0 * 120.0, spec, MotionPreference::Full);
    let large = adaptive_duration_ms(900.0, 1000.0 * 800.0, spec, MotionPreference::Full);
    assert!(small >= spec.min_ms.0 && small < medium);
    assert!(medium < large && large == spec.max_ms.0);
    assert!(spec.max_ms.0 <= MAX_ADAPTIVE_DURATION_MS);

    // Non-finite / negative values clamp safely to min_ms.
    assert_eq!(
        adaptive_duration_ms(f32::NAN, -50.0, spec, MotionPreference::Full),
        spec.min_ms.0
    );
    assert_eq!(
        adaptive_duration_ms(f32::INFINITY, f32::INFINITY, spec, MotionPreference::Full),
        spec.max_ms.0
    );
    // Reduced motion snaps to 0.
    assert_eq!(
        adaptive_duration_ms(300.0, 100_000.0, spec, MotionPreference::Reduce),
        0
    );
    assert_eq!(exit_duration_ms(260, 0.8, MotionPreference::Reduce), 0);
    assert_eq!(exit_duration_ms(260, 0.8, MotionPreference::Full), 208);
}

#[test]
fn rect_transition_duration_reflects_travel_and_area() {
    let a = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: 40.0,
        height: 40.0,
    };
    let b_near = LayoutRect {
        x: 20.0,
        y: 0.0,
        width: 40.0,
        height: 40.0,
    };
    let b_far = LayoutRect {
        x: 400.0,
        y: 300.0,
        width: 320.0,
        height: 480.0,
    };
    let d_near = rect_transition_duration_ms(a, b_near, AdaptiveDurationSpec::PROJECTION, MotionPreference::Full);
    let d_far = rect_transition_duration_ms(a, b_far, AdaptiveDurationSpec::PROJECTION, MotionPreference::Full);
    assert!(d_near < d_far);
    assert!(d_far <= MAX_ADAPTIVE_DURATION_MS);
    assert_eq!(
        rect_transition_duration_ms(a, b_far, AdaptiveDurationSpec::PROJECTION, MotionPreference::Reduce),
        0
    );
}

#[test]
fn visit_decay_tightens_smoothly_and_respects_reduced_motion() {
    let spec = VisitDecaySpec::STANDARD;
    let v1 = visit_decay_duration_ms(300, 1, spec, MotionPreference::Full);
    let v3 = visit_decay_duration_ms(300, 3, spec, MotionPreference::Full);
    let v10 = visit_decay_duration_ms(300, 10, spec, MotionPreference::Full);
    let v100 = visit_decay_duration_ms(300, 100, spec, MotionPreference::Full);
    assert_eq!(v1, 300);
    assert!(v3 < v1 && v10 < v3 && v100 <= v10);
    assert!(v100 >= spec.min_duration_ms.0);
    assert_eq!(visit_decay_duration_ms(300, 1, spec, MotionPreference::Reduce), 0);
    assert_eq!(visit_decay_scale(1, spec, MotionPreference::Reduce), 0.0);

    // Snappy skip decays to 0 after enough visits and ignores min_duration_ms when min_scale == 0.
    let skip_with_floor = VisitDecaySpec {
        min_duration_ms: DurationMs(90),
        ..VisitDecaySpec::SNAPPY_SKIP
    };
    assert!(visit_decay_duration_ms(240, 8, skip_with_floor, MotionPreference::Full) < 90);
    assert_eq!(
        visit_decay_duration_ms(240, 20, skip_with_floor, MotionPreference::Full),
        0
    );

    // Underdamped spring tightens stiffness AND increases damping ratio toward critical damping.
    let base = SpringSpec::bouncy();
    let base_zeta = base.damping / (2.0 * (base.stiffness * base.mass).sqrt());
    let faster = visit_decay_spring(base, 12, spec, MotionPreference::Full);
    let faster_zeta = faster.damping / (2.0 * (faster.stiffness * faster.mass).sqrt());
    assert!(faster.stiffness > base.stiffness);
    assert!(faster_zeta > base_zeta + 0.05 && faster_zeta <= 1.0 + 1e-4);

    // Non-finite / non-positive base spring fields sanitize cleanly.
    let bad = SpringSpec {
        stiffness: f32::NAN,
        damping: -5.0,
        mass: 0.0,
        ..base
    };
    let sanitized = visit_decay_spring(bad, 5, spec, MotionPreference::Full);
    assert!(sanitized.stiffness.is_finite() && sanitized.stiffness > 0.0);
    assert!(sanitized.damping.is_finite() && sanitized.damping > 0.0);
    assert!(sanitized.mass.is_finite() && sanitized.mass > 0.0);
}

#[test]
fn visits_shorten_then_drop_the_entire_intro_including_spring_and_delay() {
    let policy = VisitDecayPolicy::new(2, 5);
    let base = TransitionSpec::spring(crate::TransitionProperty::Opacity, SpringSpec::snappy())
        .delay_ms(80)
        .reduced_motion_instant(false);
    let mut last = base;
    for count in [0, 1, 2, 3, 4, 5, 6, u32::MAX] {
        let visit = policy.resolve(count, MotionPreference::Full);
        let spec = base.for_visit(visit);
        if count <= 2 {
            assert_eq!(spec.duration_ms, base.duration_ms);
            assert_eq!(spec.delay_ms, base.delay_ms);
            assert_eq!(spec.easing, base.easing);
        } else if count <= 5 {
            assert!(spec.duration_ms.0 < last.duration_ms.0);
            assert!(spec.delay_ms.0 < last.delay_ms.0);
            let EasingCurve::Spring(spring) = spec.easing else {
                panic!("expected spring")
            };
            assert!(spring.settle_duration_s() < last.duration_s());
        } else {
            assert_eq!(spec, TransitionSpec::new(base.property, 0));
        }
        let reduced = policy.resolve(count, MotionPreference::Reduce);
        assert_eq!(base.for_visit(reduced), TransitionSpec::new(base.property, 0));
        last = spec;
    }
}

#[test]
fn threshold_and_duration_extremes_are_monotone_and_finite() {
    let full = MotionPreference::Full;
    let none = VisitDecayPolicy::new(u32::MAX, 0);
    let all = VisitDecayPolicy::new(u32::MAX, u32::MAX);
    for count in [0, 1, 2, u32::MAX] {
        assert_eq!(none.resolve(count, full).duration_ms(300), 0);
        let visit = all.resolve(count, full);
        assert_eq!(visit.duration_ms(u32::MAX), u32::MAX);
        for bad in [0.0, -0.5, f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
            assert_eq!(visit.duration_ms(bad), 0);
        }
    }
    let mut policy = VisitDecayPolicy::new(0, 32);
    assert!(policy.resolve(1, full).duration_ms(300) < 300);
    assert_eq!(visit_decay_scale(0, policy.curve, full), policy.resolve(1, full).scale());
    for half_life in [0.0, -1.0, f32::NAN, f32::INFINITY, 0.1, 1.0, 10.0] {
        policy.curve.half_life_visits = half_life;
        for floor in [f32::NAN, f32::INFINITY, -1.0, 0.0, 0.5, 1.0, 2.0] {
            policy.curve.min_scale = floor;
            let mut last = 300;
            for n in 1..=33 {
                let v = policy.resolve(n, full);
                assert!((0.0..=1.0).contains(&v.scale()));
                let ms = v.duration_ms(300);
                assert!(ms <= last);
                last = ms;
            }
            assert_eq!(last, 0);
        }
    }
}

#[test]
fn overlay_timing_is_symmetric_in_displacement_and_bounded_in_both_directions() {
    let spec = AdaptiveDurationSpec::OVERLAY;
    let durations = |w, h, travel| spec.overlay_durations(w, h, travel, MotionPreference::Full);
    let chip = durations(16.0, 20.0, (3.0, -4.0));
    assert_eq!(chip, durations(20.0, 16.0, (0.0, 5.0)));
    let far = durations(16.0, 20.0, (-120.0, 160.0));
    let large = durations(320.0, 200.0, (-120.0, 160.0));
    assert!(chip.enter_ms.0 < far.enter_ms.0 && far.enter_ms.0 < large.enter_ms.0);
    assert!(chip.exit_ms.0 < far.exit_ms.0 && far.exit_ms.0 < large.exit_ms.0);
    let skipped = spec.overlay_durations(320.0, 200.0, (80.0, 0.0), MotionPreference::Reduce);
    assert_eq!((skipped.enter_ms.0, skipped.exit_ms.0), (0, 0));
    let policy = VisitDecayPolicy::new(1, 5);
    assert_eq!(large.for_visit(policy.resolve(1, MotionPreference::Full)), large);
    assert_eq!(large.for_visit(policy.resolve(6, MotionPreference::Full)), skipped);
    let second = large.for_visit(policy.resolve(2, MotionPreference::Full));
    assert!(second.enter_ms.0 < large.enter_ms.0 && second.exit_ms.0 < large.exit_ms.0);
    for a in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
        for b in [0.0, 8.0, -2.0, f32::NAN, f32::INFINITY, f32::MAX] {
            let pair = durations(a, b, (b, a));
            assert!((spec.min_ms.0..=spec.max_ms.0).contains(&pair.enter_ms.0));
            assert!((spec.min_ms.0..=pair.enter_ms.0).contains(&pair.exit_ms.0));
        }
    }
    assert_eq!(
        durations(f32::MAX, f32::MAX, (f32::MAX, f32::MAX)).enter_ms.0,
        spec.max_ms.0
    );
    assert_eq!(durations(-100.0, -100.0, (0.0, 0.0)).enter_ms.0, spec.min_ms.0);
}

#[test]
fn counts_are_independent_saturating_and_resilient_to_storage_failure() {
    use core::cell::Cell;
    assert_eq!(visit_key("preferences/设置"), "nv.motion.visits.preferences/设置");
    let store = MemoryVisitStore::default();
    assert_eq!(store.record_visit("inbox"), 1);
    assert_eq!(store.clone().record_visit("inbox"), 2);
    assert_eq!(store.record_visit("compose"), 1);
    let count = Cell::new(u32::MAX - 1);
    let saved = (
        |_: &str| Some(count.get()),
        |_: &str, n| {
            count.set(n);
            true
        },
    );
    assert_eq!(saved.record_visit("alert"), u32::MAX);
    assert_eq!(saved.record_visit("alert"), u32::MAX);
    assert_eq!(count.get(), u32::MAX);
    let unavailable = (
        |_: &str| None,
        |_: &str, _: u32| -> bool { panic!("failed reads must never overwrite data") },
    );
    assert_eq!(unavailable.record_visit("alert"), 1);
    let read_only = (|_: &str| Some(3), |_: &str, _: u32| false);
    assert_eq!(read_only.record_visit("alert"), 4);
}

#[test]
fn invalid_geometry_and_reference_values_stay_within_ordered_bounds() {
    let full = MotionPreference::Full;
    let spec = AdaptiveDurationSpec::PROJECTION;
    for value in [f32::NAN, f32::NEG_INFINITY, -1.0, 0.0, 1.0, f32::MAX, f32::INFINITY] {
        let custom = AdaptiveDurationSpec {
            min_ms: DurationMs(280),
            max_ms: DurationMs(100),
            reference_distance_dp: value,
            reference_area_dp2: value,
            exit_ratio: value,
        };
        let pair = custom.overlay_durations(30.0, 40.0, (25.0, -50.0), full);
        assert!((100..=280).contains(&pair.enter_ms.0));
        assert!((100..=pair.enter_ms.0).contains(&pair.exit_ms.0));
        let a = LayoutRect {
            x: value,
            y: -value,
            width: value,
            height: value,
        };
        let b = LayoutRect {
            x: 10.0,
            y: 30.0,
            width: 0.0,
            height: -3.0,
        };
        let ms = rect_transition_duration_ms(a, b, spec, full);
        assert!((spec.min_ms.0..=spec.max_ms.0).contains(&ms));
        assert_eq!(rect_transition_duration_ms(b, a, spec, full), ms);
        assert_eq!(rect_transition_duration_ms(a, b, spec, MotionPreference::Reduce), 0);
    }
    let a = LayoutRect {
        x: f32::MAX,
        y: 0.0,
        width: f32::MAX,
        height: f32::MAX,
    };
    let b = LayoutRect { x: -f32::MAX, ..a };
    assert_eq!(rect_transition_duration_ms(a, b, spec, full), spec.max_ms.0);
    let at_rest = LayoutRect { x: 0.0, ..a };
    assert!(
        rect_transition_duration_ms(at_rest, LayoutRect { x: 100.0, ..a }, spec, full)
            > rect_transition_duration_ms(at_rest, at_rest, spec, full)
    );
}

#[test]
fn visit_spring_without_nominal_duration_uses_its_natural_duration() {
    let spring = SpringSpec::gentle();
    let timed = TransitionSpec::spring(crate::TransitionProperty::Opacity, spring).delay_ms(60);
    let implicit = TransitionSpec::new(timed.property, 0)
        .easing(EasingCurve::Spring(spring)).delay_ms(60).reduced_motion_instant(false);
    let policy = VisitDecayPolicy::new(1, 3);
    for count in 1..=4 {
        for pref in [MotionPreference::Full, MotionPreference::Reduce] {
            let visit = policy.resolve(count, pref);
            let resolved = implicit.for_visit(visit);
            assert_eq!(resolved, timed.for_visit(visit));
            assert!(resolved.reduced_motion_instant);
        }
    }
}

#[test]
fn visit_retiming_sanitizes_invalid_spring_parameters_before_scaling() {
    let visit = VisitDecayPolicy::new(1, 4).resolve(3, MotionPreference::Full);
    let resolve = |s| TransitionSpec::all(500).easing(EasingCurve::Spring(s)).for_visit(visit);
    for bad in [f32::NAN, -1.0, f32::INFINITY] {
        let invalid = SpringSpec {
            rest_displacement: bad,
            rest_velocity: bad,
            ..SpringSpec::from_raw(bad, bad, bad)
        };
        assert_eq!(resolve(invalid), resolve(SpringSpec::snappy()));
    }
}
