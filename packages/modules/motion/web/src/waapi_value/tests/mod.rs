//! WAAPI compiler tests: every modifier compiles to keyframes that, played the way a browser
//! plays them (linear between keyframes, `delay` / `iterations` / `alternate`, later tracks on
//! top), follow the native trajectory; derived chains map every keyframe; `currentTime`
//! interruption recovers the native state; the clocked arena honors the presentation clock.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_motion::value::{
    with_clamp, with_decay, with_delay, with_repeat, with_sequence, with_spring, with_timing,
    ActiveAnimation, ColorMapping, Extrapolation, MotionAnimation, MotionChannel, MotionValueArena,
    MotionValueId, MotionValueObserver, Repeat, ScalarMapping,
};
use nativeview_motion::{DecaySpec, EasingCurve, MotionPreference, MotionValues, SpringSpec};

use super::*;

mod follower_merge;
mod params;
mod regressions;

const FULL: MotionPreference = MotionPreference::Full;

fn scalar(v: WaapiValue) -> f32 {
    match v {
        WaapiValue::Scalar(s) => s,
        WaapiValue::Color(_) => panic!("scalar expected"),
    }
}

/// Plays `plan` at `t_ms` the way WAAPI does (linear keyframes, delay, iterations, alternate,
/// forwards fill, later tracks composited on top).
fn play(plan: &WaapiAnimationPlan, t_ms: f64) -> f32 {
    let mut value = None;
    for track in &plan.tracks {
        let local = t_ms - track.delay_ms;
        if local < 0.0 {
            continue;
        }
        let active = track.duration_ms * track.iterations;
        let (iteration, progress) = if local >= active {
            // WAAPI ends a fractional iteration count part-way through its last iteration.
            let last = (track.iterations.ceil() - 1.0).max(0.0);
            (last, track.iterations - last)
        } else {
            let it = (local / track.duration_ms).floor();
            (it, (local - it * track.duration_ms) / track.duration_ms)
        };
        let p = if track.direction == WaapiDirection::Alternate && iteration % 2.0 == 1.0 { 1.0 - progress } else { progress };
        let kf = &track.keyframes;
        let i = kf.iter().rposition(|k| k.offset <= p).unwrap_or(0);
        let v = if i + 1 < kf.len() && kf[i + 1].offset > kf[i].offset {
            let f = ((p - kf[i].offset) / (kf[i + 1].offset - kf[i].offset)) as f32;
            scalar(kf[i].value) + (scalar(kf[i + 1].value) - scalar(kf[i].value)) * f
        } else {
            scalar(kf[i].value)
        };
        value = Some(v);
    }
    value.unwrap_or_else(|| scalar(plan.end.expect("finished plan")))
}

/// Asserts the browser-played plan stays within `tolerance` of the native trajectory.
fn assert_tracks_native(anim: MotionAnimation, start: (f32, f32), horizon_s: f32, tolerance: f32) -> WaapiAnimationPlan {
    let active = anim.start(start.0, start.1, FULL);
    let plan = compile_waapi_track(&active, &ValueChain::default());
    for track in &plan.tracks {
        assert!(track.keyframes.len() >= 2);
        assert_eq!(track.keyframes.first().unwrap().offset, 0.0);
        assert_eq!(track.keyframes.last().unwrap().offset, 1.0);
        assert!(track.keyframes.windows(2).all(|w| w[0].offset <= w[1].offset), "offsets non-decreasing");
        assert_eq!(track.fill, WaapiFill::Forwards);
    }
    let steps = 2000;
    for i in 0..=steps {
        let t = horizon_s * i as f32 / steps as f32;
        let native = active.eval_at(t).0;
        let web = play(&plan, f64::from(t) * 1000.0);
        assert!((native - web).abs() <= tolerance, "t = {t}: native {native} vs WAAPI {web}");
    }
    plan
}

#[test]
fn spring_compiles_onto_its_closed_form_curve() {
    let anim = with_spring(300.0, SpringSpec::bouncy()).with_velocity(-400.0);
    let plan = assert_tracks_native(anim, (0.0, 0.0), 3.0, 3.0);
    assert_eq!(plan.tracks.len(), 1);
    let active = anim.start(0.0, 0.0, FULL);
    let track = &plan.tracks[0];
    assert_eq!(track.duration_ms, f64::from(active.duration_s()) * 1000.0);
    for kf in &track.keyframes[..track.keyframes.len() - 1] {
        let t = (kf.offset * track.duration_ms / 1000.0) as f32;
        assert!((scalar(kf.value) - active.eval_at(t).0).abs() < 1e-2, "every stop lies on the curve");
    }
    assert_eq!(plan.end, Some(WaapiValue::Scalar(300.0)));
}

#[test]
fn timing_and_decay_compile_exactly() {
    let linear = assert_tracks_native(with_timing(100.0, 400, EasingCurve::Linear), (0.0, 0.0), 0.6, 1e-3);
    assert_eq!(linear.tracks[0].keyframes.len(), 2, "linear timing needs two keyframes");
    assert_tracks_native(with_timing(100.0, 400, EasingCurve::EaseInOut), (0.0, 0.0), 0.6, 0.6);
    let decay = assert_tracks_native(with_decay(DecaySpec::apple(), 2500.0).clamp(-300.0, 300.0), (0.0, 0.0), 2.0, 2.0);
    assert_eq!(decay.end, Some(WaapiValue::Scalar(300.0)));
    let free = assert_tracks_native(with_decay(DecaySpec::android(), -1800.0), (50.0, 0.0), 3.0, 2.0);
    assert!(scalar(free.end.unwrap()) < 0.0);
}

#[test]
fn delay_sequence_and_clamp_compile_into_one_track() {
    let anim = with_sequence([
        with_delay(150, with_timing(40.0, 200, EasingCurve::Linear)),
        with_clamp(-10.0, 45.0, with_spring(80.0, SpringSpec::bouncy())),
        with_timing(0.0, 120, EasingCurve::EaseOut),
    ]);
    let plan = assert_tracks_native(anim, (5.0, 0.0), 3.0, 1.5);
    assert_eq!(plan.tracks.len(), 1);
    let track = &plan.tracks[0];
    assert!(track.keyframes.iter().all(|k| scalar(k.value) <= 45.0 + 1e-3), "clamp applies to keyframes");
    // The delay holds the start value.
    assert_eq!(play(&plan, 100.0), 5.0);
    assert_eq!(plan.end, Some(WaapiValue::Scalar(0.0)));
}

#[test]
fn repeats_become_iterated_tracks() {
    let body = with_timing(100.0, 250, EasingCurve::Linear);
    let infinite = assert_tracks_native(with_repeat(body, Repeat::Infinite, true), (0.0, 0.0), 4.0, 1e-3);
    assert_eq!(infinite.tracks.len(), 1);
    let track = &infinite.tracks[0];
    assert_eq!((track.iterations, track.direction), (f64::INFINITY, WaapiDirection::Alternate));
    assert_eq!((infinite.end, infinite.total_ms), (None, f64::INFINITY));

    // A prefix and a repeat: two tracks, the repeat taking over at its delay.
    let chained = with_sequence([
        with_spring(50.0, SpringSpec::snappy()),
        with_repeat(with_timing(-50.0, 200, EasingCurve::Linear), Repeat::Finite(3), false),
        with_timing(10.0, 100, EasingCurve::Linear),
    ]);
    let plan = assert_tracks_native(chained, (0.0, 0.0), 2.5, 0.6);
    assert_eq!(plan.tracks.len(), 3);
    let spring_ms = plan.tracks[0].duration_ms;
    assert_eq!(plan.tracks[1].delay_ms, spring_ms);
    assert_eq!((plan.tracks[1].iterations, plan.tracks[1].direction), (3.0, WaapiDirection::Normal));
    assert!((plan.tracks[2].delay_ms - (spring_ms + 600.0)).abs() < 1e-3);

    // A repeat inside a repeat body is unrolled into the body.
    let nested = with_repeat(with_repeat(body, Repeat::Finite(2), true), Repeat::Infinite, false);
    let plan = assert_tracks_native(nested, (0.0, 0.0), 3.0, 1e-3);
    assert_eq!(plan.tracks.len(), 1);
    assert!((plan.tracks[0].duration_ms - 500.0).abs() < 1e-3);

    // Larger nested repeats still unroll exactly within the keyframe budget.
    let wide = with_repeat(with_repeat(with_spring(1.0, SpringSpec::bouncy()), Repeat::Finite(20), true), Repeat::Finite(2), false);
    assert_tracks_native(wide, (0.0, 0.0), 6.0, 0.05);
    // Past the budget, the nested repeat is sampled uniformly: it keeps its range and end state.
    let huge = with_repeat(with_repeat(with_timing(1.0, 20, EasingCurve::EaseInOut), Repeat::Finite(3000), false), Repeat::Finite(2), false);
    let active = huge.start(0.0, 0.0, FULL);
    let plan = compile_waapi_track(&active, &ValueChain::default());
    assert_eq!(plan.tracks[0].keyframes.len(), FALLBACK_STOPS);
    assert!(plan.tracks[0].keyframes.iter().all(|k| (0.0..=1.0).contains(&scalar(k.value))));
    assert_eq!(plan.end, Some(WaapiValue::Scalar(1.0)));

    let zero = compile_waapi_track(&with_repeat(body, Repeat::Finite(0), false).start(7.0, 0.0, FULL), &ValueChain::default());
    assert!(zero.tracks.is_empty());
    assert_eq!(zero.end, Some(WaapiValue::Scalar(7.0)));
}

#[test]
fn reduced_motion_compiles_to_the_end_state() {
    let anim = with_sequence([with_timing(10.0, 300, EasingCurve::Ease), with_spring(40.0, SpringSpec::gentle())]);
    let plan = compile_waapi_track(&anim.start(0.0, 0.0, MotionPreference::Reduce), &ValueChain::default());
    assert!(plan.tracks.is_empty());
    assert_eq!(plan.end, Some(WaapiValue::Scalar(40.0)));
}

#[test]
fn derived_chains_map_every_keyframe() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let scale = values.derived(x, ScalarMapping::interpolate(&[0.0, 100.0], &[1.0, 2.0], Extrapolation::Clamp));
    let doubled = values.derived(scale, ScalarMapping::Affine { scale: 2.0, offset: 0.0 });
    let tint = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
    );
    let speed = values.velocity_of(x);
    x.animate(with_timing(100.0, 400, EasingCurve::Linear));
    values.with_arena(|a| {
        let (root, chain) = ValueChain::resolve(a, doubled.id()).expect("chain");
        assert_eq!(root, x.id());
        let plan = compile_waapi_track(a.animation(root).expect("animating"), &chain);
        let kf = &plan.tracks[0].keyframes;
        assert_eq!((kf[0].value, kf[kf.len() - 1].value), (WaapiValue::Scalar(2.0), WaapiValue::Scalar(4.0)));

        let (_, chain) = ValueChain::resolve(a, tint.id()).expect("color chain");
        let plan = compile_waapi_track(a.animation(root).unwrap(), &chain);
        assert_eq!(plan.end, Some(WaapiValue::Color(ColorRgba::WHITE)));
        assert_eq!(plan.tracks[0].keyframes[0].value, WaapiValue::Color(ColorRgba::BLACK));

        let (_, chain) = ValueChain::resolve(a, speed.id()).expect("velocity chain");
        let plan = compile_waapi_track(a.animation(root).unwrap(), &chain);
        assert!((scalar(plan.tracks[0].keyframes[0].value) - 250.0).abs() < 0.1, "velocity track");
    });
}

#[test]
fn current_time_interruption_matches_native_stepping() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let anim = with_sequence([with_timing(60.0, 150, EasingCurve::EaseIn), with_spring(-40.0, SpringSpec::bouncy())]);
    x.animate(anim);
    let reference = anim.start(0.0, 0.0, FULL);
    let mut elapsed = 0.0f32;
    for _ in 0..37 {
        values.tick(1.0 / 120.0);
        elapsed += 1.0 / 120.0;
    }
    let native = (x.get(), x.velocity());
    let web = interrupt_at(&reference, values.with_arena_ref(|a| a.animation(x.id()).unwrap().elapsed_s()));
    assert_eq!(native, web, "WAAPI currentTime recovers the exact native state");
    assert!((reference.eval_at(elapsed).0 - native.0).abs() < 1e-3);

    // The replacement starts from the recovered state with its velocity.
    let replacement = with_spring(0.0, SpringSpec::snappy()).start(web.0, web.1, FULL);
    let plan = compile_waapi_track(&replacement, &ValueChain::default());
    assert_eq!(plan.tracks[0].keyframes[0].value, WaapiValue::Scalar(web.0));
    x.animate(with_spring(0.0, SpringSpec::snappy()));
    assert_eq!(values.with_arena_ref(|a| a.animation(x.id()).unwrap().span(0)).start_velocity, web.1);
}

static CLOCK_MS: AtomicU64 = AtomicU64::new(0);

fn test_clock() -> f64 {
    CLOCK_MS.load(Ordering::SeqCst) as f64 / 1000.0
}

type TrajectoryLog = Arc<Mutex<Vec<(MotionValueId, Option<f32>)>>>;

/// Records trajectory changes and reports a fixed presentation time, like the DOM driver.
struct Recorder {
    log: TrajectoryLog,
    presentation_s: f32,
}

impl MotionValueObserver for Recorder {
    fn trajectory_changed(&mut self, arena: &MotionValueArena, id: MotionValueId) {
        let end = arena.animation(id).and_then(ActiveAnimation::final_value);
        self.log.lock().unwrap().push((id, end));
    }

    fn binding_changed(&mut self, _: &MotionValueArena, _: NodeId, _: MotionChannel, _: bool) {}

    fn presentation_elapsed_s(&mut self, _: &MotionValueArena, _: MotionValueId) -> Option<f32> {
        Some(self.presentation_s)
    }
}

#[test]
fn clocked_arena_follows_the_presentation_clock() {
    let values = MotionValues::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    values.with_arena(|a| {
        a.set_clock(test_clock, true);
        a.set_observer(Box::new(Recorder { log: Arc::clone(&log), presentation_s: 0.1 }));
    });
    let x = values.create(0.0);
    let follower = values.spring(x, SpringSpec::snappy());
    x.animate(with_timing(100.0, 200, EasingCurve::Linear));
    CLOCK_MS.fetch_add(50, Ordering::SeqCst);
    assert!((x.get() - 25.0).abs() < 1e-3, "reads advance with the clock, no ticks: {}", x.get());
    // Web followers track the evolving animated source trajectory rather than jumping to 100.
    let f50 = follower.get();
    assert!(f50 > 0.0 && f50 < 25.0, "follower lags behind animated source at 50ms: {f50}");
    let (fplan, seek) = values
        .with_arena_ref(|a| compile_waapi_value(a, follower.id(), &ValueChain::default()))
        .expect("animated spring follower compiles to a WAAPI plan");
    assert_eq!(seek, 0.0);
    assert_eq!(fplan.end, Some(WaapiValue::Scalar(100.0)));
    // Interrupting seeks to the presentation time (100 ms), not the arena clock (50 ms).
    x.animate(with_spring(0.0, SpringSpec::snappy()));
    let span = values.with_arena_ref(|a| a.animation(x.id()).unwrap().span(0));
    assert!((span.start - 50.0).abs() < 1e-3, "{}", span.start);
    assert!((span.start_velocity - 500.0).abs() < 1.0);
    let ids: Vec<MotionValueId> = log.lock().unwrap().iter().map(|e| e.0).collect();
    assert!(ids.contains(&x.id()) && ids.contains(&follower.id()), "trajectory changes reach the driver");
    CLOCK_MS.fetch_add(5000, Ordering::SeqCst);
    assert_eq!((x.get(), follower.get()), (0.0, 0.0));
}

#[test]
fn channel_values_format_as_css() {
    let mut s = String::new();
    format_channel_value(MotionChannel::TranslateX, WaapiValue::Scalar(12.5), &mut s);
    assert_eq!(s, "12.5px");
    s.clear();
    format_channel_value(MotionChannel::Opacity, WaapiValue::Scalar(1.4), &mut s);
    assert_eq!(s, "1");
    s.clear();
    format_channel_value(MotionChannel::RotateDeg, WaapiValue::Scalar(-30.0), &mut s);
    assert_eq!(s, "-30deg");
    s.clear();
    format_channel_value(MotionChannel::ScaleX, WaapiValue::Scalar(1.00025), &mut s);
    assert_eq!(s, "1.00025");
    s.clear();
    format_channel_value(MotionChannel::ScaleY, WaapiValue::Scalar(0.5), &mut s);
    assert_eq!(s, "0.50000");
    s.clear();
    format_channel_value(MotionChannel::Background, WaapiValue::Color(ColorRgba::rgba(255, 0, 0, 51)), &mut s);
    assert_eq!(s, "rgba(255,0,0,0.2)");
    assert_eq!(channel_css(MotionChannel::Background).keyframe_key, "backgroundColor");
    for channel in MotionChannel::ALL.into_iter().filter(|c| c.is_transform()) {
        assert!(TRANSFORM_PROPERTIES_CSS.contains(channel_css(channel).property));
    }
}

#[test]
fn waapi_linear_stops_preserve_plateaus_overshoot_jumps_and_non_unit_endpoints() {
    use nativeview_motion::LinearCurve;

    let check_curve = |css: &str, samples_ms: &[f64]| {
        let curve = EasingCurve::LinearStops(LinearCurve::parse_css(css).unwrap());
        let active = with_timing(100.0, 1000, curve).start(0.0, 0.0, FULL);
        let plan = compile_waapi_track(&active, &ValueChain::default());
        for &ms in samples_ms {
            let expected = active.eval_at((ms / 1000.0) as f32).0;
            let got = play(&plan, ms);
            assert!(
                (got - expected).abs() < 1e-2,
                "{css} at {ms}ms: waapi={got}, native={expected}, keyframes={:?}",
                plan.tracks[0].keyframes
            );
        }
        plan
    };

    // 1. Flat plateau: linear(0, 0.5 25% 75%, 1) -> exact 4 keyframes (0, 0.25, 0.75, 1.0).
    let plateau = check_curve("linear(0, 0.5 25% 75%, 1)", &[0.0, 125.0, 250.0, 500.0, 750.0, 875.0, 1000.0]);
    assert_eq!(plateau.tracks[0].keyframes.len(), 4);

    // 2. Overshoot & anticipation: linear(0, -0.1 20%, 1.2 80%, 1).
    check_curve("linear(0, -0.1 20%, 1.2 80%, 1)", &[0.0, 100.0, 200.0, 500.0, 800.0, 900.0, 1000.0]);

    // 3. Duplicate-input vertical jump: linear(0, 0.2 50%, 0.8 50%, 1).
    let jump = check_curve("linear(0, 0.2 50%, 0.8 50%, 1)", &[0.0, 250.0, 490.0, 500.0, 510.0, 750.0, 1000.0]);
    let at_half: Vec<f32> = jump.tracks[0]
        .keyframes
        .iter()
        .filter(|kf| (kf.offset - 0.5).abs() < 1e-6)
        .map(|kf| scalar(kf.value))
        .collect();
    assert_eq!(at_half, vec![20.0, 80.0], "duplicate-input jump must emit both 20 and 80 at 0.5");

    // 4. Non-0/1 endpoints: linear(0.2, 0.8).
    check_curve("linear(0.2, 0.8)", &[0.0, 250.0, 500.0, 750.0, 999.0, 1000.0]);

    // 5. Extrapolated stops outside 0..1: linear(0 20%, 0.5 50%, 1 80%).
    check_curve("linear(0 20%, 0.5 50%, 1 80%)", &[0.0, 100.0, 200.0, 500.0, 800.0, 900.0, 1000.0]);

    // 6. Clamped overshoot hits exact boundary crossing time.
    let over = EasingCurve::LinearStops(LinearCurve::parse_css("linear(0, 1.2 50%, 1)").unwrap());
    let clamped = with_clamp(0.0, 100.0, with_timing(100.0, 1000, over)).start(0.0, 0.0, FULL);
    let plan = compile_waapi_track(&clamped, &ValueChain::default());
    for ms in [0.0, 200.0, 416.6667, 500.0, 750.0, 1000.0] {
        let expected = clamped.eval_at((ms / 1000.0) as f32).0;
        let got = play(&plan, ms);
        assert!((got - expected).abs() < 1e-2, "clamped overshoot at {ms}ms: {got} vs {expected}");
    }
}
