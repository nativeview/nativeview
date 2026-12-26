//! Compiler regressions: linear timings through bending mappings and clamps, velocity chains
//! under alternating repeats, and the reversed-iteration velocity jump.

use super::*;

/// Asserts `plan` played the way WAAPI plays it matches `active` mapped through `chain`
/// (scalar chains) at every millisecond up to `horizon_s`, away from `skip` instants.
fn assert_chain_tracks_native(active: &ActiveAnimation, chain: &ValueChain, horizon_s: f32, tolerance: f32, skip: &[f32]) {
    let plan = compile_waapi_track(active, chain);
    let steps = (horizon_s * 1000.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / 1000.0;
        if skip.iter().any(|s| (t - s).abs() < 2e-3) {
            continue;
        }
        let (v, vel) = active.eval_at(t);
        let native = scalar(chain.eval(v, vel));
        let web = play(&plan, f64::from(t) * 1000.0);
        assert!((native - web).abs() <= tolerance, "t = {t}: native {native} vs WAAPI {web}");
    }
}

#[test]
fn linear_timings_keep_mapping_breakpoints_and_clamp_knees() {
    // The crate-doc scale curve: a peak at 0 between two 0.85 ends.
    let lut = ScalarMapping::interpolate(&[-150.0, 0.0, 150.0], &[0.85, 1.0, 0.85], Extrapolation::Clamp);
    let chain = ValueChain::default().then(ChainOp::Scalar(lut));
    let active = with_timing(150.0, 1000, EasingCurve::Linear).start(-150.0, 0.0, FULL);
    assert_eq!(play(&compile_waapi_track(&active, &chain), 500.0), 1.0, "the peak survives");
    assert_chain_tracks_native(&active, &chain, 1.2, 1e-4, &[]);

    // Through an affine step first, and with a narrower clamped LUT (knees inside the ramp).
    let chain = ValueChain::default()
        .then(ChainOp::Scalar(ScalarMapping::Affine { scale: 2.0, offset: 10.0 }))
        .then(ChainOp::Scalar(ScalarMapping::interpolate(&[60.0, 110.0], &[0.0, 1.0], Extrapolation::Clamp)));
    let active = with_timing(100.0, 500, EasingCurve::Linear).start(0.0, 0.0, FULL);
    assert_chain_tracks_native(&active, &chain, 0.6, 1e-4, &[]);

    // A clamp around a linear timing bends where the value crosses its bounds.
    assert_tracks_native(with_clamp(20.0, 80.0, with_timing(100.0, 500, EasingCurve::Linear)), (0.0, 0.0), 0.6, 1e-3);

    // A three-stop color ramp keeps its middle color as a keyframe at the right offset.
    let (red, white, green) = (ColorRgba::rgb(255, 0, 0), ColorRgba::WHITE, ColorRgba::rgb(0, 255, 0));
    let colors = ValueChain::default()
        .then(ChainOp::Color(ColorMapping::interpolate(&[0.0, 50.0, 100.0], &[red, white, green], Extrapolation::Clamp)));
    let plan = compile_waapi_track(&with_timing(100.0, 400, EasingCurve::Linear).start(0.0, 0.0, FULL), &colors);
    let frames = &plan.tracks[0].keyframes;
    assert!(
        frames.iter().any(|k| (k.offset - 0.5).abs() < 1e-6 && k.value == WaapiValue::Color(white)),
        "white at 50%: {frames:?}"
    );

    // An arbitrary function cannot be linearized: it is sampled.
    let mapped = ValueChain::default().then(ChainOp::Scalar(ScalarMapping::Map(|v| (v / 30.0).sin())));
    let plan = compile_waapi_track(&with_timing(100.0, 400, EasingCurve::Linear).start(0.0, 0.0, FULL), &mapped);
    assert!(plan.tracks[0].keyframes.len() >= TIMING_STOPS);
    // An unmapped linear ramp still needs two keyframes only.
    let plan = compile_waapi_track(&with_timing(100.0, 400, EasingCurve::Linear).start(0.0, 0.0, FULL), &ValueChain::default());
    assert_eq!(plan.tracks[0].keyframes.len(), 2);
}

#[test]
fn alternating_repeats_negate_presented_velocities() {
    let velocity = ValueChain::default().then(ChainOp::Velocity);
    for repeat in [Repeat::Finite(3), Repeat::Finite(4), Repeat::Infinite] {
        let active = with_repeat(with_timing(100.0, 500, EasingCurve::Linear), repeat, true).start(0.0, 0.0, FULL);
        let plan = compile_waapi_track(&active, &velocity);
        // The sign flips at every iteration boundary (jumps skipped).
        assert_chain_tracks_native(&active, &velocity, 2.3, 0.5, &[0.5, 1.0, 1.5, 2.0]);
        let track = plan.tracks.first().unwrap();
        assert_eq!((track.direction, track.duration_ms), (WaapiDirection::Normal, 1000.0), "{repeat:?}");
        let mid_reverse = play(&plan, 750.0);
        assert!((mid_reverse + 200.0).abs() < 0.5, "{repeat:?}: backwards at -200 px/s, got {mid_reverse}");
    }
    // A finite odd count plays its last forward iteration as its own track and rests forwards.
    let active = with_repeat(with_timing(100.0, 500, EasingCurve::Linear), Repeat::Finite(3), true).start(0.0, 0.0, FULL);
    let plan = compile_waapi_track(&active, &velocity);
    let [cycles, last] = &plan.tracks[..] else { panic!("two tracks: {plan:?}") };
    assert_eq!((cycles.iterations, last.iterations, last.delay_ms, last.duration_ms), (1.0, 1.0, 1000.0, 500.0));
    for t_ms in [1499.0, 1500.0, 3000.0] {
        assert!((play(&plan, t_ms) - 200.0).abs() < 0.5, "{t_ms} ms: {}", play(&plan, t_ms));
    }
    let once = with_repeat(with_timing(100.0, 500, EasingCurve::Linear), Repeat::Finite(1), true).start(0.0, 0.0, FULL);
    assert_eq!(compile_waapi_track(&once, &velocity).tracks.len(), 1, "no empty cycle track");
    // Position chains still use `alternate` (the browser plays keyframes backwards exactly).
    let plan = compile_waapi_track(&active, &ValueChain::default());
    assert_eq!(plan.tracks.last().unwrap().direction, WaapiDirection::Alternate);
}

#[test]
fn nested_reversed_repeats_jump_velocity_at_the_turn() {
    // An alternating repeat inside a sequence is unrolled: the turn keeps both velocities as
    // same-offset keyframes instead of ramping between them.
    let velocity = ValueChain::default().then(ChainOp::Velocity);
    let anim = with_repeat(
        with_sequence([
            with_repeat(with_timing(100.0, 500, EasingCurve::Linear), Repeat::Finite(2), true),
            with_timing(0.0, 10, EasingCurve::Linear),
        ]),
        Repeat::Finite(2),
        false,
    );
    let active = anim.start(0.0, 0.0, FULL);
    let plan = compile_waapi_track(&active, &velocity);
    let frames = &plan.tracks.last().unwrap().keyframes;
    let turn = frames.windows(2).any(|w| w[0].offset == w[1].offset && w[0].value != w[1].value);
    assert!(turn, "a same-offset velocity jump: {frames:?}");
    assert_chain_tracks_native(&active, &velocity, 1.0, 0.5, &[0.5, 1.0]);
}

#[test]
fn non_finite_spring_targets_compile_onto_the_sanitized_curve() {
    // The player settles a NaN-target spring on 0; the compiled stops must follow that curve.
    let anim = with_spring(f32::NAN, SpringSpec::bouncy()).with_velocity(120.0);
    let plan = assert_tracks_native(anim, (80.0, 0.0), 3.0, 3.0);
    assert!(plan.tracks[0].keyframes.iter().all(|k| scalar(k.value).is_finite()));
    assert_eq!(plan.end, Some(WaapiValue::Scalar(0.0)));
}

#[test]
fn unbound_timeout_delay_ms_scales_and_clamps_safely() {
    assert_eq!(unbound_timeout_delay_ms(500.0, 0.0, 1.0), Some(500));
    assert_eq!(unbound_timeout_delay_ms(500.0, 100.0, 1.0), Some(400));
    assert_eq!(unbound_timeout_delay_ms(f64::INFINITY, 0.0, 1.0), None);
    assert_eq!(unbound_timeout_delay_ms(f64::NAN, 0.0, 1.0), None);
    assert_eq!(unbound_timeout_delay_ms(-10.0, 0.0, 1.0), None);
    assert_eq!(unbound_timeout_delay_ms(500.0, 500.0, 1.0), Some(0));
    assert_eq!(unbound_timeout_delay_ms(500.0, 750.0, 0.25), Some(0));
    assert_eq!(unbound_timeout_delay_ms(500.0, 100.0, 0.25), Some(1600));
    assert_eq!(unbound_timeout_delay_ms(500.0, 100.0, 2.0), Some(200));
    assert_eq!(unbound_timeout_delay_ms(100.0, 0.0, 0.0), Some(1_000_000));
    assert_eq!(unbound_timeout_delay_ms(100.0, 0.0, -2.0), Some(1_000_000));
    assert_eq!(unbound_timeout_delay_ms(1e15, 0.0, 0.0), Some(i32::MAX));
}
