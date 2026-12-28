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

#[test]
fn steps_hold_until_the_jump_for_all_css_positions() {
    use nativeview_physics::StepPosition::*;
    for pos in [JumpStart, JumpEnd, JumpNone, JumpBoth] {
        let active = with_timing(10.0, 1000, EasingCurve::steps(7, pos)).start(-2.0, 0.0, FULL);
        let plan = compile_waapi_track(&active, &ValueChain::default());
        for i in 0..7 {
            for p in [0.0001, 0.5, 0.9999] {
                let t = (i as f32 + p) / 7.0;
                assert_eq!(play(&plan, f64::from(t) * 1000.0), active.eval_at(t).0);
            }
        }
        assert_eq!(play(&plan, 1000.0), 10.0);
    }
}

#[test]
fn eased_crossings_preserve_subframe_peaks_even_on_reverse_runs() {
    let curve = ScalarMapping::interpolate(&[0.342, 0.343, 0.344], &[0.0, 1.0, 0.0], Extrapolation::Clamp);
    let chain = ValueChain::default().then(ChainOp::Scalar(curve));
    for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
        let active = with_timing(to, 1000, EasingCurve::EaseInOut).start(from, 0.0, FULL);
        let plan = compile_waapi_track(&active, &chain);
        let frames = &plan.tracks[0].keyframes;
        assert!(frames.iter().any(|k| scalar(k.value) > 0.999));
        assert_chain_tracks_native(&active, &chain, 1.0, 0.002, &[]);
    }
}

#[test]
fn retain_bound_nodes_prunes_removed_and_reset_bindings_cleanly() {
    use nativeview_motion::{MotionChannel, MotionValues};
    use nativeview_store::NodeId;
    let values = MotionValues::new();
    let a = NodeId::new(1, 0);
    let b = NodeId::new(2, 0);
    let x = values.create(10.0);
    let y = values.create(20.0);
    values.bind(a, MotionChannel::TranslateX, x);
    values.bind(b, MotionChannel::TranslateY, y);
    values.with_arena(|arena| arena.retain_bound_nodes(|n| n != a));
    assert!(values.with_arena_ref(|arena| arena.bindings_of(a).is_empty()));
    assert_eq!(values.with_arena_ref(|arena| arena.bindings_of(b).len()), 1);
    values.with_arena(|arena| arena.retain_bound_nodes(|_| false));
    assert!(values.with_arena_ref(|arena| arena.bindings().is_empty()));
    values.close();
}

#[test]
fn retain_bound_nodes_notifies_observer_with_active_animation_for_unbound_timer_handoff() {
    use std::sync::{Arc, Mutex};
    use nativeview_motion::value::{MotionChannel, MotionValueArena, MotionValueId, MotionValueObserver};
    use nativeview_motion::MotionValues;
    use nativeview_store::NodeId;

    type ReleaseEvent = (NodeId, MotionChannel, bool, bool);
    struct Probe(Arc<Mutex<Vec<ReleaseEvent>>>);
    impl MotionValueObserver for Probe {
        fn trajectory_changed(&mut self, _arena: &MotionValueArena, _id: MotionValueId) {}
        fn binding_changed(&mut self, arena: &MotionValueArena, node: NodeId, ch: MotionChannel, bound: bool) {
            let active = arena.ids().into_iter().any(|id| arena.animation(id).is_some_and(|a| !a.is_finished()));
            self.0.lock().unwrap().push((node, ch, bound, active));
        }
    }

    let log = Arc::new(Mutex::new(Vec::new()));
    let values = MotionValues::new();
    values.with_arena(|a| a.set_observer(Box::new(Probe(Arc::clone(&log)))));
    let node = NodeId::new(7, 0);
    let mv = values.create(0.0);
    values.bind(node, MotionChannel::TranslateX, mv);
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done_c = Arc::clone(&done);
    mv.animate_with_on_complete(with_timing(100.0, 200, EasingCurve::Linear), move |ok| {
        if ok { done_c.store(true, std::sync::atomic::Ordering::SeqCst); }
    });
    log.lock().unwrap().clear();
    // Removing the last bound node releases the binding while the finite animation is still active.
    values.with_arena(|a| a.retain_bound_nodes(|n| n != node));
    let events = log.lock().unwrap().clone();
    assert_eq!(events, vec![(node, MotionChannel::TranslateX, false, true)]);
    // Completing the animation afterwards still fires on_complete(true).
    values.with_arena(|a| {
        let id = a.ids().next().unwrap();
        let serial = a.animation_serial(id);
        a.finish_presented(id, serial);
    });
    assert!(done.load(std::sync::atomic::Ordering::SeqCst));
    values.close();
}
