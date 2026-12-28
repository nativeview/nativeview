//! Animation algebra and range-mapping unit tests.

use nativeview_abi::ColorRgba;
use nativeview_physics::{DecaySpec, DecayState, EasingCurve, SpringSpec, SpringState};

use super::*;
use crate::spring::MotionPreference;

const FULL: MotionPreference = MotionPreference::Full;
const REDUCE: MotionPreference = MotionPreference::Reduce;

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps * (1.0 + b.abs())
}

/// Steps `anim` at 120 Hz to completion, asserting step/eval parity at every frame.
fn play_120hz(mut active: ActiveAnimation) -> ActiveAnimation {
    let reference = active;
    for _ in 0..20_000 {
        let done = active.step(1.0 / 120.0, if reference.is_reduced() { REDUCE } else { FULL });
        let (v, vel) = reference.eval_at(active.elapsed_s());
        assert_eq!((active.value(), active.velocity()), (v, vel), "step must equal eval_at");
        if done {
            return active;
        }
    }
    panic!("animation did not finish");
}

#[test]
fn spring_matches_closed_form_and_inherits_or_overrides_velocity() {
    let spec = SpringSpec::bouncy();
    let active = with_spring(100.0, spec).start(0.0, 250.0, FULL);
    let state = SpringState::with_velocity(0.0, 250.0, 100.0);
    for t in [0.0, 0.016, 0.1, 0.33, 0.8] {
        assert_eq!(active.eval_at(t), state.eval_at(&spec, t), "t = {t}");
    }
    assert_eq!(active.duration_s(), state.settle_duration_s(&spec));
    assert_eq!(active.eval_at(active.duration_s()), (100.0, 0.0));
    assert_eq!(play_120hz(active).value(), 100.0);

    let launched = with_spring(100.0, spec).with_velocity(-900.0).start(0.0, 250.0, FULL);
    assert_eq!(launched.velocity(), -900.0, "explicit velocity wins over the inherited one");
    assert!(launched.eval_at(0.03).0 < 0.0, "launched backwards first");
}

#[test]
fn timing_interpolates_along_easing_with_velocity() {
    let linear = with_timing(200.0, 400, EasingCurve::Linear).start(100.0, 0.0, FULL);
    assert_eq!(linear.duration_s(), 0.4);
    assert_eq!(linear.eval_at(0.2).0, 150.0);
    assert!(approx(linear.eval_at(0.2).1, 250.0, 1e-3), "{}", linear.eval_at(0.2).1);
    // The end state keeps the final slope so a following sequence step inherits it.
    assert_eq!(linear.eval_at(0.4).0, 200.0);
    assert!(approx(linear.eval_at(9.0).1, 250.0, 1e-3));

    let eased = with_timing(1.0, 300, EasingCurve::EaseInOut).start(0.0, 0.0, FULL);
    assert!(eased.eval_at(0.03).0 < 0.1 && eased.eval_at(0.27).0 > 0.9);
    assert!(eased.eval_at(0.15).1 > eased.eval_at(0.01).1, "ease-in-out is fastest mid-way");

    let instant = with_timing(5.0, 0, EasingCurve::Ease).start(1.0, 0.0, FULL);
    assert!(instant.is_finished());
    assert_eq!(instant.value(), 5.0);
}

#[test]
fn decay_matches_closed_form_and_clamps_at_exact_hit_time() {
    let spec = DecaySpec::apple();
    let free = with_decay(spec, 1500.0).start(10.0, 0.0, FULL);
    let state = DecayState::new(10.0, 1500.0);
    for t in [0.0, 0.05, 0.4, 1.2] {
        assert_eq!(free.eval_at(t), state.eval_at(&spec, t));
    }
    assert!(approx(free.final_value().unwrap(), 10.0 + spec.projected_distance(1500.0), 1e-4));

    let clamped = with_decay(spec, 3000.0).clamp(-300.0, 300.0).start(0.0, 0.0, FULL);
    let (t_hit, rest) = DecayState::new(0.0, 3000.0).clamped_settle(&spec, -300.0, 300.0);
    assert_eq!((clamped.duration_s(), clamped.final_value()), (t_hit, Some(300.0)));
    assert!(clamped.eval_at(t_hit * 0.99).0 < 300.0);
    assert_eq!(clamped.eval_at(t_hit), (rest, 0.0));
    assert_eq!(play_120hz(clamped).value(), 300.0);

    let explicit = with_decay(spec, 500.0).with_velocity(-500.0).start(0.0, 0.0, FULL);
    assert!(explicit.final_value().unwrap() < 0.0);
}

#[test]
fn delay_holds_then_starts_inner_at_rest() {
    let anim = with_delay(100, with_spring(50.0, SpringSpec::snappy())).start(0.0, 400.0, FULL);
    let spring = with_spring(50.0, SpringSpec::snappy()).start(0.0, 0.0, FULL);
    assert_eq!(anim.eval_at(0.05), (0.0, 0.0));
    assert_eq!(anim.eval_at(0.099), (0.0, 0.0));
    assert!(approx(anim.duration_s(), 0.1 + spring.duration_s(), 1e-6));
    let (v, vel) = anim.eval_at(0.1 + 0.05);
    let (sv, svel) = spring.eval_at(0.05);
    assert!(approx(v, sv, 1e-4) && approx(vel, svel, 1e-3), "{v} {sv}");

    let passthrough = with_delay(0, with_spring(50.0, SpringSpec::snappy())).start(0.0, 400.0, FULL);
    assert_eq!(passthrough.velocity(), 400.0, "a zero delay keeps the inherited velocity");
}

#[test]
fn sequence_chains_value_and_velocity_across_boundaries() {
    let spec = SpringSpec::snappy();
    let seq = with_sequence([
        with_timing(100.0, 200, EasingCurve::Linear),
        with_spring(0.0, spec),
        with_timing(-20.0, 100, EasingCurve::EaseOut),
    ]);
    assert_eq!(seq.nodes().len(), 5, "3 leaves + 2 seams");
    let active = seq.start(0.0, 0.0, FULL);
    let AnimationNode::Then { first, .. } = seq.nodes()[usize::from(seq.root())] else {
        panic!("root is a seam");
    };
    let AnimationNode::Then { second: spring_idx, .. } = seq.nodes()[usize::from(first)] else {
        panic!("left-nested sequence");
    };
    let spring_span = active.span(spring_idx);
    assert_eq!(spring_span.start, 100.0, "spring starts where the timing ended");
    assert!(approx(spring_span.start_velocity, 500.0, 1e-3), "linear timing hands over its velocity");

    let spring_d = spring_span.duration_s;
    assert!(approx(active.duration_s(), 0.2 + spring_d + 0.1, 1e-6));
    let just_before = active.eval_at(0.2 - 1e-4).0;
    let just_after = active.eval_at(0.2 + 1e-4).0;
    assert!((just_before - just_after).abs() < 0.2, "continuous seam: {just_before} vs {just_after}");
    assert_eq!(active.eval_at(0.2 + spring_d).0, 0.0, "the last step starts where the spring rested");
    assert_eq!(play_120hz(active).value(), -20.0);

    let empty = with_sequence(std::iter::empty()).start(7.0, 3.0, FULL);
    assert!(empty.is_finished());
    assert_eq!((empty.value(), empty.velocity()), (7.0, 3.0));
}

#[test]
fn repeat_replays_and_alternates() {
    let body = with_timing(100.0, 100, EasingCurve::Linear);
    let forward = with_repeat(body, Repeat::Finite(3), false).start(0.0, 0.0, FULL);
    assert!(approx(forward.duration_s(), 0.3, 1e-6));
    assert!(approx(forward.eval_at(0.125).0, 25.0, 1e-3), "{}", forward.eval_at(0.125).0);
    assert!(approx(forward.eval_at(0.275).0, 75.0, 1e-3));
    assert_eq!(forward.final_value(), Some(100.0));

    let alternate = with_repeat(body, Repeat::Finite(2), true).start(0.0, 0.0, FULL);
    let (v, vel) = alternate.eval_at(0.125);
    assert!(approx(v, 75.0, 1e-3) && vel < 0.0, "second iteration runs backwards: {v} {vel}");
    assert_eq!(alternate.final_value(), Some(0.0), "an even alternate count returns to the start");
    assert_eq!(play_120hz(alternate).value(), 0.0);

    let odd = with_repeat(body, Repeat::Finite(3), true).start(0.0, 0.0, FULL);
    assert_eq!(odd.final_value(), Some(100.0));

    let mut infinite = with_repeat(body, Repeat::Infinite, true).start(0.0, 0.0, FULL);
    assert_eq!(infinite.duration_s(), f32::INFINITY);
    assert_eq!(infinite.final_value(), None);
    for _ in 0..1200 {
        assert!(!infinite.step(1.0 / 120.0, FULL));
    }
    assert!((0.0..=100.0).contains(&infinite.value()));
    assert!(approx(infinite.eval_at(1000.05).0, 50.0, 1e-2), "10000 iterations in: {}", infinite.eval_at(1000.05).0);

    let none = with_repeat(body, Repeat::Finite(0), false).start(4.0, 0.0, FULL);
    assert!(none.is_finished());
    assert_eq!(none.value(), 4.0);

    let spring_loop = with_repeat(with_spring(1.0, SpringSpec::bouncy()), Repeat::Finite(2), false)
        .start(0.0, 0.0, FULL);
    let d = spring_loop.span(0).duration_s;
    assert!(approx(spring_loop.eval_at(d + 0.01).0, spring_loop.eval_at(0.01).0, 1e-4), "each iteration restarts");
}

#[test]
fn clamp_bounds_spring_overshoot() {
    let spec = SpringSpec::bouncy();
    let raw = with_spring(100.0, spec).start(0.0, 0.0, FULL);
    let peak = (1..200).map(|i| raw.eval_at(i as f32 / 200.0).0).fold(f32::MIN, f32::max);
    assert!(peak > 100.0, "bouncy spring overshoots ({peak})");

    for clamped in [with_clamp(0.0, 100.0, with_spring(100.0, spec)), with_spring(100.0, spec).clamp(100.0, 0.0)] {
        let active = clamped.start(0.0, 0.0, FULL);
        for i in 0..200 {
            let (v, vel) = active.eval_at(i as f32 / 200.0);
            assert!((0.0..=100.0).contains(&v));
            if v == 100.0 && raw.eval_at(i as f32 / 200.0).0 > 100.0 {
                assert_eq!(vel, 0.0, "held at the bound");
            }
        }
        assert_eq!(play_120hz(active).value(), 100.0);
    }
}

#[test]
fn reduced_motion_completes_instant_animations_immediately() {
    let anim = with_sequence([
        with_timing(10.0, 300, EasingCurve::Ease),
        with_delay(200, with_spring(40.0, SpringSpec::gentle())),
        with_repeat(with_timing(0.0, 100, EasingCurve::Linear), Repeat::Infinite, true),
    ]);
    let reduced = anim.start(0.0, 0.0, REDUCE);
    assert!(reduced.is_finished(), "every node is instant");
    assert_eq!(reduced.value(), 0.0, "lands on the final state");

    let opted_out = with_timing(10.0, 300, EasingCurve::Linear).reduced_motion_instant(false).start(0.0, 0.0, REDUCE);
    assert_eq!(opted_out.duration_s(), 0.3);

    let mut flipping = with_timing(10.0, 300, EasingCurve::Linear).start(0.0, 0.0, FULL);
    assert!(!flipping.step(0.1, FULL));
    assert!(flipping.step(1.0 / 120.0, REDUCE), "switching to reduced motion finishes it");
    assert_eq!(flipping.value(), 10.0);
}

#[test]
fn composition_beyond_capacity_keeps_what_fits() {
    let leaf = with_timing(1.0, 10, EasingCurve::Linear);
    let fits = with_sequence([leaf; 8]);
    assert_eq!(fits.nodes().len(), 15);
    let result = std::panic::catch_unwind(|| with_sequence([leaf; 9]));
    if cfg!(debug_assertions) {
        assert!(result.is_err(), "debug builds assert on overflow");
    } else {
        assert_eq!(result.expect("release keeps the prefix").nodes().len(), 15);
    }
}

#[test]
fn deep_composition_steps_equal_eval_at() {
    let anim = with_sequence([
        with_delay(40, with_timing(30.0, 90, EasingCurve::EaseOut)),
        with_repeat(with_clamp(-10.0, 45.0, with_spring(60.0, SpringSpec::bouncy())), Repeat::Finite(2), true),
        with_decay(DecaySpec::android(), 900.0).clamp(-500.0, 120.0),
    ]);
    let done = play_120hz(anim.start(5.0, 0.0, FULL));
    assert_eq!(Some(done.value()), done.final_value());
}

#[test]
fn non_finite_inputs_are_sanitized() {
    let active = with_spring(f32::NAN, SpringSpec::snappy()).start(f32::INFINITY, f32::NAN, FULL);
    assert!(active.value().is_finite() && active.velocity().is_finite());
    assert!(play_120hz(active).value().is_finite());
    assert_eq!(with_timing(f32::NAN, 100, EasingCurve::Linear).start(3.0, 0.0, FULL).final_value(), Some(3.0));
    let active = with_timing(1.0, 100, EasingCurve::Linear).start(0.0, 0.0, FULL);
    assert_eq!(active.eval_at(f32::NAN), active.eval_at(0.0));
    assert_eq!(active.eval_at(-5.0), active.eval_at(0.0));
}

#[test]
fn interpolate_covers_every_extrapolation() {
    let input = [0.0, 100.0, 200.0];
    let output = [0.0, 1.0, 0.5];
    assert_eq!(interpolate(50.0, &input, &output, Extrapolation::Clamp), 0.5);
    assert_eq!(interpolate(150.0, &input, &output, Extrapolation::Clamp), 0.75);
    assert_eq!(interpolate(100.0, &input, &output, Extrapolation::Clamp), 1.0);
    assert_eq!(interpolate(-50.0, &input, &output, Extrapolation::Clamp), 0.0);
    assert_eq!(interpolate(300.0, &input, &output, Extrapolation::Clamp), 0.5);
    assert_eq!(interpolate(-50.0, &input, &output, Extrapolation::Extend), -0.5);
    assert_eq!(interpolate(300.0, &input, &output, Extrapolation::Extend), 0.0);
    assert_eq!(interpolate(-50.0, &input, &output, Extrapolation::Identity), -50.0);
    assert_eq!(interpolate(300.0, &input, &output, Extrapolation::Identity), 300.0);
    assert_eq!(interpolate(150.0, &input, &output, Extrapolation::Identity), 0.75, "identity only outside");

    assert_eq!(interpolate(5.0, &[], &[], Extrapolation::Clamp), 5.0);
    assert_eq!(interpolate(5.0, &[1.0], &[9.0], Extrapolation::Extend), 9.0);
    assert_eq!(interpolate(f32::NAN, &input, &output, Extrapolation::Clamp), 0.0);
    assert_eq!(interpolate(150.0, &input, &output[..2], Extrapolation::Clamp), 1.0, "extra input ignored");
    // A zero-width segment is a step.
    let step_in = [0.0, 1.0, 1.0, 2.0];
    let step_out = [0.0, 1.0, 5.0, 6.0];
    assert_eq!(interpolate(0.999, &step_in, &step_out, Extrapolation::Clamp), 0.999);
    assert_eq!(interpolate(1.0, &step_in, &step_out, Extrapolation::Clamp), 5.0);
    assert_eq!(interpolate(1.5, &step_in, &step_out, Extrapolation::Clamp), 5.5);

    let lut = InterpolateLut::new(&input, &output, Extrapolation::Extend);
    assert_eq!(lut.eval(-50.0), -0.5);
    let mapping = ScalarMapping::Interpolate(lut);
    assert!(approx(mapping.velocity(50.0, 200.0), 2.0, 1e-3));
    assert_eq!(ScalarMapping::Affine { scale: 2.0, offset: 1.0 }.velocity(3.0, 10.0), 20.0);
}

#[test]
fn interpolate_color_blends_premultiplied_across_modes() {
    let red = ColorRgba::rgb(255, 0, 0);
    let blue = ColorRgba::rgb(0, 0, 255);
    let clear_green = ColorRgba::rgba(0, 255, 0, 0);
    let input = [0.0, 1.0];
    assert_eq!(interpolate_color(0.5, &input, &[red, blue], Extrapolation::Clamp), ColorRgba::rgb(128, 0, 128));
    assert_eq!(interpolate_color(0.0, &input, &[red, blue], Extrapolation::Clamp), red);
    assert_eq!(interpolate_color(1.0, &input, &[red, blue], Extrapolation::Clamp), blue);
    assert_eq!(interpolate_color(-3.0, &input, &[red, blue], Extrapolation::Clamp), red);
    assert_eq!(interpolate_color(4.0, &input, &[red, blue], Extrapolation::Identity), blue);
    assert_eq!(interpolate_color(2.0, &input, &[red, blue], Extrapolation::Extend), ColorRgba::rgb(0, 0, 255));
    let half = ColorRgba::rgb(128, 128, 128);
    let white = ColorRgba::WHITE;
    assert_eq!(interpolate_color(2.0, &input, &[half, white], Extrapolation::Extend), white, "channels clamp");
    // Fading to a transparent color keeps the visible hue (no dark fringe).
    let fade = interpolate_color(0.5, &input, &[red, clear_green], Extrapolation::Clamp);
    assert_eq!(fade, ColorRgba::rgba(255, 0, 0, 128));
    assert_eq!(interpolate_color(0.5, &[], &[], Extrapolation::Clamp), ColorRgba::TRANSPARENT);

    let lut = ColorLut::new(&[-150.0, 0.0, 150.0], &[red, white, blue], Extrapolation::Clamp);
    assert_eq!(ColorMapping::Interpolate(lut).eval(-150.0), red);
    assert_eq!(lut.eval(75.0), ColorRgba::rgb(128, 128, 255));
}

#[test]
fn moving_followers_defer_settle_work_until_a_target_survives_a_frame() {
    let mut a = MotionValueArena::new();
    let (src, generation) = a.create(0.0);
    let spec = SpringSpec::snappy();
    let (f, _) = a.derive(ValueKind::Spring { source: src.0, spec }, generation);
    for i in 1..=100 {
        let state = SpringState::with_velocity(a.value(f), a.velocity(f), i as f32);
        a.set(src, i as f32, Some(i * 8));
        a.tick(0.008);
        let anim = a.animation(f).unwrap();
        assert!(anim.pending_settle());
        assert_eq!(anim.duration_s(), state.settle_duration_s(&spec));
        assert_eq!((a.value(f), a.velocity(f)), state.eval_at(&spec, 0.008));
    }
    a.tick(0.008);
    assert!(!a.animation(f).unwrap().pending_settle());
    a.set_preference(REDUCE);
    assert_eq!((a.value(f), a.velocity(f)), (100.0, 0.0));
}

#[test]
fn the_last_surface_releases_its_arena_and_stale_handles_stay_inert() {
    let arena = MotionValues::new();
    let x = arena.create(9.0);
    let probe = std::sync::Arc::new(());
    let captured = probe.clone();
    x.animate_with_on_complete(with_spring(1.0, SpringSpec::snappy()), move |_| drop(captured));
    let first = MotionValueTickHook::new(arena);
    let last = MotionValueTickHook::new(arena);
    drop(first);
    assert!(x.is_live());
    drop(last);
    assert_eq!(std::sync::Arc::strong_count(&probe), 1);
    assert!(!x.is_live());
    let next = MotionValues::new();
    let y = next.create(15.0);
    x.set(11.0);
    assert_eq!((x.get(), y.get()), (0.0, 15.0));
    next.close();
    assert!(!y.is_live());
    let global = MotionValues::global();
    let z = global.create(24.0);
    drop(MotionValueTickHook::new(global));
    assert_eq!(z.get(), 24.0);
    z.dispose();
}

#[test]
fn non_finite_follower_targets_are_sanitized_before_the_first_sample() {
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut a = ActiveAnimation::follower(invalid, SpringSpec::snappy(), 5.0, -3.0, FULL);
        assert_eq!(a.final_value(), Some(0.0));
        a.step(0.005, FULL);
        assert!(a.value().is_finite() && a.velocity().is_finite());
        assert!(a.step(10.0, FULL));
        assert_eq!((a.value(), a.velocity()), (0.0, 0.0));
    }
}
