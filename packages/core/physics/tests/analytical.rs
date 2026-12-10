//! Analytical random-access evaluation (`SpringState::eval_at`, `DecayState::eval_at`,
//! `DecayState::eval_at_clamped`), exact settle durations, and WAAPI stop-sampler parity tests.

use nativeview_physics::{
    sample_decay_waapi_stops, sample_spring_waapi_stops, DecaySpec, DecayState, SpringSpec,
    SpringState, WaapiStop,
};

/// Under-damped, near-critical (both sides), critical, and over-damped specs.
fn specs() -> [SpringSpec; 8] {
    [
        SpringSpec::bouncy(),
        SpringSpec::snappy(),
        SpringSpec::from_damping_ratio(1.0 - 1e-5, 0.35),
        SpringSpec::from_omega(18.0),
        SpringSpec::from_damping_ratio(1.0 + 1e-5, 0.35),
        SpringSpec::stiff(),
        SpringSpec::from_damping_ratio(2.5, 0.4),
        SpringSpec::from_damping_ratio(40.0, 0.02),
    ]
}

fn states() -> [SpringState; 6] {
    [
        SpringState::new(0.0, 100.0),
        SpringState::new(250.0, -40.0),
        SpringState::with_velocity(0.0, 900.0, 0.0),
        SpringState::with_velocity(10.0, -1800.0, 100.0),
        SpringState::with_velocity(0.0, 1.0, 1.0),
        SpringState::with_velocity(-3.0, 0.5, -3.0),
    ]
}

/// Brute-force latest time in `[0, 10]` where the analytical trajectory is outside the rest box.
fn last_unsettled_time(state: SpringState, spec: &SpringSpec) -> f32 {
    let mut last = 0.0;
    let mut t = 0.0_f32;
    while t <= 10.0 {
        let (x, v) = state.eval_at(spec, t);
        if (x, v) != (state.target, 0.0) {
            last = t;
        }
        t += 2e-4;
    }
    last
}

#[test]
fn spring_eval_at_is_bit_identical_to_single_step_in_every_regime() {
    for spec in specs() {
        for state in states() {
            for t in [1e-4_f32, 1.0 / 120.0, 1.0 / 60.0, 0.05, 0.137, 0.25, 0.5, 1.0, 3.0] {
                let mut stepped = state;
                stepped.step(&spec, t);
                assert_eq!(
                    state.eval_at(&spec, t),
                    (stepped.value, stepped.velocity),
                    "spec={spec:?} state={state:?} t={t}"
                );
            }
        }
    }
}

#[test]
fn spring_eval_at_composes_and_velocity_is_the_exact_derivative() {
    for spec in specs() {
        for state in states() {
            let (t1, t2) = (0.07_f32, 0.11_f32);
            let (x1, v1) = state.eval_at(&spec, t1);
            let mid = SpringState::with_velocity(x1, v1, state.target);
            let (x_direct, v_direct) = state.eval_at(&spec, t1 + t2);
            let (x_chain, v_chain) = mid.eval_at(&spec, t2);
            let scale = 1.0 + state.velocity.abs() * 1e-2 + (state.value - state.target).abs();
            assert!((x_direct - x_chain).abs() < 1e-4 * scale, "{spec:?} {state:?}");
            assert!((v_direct - v_chain).abs() < 1e-2 * scale, "{spec:?} {state:?}");

            let h = 1e-4_f32;
            let t = 0.05_f32;
            let (xp, _) = state.eval_at(&spec, t + h);
            let (xm, _) = state.eval_at(&spec, t - h);
            let (_, v) = state.eval_at(&spec, t);
            let numeric = (f64::from(xp) - f64::from(xm)) / f64::from(2.0 * h);
            assert!(
                (numeric - f64::from(v)).abs() < 2e-2 * f64::from(scale) + 1e-3 * f64::from(v.abs()),
                "derivative mismatch {spec:?} {state:?}: numeric={numeric} v={v}"
            );
        }
    }
}

#[test]
fn spring_settle_duration_is_conservative_tight_and_snaps_eval_at() {
    for spec in specs() {
        for state in states() {
            let t_settle = state.settle_duration_s(&spec);
            assert!((0.01..=10.0).contains(&t_settle), "{spec:?} {state:?} -> {t_settle}");
            assert_eq!(state.eval_at(&spec, t_settle), (state.target, 0.0));
            for k in 1..=40 {
                let t = t_settle + k as f32 * 0.05;
                assert_eq!(state.eval_at(&spec, t), (state.target, 0.0), "t={t}");
            }
            let brute = last_unsettled_time(state, &spec);
            assert!(t_settle + 2e-4 >= brute, "{spec:?} {state:?}: settle={t_settle} < {brute}");
            let slack = t_settle - brute;
            assert!(
                slack <= 0.35 * brute.max(0.05),
                "{spec:?} {state:?}: settle={t_settle} brute={brute} (envelope too loose)"
            );
        }
    }
}

#[test]
fn spring_settle_duration_accounts_for_displacement_and_velocity() {
    let spec = SpringSpec::snappy();
    let at_rest = SpringState::settled(42.0);
    assert_eq!(at_rest.settle_duration_s(&spec), 0.0);
    assert_eq!(at_rest.eval_at(&spec, 0.3), (42.0, 0.0));

    // Zero displacement but non-zero launch velocity still needs time to settle.
    let flick = SpringState::with_velocity(0.0, 400.0, 0.0);
    let harder = SpringState::with_velocity(0.0, 4000.0, 0.0);
    assert!(flick.settle_duration_s(&spec) > 0.1);
    assert!(harder.settle_duration_s(&spec) > flick.settle_duration_s(&spec));

    let near = SpringState::new(0.0, 1.0);
    let far = SpringState::new(0.0, 1000.0);
    assert!(far.settle_duration_s(&spec) > near.settle_duration_s(&spec));

    // Velocity toward the target vs away from it: away needs longer.
    let toward = SpringState::with_velocity(0.0, 300.0, 100.0);
    let away = SpringState::with_velocity(0.0, -300.0, 100.0);
    assert!(away.settle_duration_s(&spec) > toward.settle_duration_s(&spec));

    // Tiny residual motion clamps to the 10 ms floor; undamped springs clamp to 10 s.
    let tiny = SpringState::new(0.0, 1.1e-3);
    assert_eq!(tiny.settle_duration_s(&SpringSpec::from_omega(5000.0)), 0.01);
    let undamped = SpringSpec::new(100.0, 0.0, 1.0);
    assert_eq!(SpringState::new(0.0, 1.0).settle_duration_s(&undamped), 10.0);
    assert_ne!(SpringState::new(0.0, 1.0).eval_at(&undamped, 10.0), (1.0, 0.0));
}

#[test]
fn spring_settle_duration_is_continuous_across_critical_damping() {
    let state = SpringState::with_velocity(0.0, 600.0, 100.0);
    let at_one = state.settle_duration_s(&SpringSpec::from_damping_ratio(1.0, 0.35));
    for eps in [1e-3_f32, 1e-5, 1e-7] {
        for zeta in [1.0 - eps, 1.0 + eps] {
            let t = state.settle_duration_s(&SpringSpec::from_damping_ratio(zeta, 0.35));
            // The over-damped bound's slow rate deviates by ~sqrt(2 eps) from critical.
            let limit = 1.5 * (2.0 * eps).sqrt() + 1e-4;
            assert!(((t - at_one) / at_one).abs() < limit, "zeta={zeta}: {t} vs {at_one}");
        }
    }
}

#[test]
fn spring_eval_at_sanitizes_time_state_and_extreme_specs() {
    let spec = SpringSpec::snappy();
    let s = SpringState::with_velocity(12.0, 34.0, 100.0);
    for bad_t in [-1.0_f32, -0.0, 0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(s.eval_at(&spec, bad_t), (12.0, 34.0));
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(SpringState::with_velocity(bad, 1.0, 5.0).eval_at(&spec, 0.1), (5.0, 0.0));
        assert_eq!(SpringState::with_velocity(1.0, bad, 5.0).eval_at(&spec, 0.1), (5.0, 0.0));
        assert_eq!(SpringState::with_velocity(1.0, bad, 5.0).settle_duration_s(&spec), 0.0);
        // A non-finite target is repaired to 0.0 exactly like `step`.
        let mut stepped = SpringState::new(50.0, bad);
        stepped.step(&spec, 0.1);
        assert_eq!(SpringState::new(50.0, bad).eval_at(&spec, 0.1), (stepped.value, stepped.velocity));
        assert!(SpringState::new(50.0, bad).settle_duration_s(&spec) > 0.0);
    }

    for extreme in [
        SpringSpec::from_omega(1e20),
        SpringSpec::from_omega(1e-3),
        SpringSpec::from_damping_ratio(1e38, 0.01),
        SpringSpec::new(f32::NAN, f32::INFINITY, -1.0),
    ] {
        let st = SpringState::with_velocity(-50.0, 1e4, 75.0);
        let t = st.settle_duration_s(&extreme);
        assert!((0.01..=10.0).contains(&t), "{extreme:?}: {t}");
        for probe in [1e-3_f32, 0.1, t] {
            let (x, v) = st.eval_at(&extreme, probe);
            assert!(x.is_finite() && v.is_finite(), "{extreme:?} t={probe}: ({x}, {v})");
        }
    }

    // Huge magnitudes and f32 ULP-scale targets still settle exactly on target.
    let huge = SpringState::with_velocity(f32::MAX, f32::MAX, -f32::MAX);
    let (x, v) = huge.eval_at(&spec, 0.016);
    assert!(x.is_finite() && v.is_finite() || (x, v) == (-f32::MAX, 0.0));
    let far = SpringState::new(1e7, 1e7 + 100.0);
    assert_eq!(far.eval_at(&spec, far.settle_duration_s(&spec)), (1e7 + 100.0, 0.0));
}

#[test]
fn decay_eval_at_matches_step_and_stops_exactly_at_projected_distance() {
    for spec in [DecaySpec::apple(), DecaySpec::android(), DecaySpec::desktop()] {
        for (x0, v0) in [(0.0_f32, 1200.0_f32), (50.0, -3000.0), (-10.0, 9000.0), (5.0, 11.0)] {
            let state = DecayState::new(x0, v0);
            let t_stop = state.settle_duration_s(&spec);
            assert_eq!(t_stop, spec.stop_time_s(v0));
            for t in [1e-3_f32, 1.0 / 60.0, 0.2, 0.7, t_stop * 0.5, t_stop, t_stop + 1.0] {
                let mut stepped = state;
                stepped.step(&spec, t);
                assert_eq!(state.eval_at(&spec, t), (stepped.value, stepped.velocity), "t={t}");
            }
            let rest = x0 + spec.projected_distance(v0);
            let (x_end, v_end) = state.eval_at(&spec, t_stop);
            assert!((x_end - rest).abs() <= 1e-3 * rest.abs().max(1.0), "{x_end} vs {rest}");
            assert_eq!(v_end, 0.0);
            assert_eq!(state.eval_at(&spec, t_stop + 5.0), (x_end, 0.0));

            // Frame-rate independent resting position (60/120/144/1000 Hz, and 250 ms hitches).
            for dt in [1.0 / 60.0, 1.0 / 120.0, 1.0 / 144.0, 1e-3, 0.25] {
                let mut s = state;
                let mut guard = 0;
                while !s.step(&spec, dt) {
                    guard += 1;
                    assert!(guard < 100_000);
                }
                assert!((s.value - x_end).abs() <= 1e-3 * x_end.abs().max(1.0), "dt={dt}");
                assert_eq!(s.velocity, 0.0);
            }
        }
    }
}

#[test]
fn decay_eval_at_sanitizes_and_clamps_launch_velocity() {
    let spec = DecaySpec::apple();
    let s = DecayState::new(15.0, 500.0);
    for bad_t in [-1.0_f32, -0.0, 0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(s.eval_at(&spec, bad_t), (15.0, 500.0));
    }
    assert_eq!(DecayState::new(0.0, 1e9).eval_at(&spec, 0.0), (0.0, spec.max_velocity));
    assert_eq!(DecayState::new(f32::NAN, 100.0).eval_at(&spec, 0.1), (0.0, 0.0));
    assert_eq!(DecayState::new(3.0, f32::NAN).eval_at(&spec, 0.1), (3.0, 0.0));
    assert_eq!(DecayState::new(3.0, 5.0).eval_at(&spec, 0.1), (3.0, 0.0));
    assert_eq!(DecayState::new(3.0, 5.0).settle_duration_s(&spec), 0.0);
    assert_eq!(DecayState::new(3.0, f32::INFINITY).settle_duration_s(&spec), 0.0);
}

#[test]
fn decay_eval_at_clamped_stops_dead_at_the_exact_boundary_hit() {
    let spec = DecaySpec::apple();
    let fling = DecayState::new(0.0, 2000.0);
    let t_hit = spec.time_to_reach(0.0, 2000.0, 300.0).expect("300 is reachable");
    let before = t_hit * 0.5;
    assert_eq!(fling.eval_at_clamped(&spec, before, -300.0, 300.0), fling.eval_at(&spec, before));
    assert_eq!(fling.eval_at_clamped(&spec, t_hit, -300.0, 300.0), (300.0, 0.0));
    assert_eq!(fling.eval_at_clamped(&spec, 10.0, -300.0, 300.0), (300.0, 0.0));
    // Swapped and NaN bounds.
    assert_eq!(fling.eval_at_clamped(&spec, 10.0, 300.0, -300.0), (300.0, 0.0));
    let free = fling.eval_at(&spec, 10.0);
    assert_eq!(fling.eval_at_clamped(&spec, 10.0, f32::NAN, f32::NAN), free);
    assert_eq!(fling.eval_at_clamped(&spec, 10.0, f32::NEG_INFINITY, f32::INFINITY), free);

    // Negative velocity hits the lower bound.
    let back = DecayState::new(0.0, -2000.0);
    assert_eq!(back.eval_at_clamped(&spec, 10.0, -120.0, 1e6), (-120.0, 0.0));
    // Out-of-reach bound behaves like the free trajectory.
    assert_eq!(fling.eval_at_clamped(&spec, 10.0, -1e6, 1e6), free);
    // Starting outside snaps to the nearest bound; starting on a bound moving outward stays.
    assert_eq!(DecayState::new(500.0, -50.0).eval_at_clamped(&spec, 0.0, -300.0, 300.0), (300.0, 0.0));
    assert_eq!(DecayState::new(300.0, 900.0).eval_at_clamped(&spec, 0.2, -300.0, 300.0), (300.0, 0.0));
    assert_eq!(DecayState::new(f32::NAN, 1.0).eval_at_clamped(&spec, 0.2, 5.0, 9.0), (5.0, 0.0));
}

fn assert_stop_shape(stops: &[WaapiStop], start: f32, end: f32) {
    assert!(stops.len() >= 2);
    assert_eq!(stops[0], WaapiStop { offset: 0.0, value: start });
    assert_eq!(stops[stops.len() - 1], WaapiStop { offset: 1.0, value: end });
    for pair in stops.windows(2) {
        assert!(pair[0].offset <= pair[1].offset, "offsets must be non-decreasing: {pair:?}");
    }
    assert!(stops.iter().all(|s| (0.0..=1.0).contains(&s.offset) && s.value.is_finite()));
}

/// Linearly interpolates WAAPI stops at normalized offset `u` (`easing: "linear"`).
fn interpolate(stops: &[WaapiStop], u: f32) -> f32 {
    let i = stops.partition_point(|s| s.offset <= u).clamp(1, stops.len() - 1);
    let (a, b) = (stops[i - 1], stops[i]);
    if b.offset <= a.offset {
        return b.value;
    }
    a.value + (b.value - a.value) * ((u - a.offset) / (b.offset - a.offset)).clamp(0.0, 1.0)
}

#[test]
fn spring_waapi_stops_follow_eval_at_and_reconstruct_the_trajectory() {
    for spec in specs() {
        for state in states() {
            let mut buf = [WaapiStop::default(); 64];
            let (count, duration) = sample_spring_waapi_stops(&state, &spec, &mut buf);
            assert_eq!(duration, state.settle_duration_s(&spec));
            let stops = &buf[..count];
            assert_stop_shape(stops, state.value, state.target);
            for stop in &stops[..count - 1] {
                let (x, _) = state.eval_at(&spec, stop.offset * duration);
                let tol = 1e-4 * (1.0 + (state.target - state.value).abs() + state.velocity.abs() * 1e-2);
                assert!((x - stop.value).abs() <= tol, "{spec:?} {state:?} {stop:?} vs {x}");
            }
            // WAAPI linear playback stays within 0.5 % of the peak excursion of the analytic curve.
            let (mut peak, mut max_err) = ((state.value - state.target).abs(), 0.0_f32);
            for k in 0..=4000 {
                let u = k as f32 / 4000.0;
                let analytic = state.eval_at(&spec, u * duration).0;
                peak = peak.max((analytic - state.target).abs());
                max_err = max_err.max((interpolate(stops, u) - analytic).abs());
            }
            assert!(max_err <= 5e-3 * peak + spec.rest_displacement, "{spec:?} {state:?}: err {max_err} / peak {peak}");
        }
    }
}

#[test]
fn spring_waapi_stop_count_adapts_to_oscillation_and_capacity() {
    let state = SpringState::new(0.0, 100.0);
    let count = |spec: SpringSpec, cap: usize| {
        let mut buf = [WaapiStop::default(); 256];
        sample_spring_waapi_stops(&state, &spec, &mut buf[..cap]).0
    };
    let over = count(SpringSpec::from_damping_ratio(2.0, 0.35), 256);
    let snappy = count(SpringSpec::snappy(), 256);
    let bouncy = count(SpringSpec::bouncy(), 256);
    assert_eq!(over, 24);
    assert!(over < snappy && snappy < bouncy, "{over} {snappy} {bouncy}");
    assert_eq!(count(SpringSpec::bouncy(), 64), 64);
    assert_eq!(count(SpringSpec::bouncy(), 2), 2);
    assert_eq!(count(SpringSpec::bouncy(), 1), 0);
    assert_eq!(count(SpringSpec::bouncy(), 0), 0);

    // Settled springs emit a zero-duration two-stop animation.
    let mut buf = [WaapiStop::default(); 8];
    let (n, d) = sample_spring_waapi_stops(&SpringState::settled(7.0), &SpringSpec::snappy(), &mut buf);
    assert_eq!((n, d), (2, 0.0));
    assert_stop_shape(&buf[..n], 7.0, 7.0);
    // Non-finite state collapses onto the sanitized target.
    let (n, _) = sample_spring_waapi_stops(
        &SpringState::with_velocity(f32::NAN, 3.0, f32::INFINITY),
        &SpringSpec::snappy(),
        &mut buf,
    );
    assert_stop_shape(&buf[..n], 0.0, 0.0);
}

#[test]
fn waapi_current_time_interruption_recovers_exact_pose_and_velocity() {
    let spec = SpringSpec::bouncy();
    let state = SpringState::with_velocity(0.0, 300.0, 120.0);
    let mut buf = [WaapiStop::default(); 64];
    let (count, duration) = sample_spring_waapi_stops(&state, &spec, &mut buf);
    // The browser reports currentTime in ms; at any stop the analytical pose matches playback.
    let stop = buf[count / 3];
    let current_time_ms = stop.offset * duration * 1000.0;
    let (x, v) = state.eval_at(&spec, current_time_ms / 1000.0);
    assert!((x - stop.value).abs() < 1e-3);
    // Relaunching toward a new target from the recovered pose is continuous in value and
    // velocity (native `step` agrees).
    let relaunched = SpringState::with_velocity(x, v, -40.0);
    assert_eq!(relaunched.eval_at(&spec, 0.0), (x, v));
    let mut native = state;
    native.step(&spec, current_time_ms / 1000.0);
    native.retarget(-40.0);
    assert_eq!(native, relaunched);
}

#[test]
fn decay_waapi_stops_follow_eval_at_clamped() {
    let spec = DecaySpec::apple();
    for clamp in [None, Some((-300.0_f32, 300.0_f32)), Some((300.0, -300.0)), Some((-1e6, 1e6))] {
        for state in [DecayState::new(0.0, 2000.0), DecayState::new(40.0, -2600.0)] {
            let (lo, hi) = clamp.map_or((f32::NEG_INFINITY, f32::INFINITY), |(a, b)| (a.min(b), a.max(b)));
            let mut buf = [WaapiStop::default(); 48];
            let (count, duration) = sample_decay_waapi_stops(&state, &spec, clamp, &mut buf);
            assert_eq!(count, 24);
            let rest = state.eval_at_clamped(&spec, duration, lo, hi);
            assert_eq!(rest.1, 0.0);
            assert_stop_shape(&buf[..count], state.value, rest.0);
            assert!(duration <= state.settle_duration_s(&spec));
            for stop in &buf[..count - 1] {
                let (x, _) = state.eval_at_clamped(&spec, stop.offset * duration, lo, hi);
                assert!((x - stop.value).abs() <= 1e-3 * (1.0 + x.abs()), "{stop:?} vs {x}");
            }
            let travel = (rest.0 - state.value).abs();
            for k in 0..=1000 {
                let u = k as f32 / 1000.0;
                let analytic = state.eval_at_clamped(&spec, u * duration, lo, hi).0;
                assert!((interpolate(&buf[..count], u) - analytic).abs() <= 3e-3 * travel);
            }
        }
    }
    let mut buf = [WaapiStop::default(); 8];
    let (n, d) = sample_decay_waapi_stops(&DecayState::new(500.0, 10.0), &spec, Some((0.0, 300.0)), &mut buf);
    assert_eq!((n, d), (2, 0.0));
    assert_stop_shape(&buf[..n], 300.0, 300.0);
    let (n, d) = sample_decay_waapi_stops(&DecayState::settled(9.0), &spec, None, &mut buf);
    assert_eq!((n, d), (2, 0.0));
    assert_stop_shape(&buf[..n], 9.0, 9.0);
    assert_eq!(sample_decay_waapi_stops(&DecayState::new(0.0, 900.0), &spec, None, &mut buf[..1]).0, 0);
}

#[test]
fn spring_waapi_stop_count_saturates_for_stiff_undamped_springs() {
    // `omega0 ~ 1.8e19` (and `1e9` on 32-bit `usize`) makes the half-oscillation stop budget
    // exceed `usize::MAX`; the count must saturate to the buffer instead of overflowing.
    let state = SpringState::new(0.0, 100.0);
    for spec in [
        SpringSpec::from_raw(1e18, 0.0, 1.0),
        SpringSpec::from_raw(f32::MAX, 0.0, 1.0),
        SpringSpec::from_raw(f32::MAX, 0.0, 1e-30),
    ] {
        let mut buf = [WaapiStop::default(); 48];
        let (count, duration) = sample_spring_waapi_stops(&state, &spec, &mut buf);
        assert_eq!(count, buf.len(), "{spec:?}");
        assert_eq!(duration, 10.0, "undamped springs report the 10 s cap");
        assert_stop_shape(&buf[..count], 0.0, 100.0);
    }
}

#[test]
fn spring_waapi_two_stop_buffer_writes_start_and_target() {
    let state = SpringState::with_velocity(5.0, -40.0, 90.0);
    let mut buf = [WaapiStop { offset: 9.0, value: 9.0 }; 3];
    let (count, duration) = sample_spring_waapi_stops(&state, &SpringSpec::bouncy(), &mut buf[..2]);
    assert_eq!((count, duration), (2, state.settle_duration_s(&SpringSpec::bouncy())));
    assert_stop_shape(&buf[..2], 5.0, 90.0);
    assert_eq!(buf[2], WaapiStop { offset: 9.0, value: 9.0 });
}

#[test]
fn lightly_damped_waapi_stops_resolve_late_half_oscillations() {
    // `zeta <= 0.1`: dozens of half-oscillations of constant period. Grading the quadrature
    // grid by `omega0 * T` left late cells several periods wide (7.1 % / 0.57 % error at
    // `zeta = 0.02 / 0.05`). At `zeta = 0.02` the 4-stops-per-half-oscillation budget, not the
    // grid, bounds the error.
    for (zeta, max_rel_err) in [(0.02_f32, 5e-2_f32), (0.05, 5e-3), (0.1, 5e-3), (0.2, 5e-3), (0.39, 5e-3)] {
        let spec = SpringSpec::from_damping_ratio(zeta, 0.4);
        let state = SpringState::new(0.0, 100.0);
        let mut buf = [WaapiStop::default(); 512];
        let (count, duration) = sample_spring_waapi_stops(&state, &spec, &mut buf);
        let stops = &buf[..count];
        assert_stop_shape(stops, 0.0, 100.0);
        let (mut peak, mut max_err) = (0.0_f32, 0.0_f32);
        for k in 0..=20_000 {
            let u = k as f32 / 20_000.0;
            let analytic = state.eval_at(&spec, u * duration).0;
            peak = peak.max((analytic - 100.0).abs());
            max_err = max_err.max((interpolate(stops, u) - analytic).abs());
        }
        assert!(max_err <= max_rel_err * peak, "zeta {zeta}: {count} stops, err {max_err} / peak {peak}");
    }
}

#[test]
fn critically_damped_velocity_avoids_cancellation_at_small_t() {
    // `x0 = -1e15`, `omega0 = 1e3`: `omega0 * x0 = -1e18` (f64 ULP 128) dwarfs `v0 = 1e3`.
    let spec = SpringSpec::from_omega(1e3);
    let state = SpringState::with_velocity(0.0, 1e3, 1e15);
    let t = 1e-18_f32;
    let (w, v0, x0, tt) = (1e3_f64, 1e3_f64, -1e15_f64, f64::from(t));
    let expected = (-w * tt).exp() * (v0 - w * (v0 + w * x0) * tt);
    let (_, v) = state.eval_at(&spec, t);
    assert!((f64::from(v) - expected).abs() <= 1e-6 * expected.abs(), "{v} vs {expected}");
}

#[test]
fn decay_settles_at_exactly_stop_eps_and_under_a_sub_eps_velocity_cap() {
    let apple = DecaySpec::apple();
    for v in [10.0_f32, -10.0] {
        let at_eps = DecayState::new(3.0, v);
        assert!(at_eps.is_settled(&apple));
        assert_eq!(at_eps.settle_duration_s(&apple), 0.0);
        assert_eq!(at_eps.eval_at(&apple, at_eps.settle_duration_s(&apple)), (3.0, 0.0));
    }
    assert!(!DecayState::new(3.0, 10.001).is_settled(&apple));

    // `max_velocity <= stop_velocity_eps`: every launch is clamped below the stop threshold.
    let capped = DecaySpec::new(0.998, 50.0, 20.0);
    for state in [DecayState::new(7.0, 5000.0), DecayState::new(7.0, -20.0)] {
        assert!(state.is_settled(&capped));
        assert_eq!(state.settle_duration_s(&capped), 0.0);
        assert_eq!(state.eval_at(&capped, 0.0), (7.0, 0.0));
        assert_eq!(state.eval_at(&capped, 0.3), (7.0, 0.0));
        let mut stepped = state;
        assert!(stepped.step(&capped, 1.0 / 60.0));
        assert_eq!(stepped, DecayState::settled(7.0));
        let mut buf = [WaapiStop::default(); 8];
        let (n, d) = sample_decay_waapi_stops(&state, &capped, None, &mut buf);
        assert_eq!((n, d), (2, 0.0));
        assert_stop_shape(&buf[..n], 7.0, 7.0);
    }
}

#[test]
fn decay_on_a_bound_moving_outward_stops_immediately_at_sub_micro_velocity() {
    // `stop_velocity_eps = 1e-9` keeps a `5e-7` velocity active.
    let spec = DecaySpec::new(0.998, 1e-9, 6000.0);
    for (state, bound) in [(DecayState::new(300.0, 5e-7), 300.0), (DecayState::new(-300.0, -5e-7), -300.0)] {
        assert!(!state.is_settled(&spec));
        assert_eq!(state.eval_at_clamped(&spec, 0.0, -300.0, 300.0), (bound, 0.0));
        assert_eq!(state.eval_at_clamped(&spec, 2.0, -300.0, 300.0), (bound, 0.0));
        let mut buf = [WaapiStop::default(); 8];
        let (n, d) = sample_decay_waapi_stops(&state, &spec, Some((-300.0, 300.0)), &mut buf);
        assert_eq!((n, d), (2, 0.0));
        assert_stop_shape(&buf[..n], bound, bound);
    }
    // A sub-micro velocity still reaches a target within its projected distance.
    let t = spec.time_to_reach(0.0, 5e-7, 1e-7).expect("within projected distance");
    assert!((spec.evaluate(0.0, 5e-7, t).0 - 1e-7).abs() < 1e-12);
    assert!(spec.time_to_reach(0.0, 5e-7, 1e-6).is_none());
    assert!(spec.time_to_reach(0.0, 0.0, 0.0).is_none());
}

#[test]
fn degenerate_infinite_clamp_ranges_are_unbounded() {
    let spec = DecaySpec::apple();
    let fling = DecayState::new(5.0, 1000.0);
    let (lo, hi) = (f32::NEG_INFINITY, f32::INFINITY);
    let mut free = [WaapiStop::default(); 32];
    let (free_n, free_d) = sample_decay_waapi_stops(&fling, &spec, None, &mut free);
    for (a, b) in [
        (f32::INFINITY, f32::INFINITY),
        (f32::NEG_INFINITY, f32::NEG_INFINITY),
        (f32::INFINITY, f32::NAN),
        (f32::NAN, f32::NEG_INFINITY),
    ] {
        for t in [0.0_f32, 0.1, 10.0] {
            let clamped = fling.eval_at_clamped(&spec, t, a, b);
            assert_eq!(clamped, fling.eval_at_clamped(&spec, t, lo, hi), "({a}, {b}) at {t}");
            assert!(clamped.0.is_finite());
        }
        let mut buf = [WaapiStop::default(); 32];
        let (n, d) = sample_decay_waapi_stops(&fling, &spec, Some((a, b)), &mut buf);
        assert_eq!((n, d), (free_n, free_d));
        assert_eq!(buf[..n], free[..free_n], "({a}, {b})");
    }
}
