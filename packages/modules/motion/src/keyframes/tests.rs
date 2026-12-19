//! `@keyframes` timing, codec, evaluation, and [`crate::engine::KeyframePlayer`] tests.

use nativeview_abi::{ColorRgba, Key64};
use nativeview_physics::EasingCurve;
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_tables::transform::Transform2D;

use super::*;
use crate::engine::{Channel, ChannelMask, ChannelValues, KeyframePlayer};
use crate::spring::MotionPreference;

const FULL: MotionPreference = MotionPreference::Full;
const REDUCE: MotionPreference = MotionPreference::Reduce;

fn timing(dir: AnimationDirection, fill: AnimationFillMode, n: f64) -> AnimationTiming {
    AnimationTiming { duration_s: 1.0, delay_s: 0.5, iterations: n, direction: dir, fill_mode: fill }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn words_of(specs: &[AnimationSpec]) -> Vec<u32> {
    let mut w = Vec::new();
    assert!(Animations::new(specs.to_vec()).write_words(&mut w), "encodes");
    w
}

fn view(words: &[u32]) -> AnimationsView<'_> {
    AnimationsView::from_words(words).expect("valid words")
}

#[test]
fn timing_resolves_delay_fill_iterations_and_directions() {
    use AnimationDirection::*;
    use AnimationFillMode as F;
    let t = timing(Normal, F::None, 2.0);
    assert_eq!(t.progress_at(0.2), None, "inside the delay without backwards fill");
    assert!(near(t.progress_at(0.75).unwrap(), 0.25));
    assert!(near(t.progress_at(1.75).unwrap(), 0.25), "second cycle restarts");
    assert_eq!(t.progress_at(2.5), None, "after the end without forwards fill");
    assert!(t.is_finished(2.5) && !t.is_finished(2.49));

    let both = timing(Normal, F::Both, 2.0);
    assert_eq!(both.progress_at(0.0), Some(0.0), "backwards fill shows the first pose");
    assert_eq!(both.progress_at(9.0), Some(1.0), "integer count ends on 100%");

    let frac = timing(Normal, F::Forwards, 1.5);
    assert!(near(frac.progress_at(9.0).unwrap(), 0.5), "fractional count ends mid-cycle");

    assert!(near(timing(Reverse, F::None, 2.0).progress_at(0.75).unwrap(), 0.75));
    let alt = timing(Alternate, F::Forwards, 2.0);
    assert!(near(alt.progress_at(0.75).unwrap(), 0.25));
    assert!(near(alt.progress_at(1.75).unwrap(), 0.75), "odd cycle plays backwards");
    assert_eq!(alt.progress_at(9.0), Some(0.0), "alternate x2 ends where it started");
    let alt_rev = timing(AlternateReverse, F::Forwards, 3.0);
    assert!(near(alt_rev.progress_at(0.75).unwrap(), 0.75));
    assert!(near(alt_rev.progress_at(1.75).unwrap(), 0.25));
    assert_eq!(alt_rev.progress_at(9.0), Some(0.0));

    let inf = timing(Normal, F::None, f64::INFINITY);
    assert!(!inf.is_finished(1e9) && inf.end_s().is_infinite());
    assert!(near(inf.progress_at(1000.75).unwrap(), 0.25));

    let zero = AnimationTiming { duration_s: 0.0, ..timing(Normal, F::Forwards, 3.0) };
    assert_eq!(zero.progress_at(0.6), Some(1.0), "zero duration jumps to the end");
    let zero_inf = AnimationTiming { iterations: f64::INFINITY, ..zero };
    assert_eq!(zero_inf.progress_at(0.6), Some(0.0));
    assert_eq!(timing(Normal, F::Both, 0.0).progress_at(9.0), Some(0.0), "zero count");
    assert_eq!(t.progress_at(f64::NAN), None, "NaN time is the start (inside the delay)");
}

#[test]
fn codec_round_trips_presets_and_custom_specs() {
    let custom = AnimationSpec::new(
        "custom",
        800,
        [
            KeyframeStep::at(0.0).background(ColorRgba::rgb(1, 2, 3)).easing(EasingCurve::EaseIn),
            KeyframeStep::at(0.4).border_color(ColorRgba::WHITE).text_color(ColorRgba::BLACK),
            KeyframeStep::at(1.0)
                .border_radius(12.0)
                .translate(4.0, -4.0)
                .rotate_deg(-90.0)
                .rotate_x(15.0)
                .rotate_y(180.0)
                .translate_z(24.0)
                .perspective(900.0),
        ],
    )
    .delay_ms(120)
    .iterations(IterationCount::Finite(2.5))
    .direction(AnimationDirection::AlternateReverse)
    .fill_mode(AnimationFillMode::Both)
    .play_state(AnimationPlayState::Paused)
    .reduced_motion(ReducedMotionBehavior::FadeOnly)
    .easing(EasingCurve::Spring(crate::SpringSpec::snappy()));
    let specs = [AnimationSpec::spin(), AnimationSpec::pulse(), AnimationSpec::bounce(), AnimationSpec::ping(), custom];
    let words = words_of(&specs);
    let v = view(&words);
    assert_eq!(v.len(), specs.len());
    for (decoded, spec) in v.iter().zip(&specs) {
        assert_eq!(&decoded.to_spec(), spec);
        assert_eq!(decoded.channel_mask(), spec.channel_mask());
    }
    let bounce = v.get(2).expect("bounce");
    assert_eq!(bounce.translate_unit(), TranslateUnit::Percent);
    assert_eq!(bounce.id(), Key64::of("nv.animate.bounce"));
    assert!(v.get(5).is_none());
}

#[test]
fn constructor_sorts_steps_stably_and_clamps_offsets() {
    let s = AnimationSpec::new(
        "sort",
        100,
        [KeyframeStep::at(0.8).opacity(0.1), KeyframeStep::at(2.0).opacity(0.2), KeyframeStep::at(0.2).opacity(0.3), KeyframeStep::at(0.8).opacity(0.4)],
    );
    let offsets: Vec<f32> = s.keyframes.iter().map(|k| k.offset).collect();
    assert_eq!(offsets, [0.2, 0.8, 0.8, 1.0]);
    assert_eq!(s.keyframes[1].opacity, Some(0.1));
    assert_eq!(s.keyframes[2].opacity, Some(0.4), "ties keep author order");
    assert_eq!(KeyframeStep::at(f32::NAN).offset, 0.0);
}

#[test]
fn validation_rejects_malformed_words() {
    let good = words_of(&[AnimationSpec::new("v", 100, [KeyframeStep::at(0.2).opacity(0.5), KeyframeStep::at(0.6).scale_x(2.0)])]);
    assert!(Animations::validate(&good));
    let header = 1;
    let step0 = header + 12;
    let step1 = step0 + 6 + MotionChannel::ALL.len();
    let mut cases: Vec<(&str, Vec<u32>)> = Vec::new();
    let mut push = |name, f: &dyn Fn(&mut Vec<u32>)| {
        let mut w = good.clone();
        f(&mut w);
        cases.push((name, w));
    };
    push("unsorted offsets", &|w| w[step1 + 1] = 0.1f32.to_bits());
    push("offset > 1", &|w| w[step1 + 1] = 1.5f32.to_bits());
    push("NaN value", &|w| w[step0 + 6] = f32::NAN.to_bits());
    push("value without mask bit", &|w| w[step0 + 7] = 1);
    push("unknown step bits", &|w| w[step0] |= 1 << MotionChannel::ALL.len());
    push("unknown flags", &|w| w[header + 5] |= 1 << 9);
    push("negative iterations", &|w| w[header + 4] = (-1.0f32).to_bits());
    push("bad easing tag", &|w| w[header + 6] = 99);
    push("trailing word", &|w| w.push(0));
    push("truncated", &|w| {
        w.pop();
    });
    push("count too high", &|w| w[0] = 2);
    for (name, w) in cases {
        assert!(!Animations::validate(&w), "{name} must be rejected");
    }
    assert!(!Animations::validate(&[]));
    assert!(Animations::validate(&[0]), "an empty list is valid");
    let too_many_steps: Vec<KeyframeStep> = (0..65).map(|i| KeyframeStep::at(i as f32 / 64.0).opacity(1.0)).collect();
    assert!(!Animations::new([AnimationSpec::new("big", 1, too_many_steps)]).write_words(&mut Vec::new()));
    let mut bytes: Vec<u8> = good.iter().flat_map(|w| w.to_ne_bytes()).collect();
    let mut out = Vec::new();
    assert!(AnimationsView::copy_validated_bytes_into(&bytes, &mut out));
    assert_eq!(out, good);
    bytes.pop();
    assert!(!AnimationsView::copy_validated_bytes_into(&bytes, &mut out) && out.is_empty());
    let validated = ValidatedWords::<Animations>::try_new(&good).expect("valid");
    assert_eq!(Animations::view(validated).words(), &good[..]);
}

#[test]
fn evaluation_uses_implicit_endpoints_per_step_easing_and_ties() {
    let base = ChannelValues { opacity: 0.8, ..ChannelValues::default() };
    let pulse = words_of(&[AnimationSpec::pulse().easing(EasingCurve::Linear)]);
    let spec = view(&pulse).get(0).unwrap();
    let at = |p: f32| evaluate_animation(spec, p, base, [0.0; 2], u16::MAX).0.opacity;
    assert!(near(at(0.0), 0.8), "implicit 0% = underlying");
    assert!(near(at(0.25), 0.65));
    assert!(near(at(0.5), 0.5));
    assert!(near(at(1.0), 0.8), "implicit 100% = underlying");
    let (_, mask) = evaluate_animation(spec, 0.3, base, [0.0; 2], u16::MAX);
    assert_eq!(mask, ChannelMask::of(Channel::Opacity));

    let eased = words_of(&[AnimationSpec::new(
        "eased",
        100,
        [
            KeyframeStep::at(0.0).opacity(0.0).easing(EasingCurve::Step { count: 1, position: nativeview_physics::StepPosition::JumpEnd }),
            KeyframeStep::at(0.5).opacity(1.0),
            KeyframeStep::at(0.5).opacity(0.2),
            KeyframeStep::at(1.0).opacity(0.6),
        ],
    )
    .easing(EasingCurve::Linear)]);
    let spec = view(&eased).get(0).unwrap();
    let at = |p: f32| evaluate_animation(spec, p, base, [0.0; 2], u16::MAX).0.opacity;
    assert!(near(at(0.4), 0.0), "per-step step easing holds the first value");
    assert!(near(at(0.5), 0.2), "the later of two tied steps wins");
    assert!(near(at(0.75), 0.4), "default easing applies after the tie");
    assert!(near(at(1.0), 0.6));
}

#[test]
fn transform_group_keeps_unset_axes_and_resolves_percent_translation() {
    let under = Transform2D { translate_x: 10.0, scale_x: 1.5, origin_x: 0.0, ..Transform2D::IDENTITY };
    let base = ChannelValues { transform: under, ..ChannelValues::default() };
    let spin = words_of(&[AnimationSpec::spin()]);
    let spec = view(&spin).get(0).unwrap();
    let tf = evaluate_animation(spec, 0.25, base, [0.0; 2], u16::MAX).0.transform;
    assert!(near(tf.rotate_deg, 90.0));
    assert!(near(tf.translate_x, 10.0) && near(tf.scale_x, 1.5) && tf.origin_x == 0.0, "authored axes kept");

    let bounce = words_of(&[AnimationSpec::bounce()]);
    let spec = view(&bounce).get(0).unwrap();
    let tf = evaluate_animation(spec, 0.0, base, [200.0, 80.0], u16::MAX).0.transform;
    assert!(near(tf.translate_y, -20.0), "-25% of an 80 px tall box");
    assert!(near(tf.translate_x, 10.0));
    let mid = evaluate_animation(spec, 0.5, base, [200.0, 80.0], u16::MAX).0.transform;
    assert!(near(mid.translate_y, 0.0));

    let filtered = evaluate_animation(spec, 0.0, base, [200.0, 80.0], MotionChannel::Opacity.bit());
    assert_eq!(filtered, (base, ChannelMask::NONE), "filtered-out groups are untouched");
}

#[test]
fn colors_and_radius_interpolate_and_clamp_steps_before_interpolating() {
    let spec = AnimationSpec::new(
        "c",
        100,
        [
            KeyframeStep::at(0.0).background(ColorRgba::rgb(0, 0, 0)).border_radius(-4.0).opacity(1.5),
            KeyframeStep::at(1.0).background(ColorRgba::rgb(200, 100, 50)).border_radius(-4.0).opacity(1.5),
        ],
    )
    .easing(EasingCurve::Linear);
    let w = words_of(&[spec]);
    let (v, mask) = evaluate_animation(view(&w).get(0).unwrap(), 0.5, ChannelValues::default(), [0.0; 2], u16::MAX);
    assert_eq!(v.background, ColorRgba::rgb(100, 50, 25));
    assert_eq!(v.border_radius, 0.0);
    assert_eq!(v.opacity, 1.0);
    let half = AnimationSpec::new("h", 100, [KeyframeStep::at(0.0).opacity(3.0), KeyframeStep::at(1.0).opacity(0.0)])
        .easing(EasingCurve::Linear);
    let w = words_of(&[half]);
    let (v, _) = evaluate_animation(view(&w).get(0).unwrap(), 0.5, ChannelValues::default(), [0.0; 2], u16::MAX);
    assert!(near(v.opacity, 0.5), "3.0 clamps to 1.0 before interpolating, like CSS");
    assert!(mask.contains(Channel::Background) && mask.contains(Channel::BorderRadius));
}

#[test]
fn overshooting_easings_never_extrapolate_opacity_or_radius_past_their_range() {
    let back_out = EasingCurve::CubicBezier(0.34, 1.56, 0.64, 1.0);
    let spec = AnimationSpec::new(
        "o",
        100,
        [
            KeyframeStep::at(0.0).opacity(0.0).border_radius(10.0),
            KeyframeStep::at(1.0).opacity(1.0).border_radius(0.0),
        ],
    )
    .easing(back_out);
    let w = words_of(&[spec]);
    let mut overshot = false;
    for i in 0..=100 {
        let p = i as f32 / 100.0;
        overshot |= back_out.sample(p) > 1.0;
        let (v, _) = evaluate_animation(view(&w).get(0).unwrap(), p, ChannelValues::default(), [0.0; 2], u16::MAX);
        assert!((0.0..=1.0).contains(&v.opacity), "opacity {} at {p}", v.opacity);
        assert!(v.border_radius >= 0.0, "radius {} at {p}", v.border_radius);
    }
    assert!(overshot, "the easing must overshoot for this test to mean anything");
    // An out-of-range underlying value is clamped before it becomes an implicit endpoint.
    let implicit = AnimationSpec::new("i", 100, [KeyframeStep::at(1.0).opacity(1.0).border_radius(0.0)])
        .easing(EasingCurve::Linear);
    let w = words_of(&[implicit]);
    let base = ChannelValues { opacity: 3.0, border_radius: -8.0, ..ChannelValues::default() };
    let (v, _) = evaluate_animation(view(&w).get(0).unwrap(), 0.0, base, [0.0; 2], u16::MAX);
    assert_eq!((v.opacity, v.border_radius), (1.0, 0.0));
}

fn player(specs: &[AnimationSpec], pref: MotionPreference) -> KeyframePlayer {
    let mut p = KeyframePlayer::default();
    let change = p.set_words(&words_of(specs), pref);
    assert!(change.moved);
    p
}

fn opacity(p: &KeyframePlayer) -> f32 {
    p.apply(ChannelValues::default(), [0.0; 2], ChannelMask::ALL).0.opacity
}

#[test]
fn player_restarts_only_when_the_id_changes() {
    let fade = |name: &str, ms: u32| {
        AnimationSpec::new(name, ms, [KeyframeStep::at(0.0).opacity(0.0), KeyframeStep::at(1.0).opacity(1.0)])
            .easing(EasingCurve::Linear)
            .fill_mode(AnimationFillMode::Forwards)
    };
    let mut p = player(&[fade("a", 1000)], FULL);
    assert!(p.is_running());
    p.step(0.25);
    assert!(near(opacity(&p), 0.25));
    assert!(p.set_words(&words_of(&[fade("a", 500)]), FULL).moved);
    assert!(near(opacity(&p), 0.5), "same id keeps its clock under a new duration");
    assert_eq!(p.set_words(&words_of(&[fade("a", 500)]), FULL), Default::default(), "unchanged words are a no-op");
    p.set_words(&words_of(&[fade("b", 500)]), FULL);
    assert!(near(opacity(&p), 0.0), "a new id restarts");
    p.step(1.0);
    assert!(!p.is_running(), "finished");
    assert!(near(opacity(&p), 1.0), "fill forwards holds the end pose");
    let change = p.set_words(&[], FULL);
    assert!(p.is_empty() && change.ended.contains(Channel::Opacity));
    assert!(!KeyframePlayer::default().set_words(&[7, 7], FULL).moved, "invalid words never play");
}

#[test]
fn player_pauses_without_ticking_and_reports_ended_channels() {
    let paused = AnimationSpec::pulse().easing(EasingCurve::Linear).play_state(AnimationPlayState::Paused);
    let mut p = player(std::slice::from_ref(&paused), FULL);
    assert!(!p.is_running(), "paused animations request no frames");
    assert!(p.visible().contains(Channel::Opacity), "but keep their pose");
    assert_eq!(p.step(1.0), Default::default());
    p.set_words(&words_of(&[paused.play_state(AnimationPlayState::Running)]), FULL);
    assert!(p.is_running());
    p.step(0.5);
    assert!(near(opacity(&p), 0.75));

    let once = AnimationSpec::new("once", 100, [KeyframeStep::at(0.5).opacity(0.0)]);
    let mut p = player(&[once], FULL);
    let change = p.step(0.2);
    assert!(change.moved && change.ended.contains(Channel::Opacity), "fill none ends");
    assert!(!p.is_running() && p.visible().is_empty());

    let delayed = AnimationSpec::new("d", 100, [KeyframeStep::at(0.0).opacity(0.0)]).delay_ms(100);
    let mut p = player(&[delayed], FULL);
    assert!(p.is_running() && p.visible().is_empty(), "waiting out the delay");
    p.step(0.15);
    assert!(p.visible().contains(Channel::Opacity));
}

#[test]
fn player_reduced_motion_behaviors() {
    let finite = AnimationSpec::new("f", 1000, [KeyframeStep::at(1.0).opacity(0.0).rotate_deg(90.0)])
        .easing(EasingCurve::Linear)
        .fill_mode(AnimationFillMode::Forwards);
    let p = player(std::slice::from_ref(&finite), REDUCE);
    assert!(!p.is_running());
    let (v, _) = p.apply(ChannelValues::default(), [0.0; 2], ChannelMask::ALL);
    assert!(near(v.opacity, 0.0) && near(v.transform.rotate_deg, 90.0), "InstantEnd lands on the end pose");
    let p = player(&[AnimationSpec::spin()], REDUCE);
    assert!(!p.is_running() && p.visible().is_empty(), "InstantEnd removes infinite animations");

    let mut p = player(&[finite.clone().reduced_motion(ReducedMotionBehavior::Pause)], FULL);
    p.step(0.5);
    let change = p.set_preference(REDUCE);
    assert!(change.moved && change.ended.is_empty() && !p.is_running());
    p.step(0.5);
    assert!(near(opacity(&p), 0.5), "Pause freezes the clock");

    let mut p = player(&[finite.clone().reduced_motion(ReducedMotionBehavior::FadeOnly)], REDUCE);
    assert!(p.is_running());
    p.step(0.5);
    let (v, mask) = p.apply(ChannelValues::default(), [0.0; 2], ChannelMask::ALL);
    assert!(near(v.opacity, 0.5) && v.transform == Transform2D::IDENTITY);
    assert_eq!(mask, ChannelMask::of(Channel::Opacity));
    let p = player(&[AnimationSpec::spin().reduced_motion(ReducedMotionBehavior::FadeOnly)], REDUCE);
    assert!(!p.is_running(), "FadeOnly without opacity has nothing to play");

    let mut p = player(&[finite.reduced_motion(ReducedMotionBehavior::Keep)], REDUCE);
    p.step(0.5);
    assert!(p.is_running() && near(opacity(&p), 0.5));
    let change = p.set_preference(FULL);
    assert!(change.moved && p.is_running());
}

#[test]
fn later_animations_win_and_see_earlier_results() {
    let a = AnimationSpec::new("a", 1000, [KeyframeStep::at(0.0).opacity(0.2), KeyframeStep::at(1.0).opacity(0.2)]);
    let b = AnimationSpec::new("b", 1000, [KeyframeStep::at(1.0).opacity(1.0)]).easing(EasingCurve::Linear);
    let mut p = player(&[a, b], FULL);
    p.step(0.5);
    assert!(near(opacity(&p), 0.6), "b interpolates from a's value (its underlying) to 1.0");
}

#[test]
fn infinite_clocks_keep_frame_precision_after_days() {
    // Two days into an infinite 1 s spin, a 120 Hz frame still advances the pose (an `f32`
    // clock stops moving by 8.3 ms steps after ~36 h).
    let t = AnimationSpec::spin().timing();
    let start = 2.0 * 86_400.0 + 0.25;
    let a = t.progress_at(start).unwrap();
    let b = t.progress_at(start + 1.0 / 120.0).unwrap();
    assert!(near(a, 0.25) && (b - a - 1.0 / 120.0).abs() < 1e-4, "{a} -> {b}");
    let huge = AnimationTiming { iterations: 1e30, ..timing(AnimationDirection::Alternate, AnimationFillMode::Forwards, 1.0) };
    assert!(huge.progress_at(1e12).is_some(), "huge finite counts never overflow");
}

#[test]
fn player_empty_list_matches_no_animations_and_any_id_is_a_valid_restart_key() {
    let mut p = KeyframePlayer::default();
    assert!(!p.set_words(&[0], FULL).moved);
    assert!(p.is_empty(), "`[0]` is no animations");
    // `Key64(0)` is a regular id: its clock survives a duration change.
    let zero = |ms| {
        AnimationSpec::with_id(Key64(0), ms, [KeyframeStep::at(0.0).opacity(0.0), KeyframeStep::at(1.0).opacity(1.0)])
            .easing(EasingCurve::Linear)
    };
    let mut p = player(&[zero(1000)], FULL);
    p.step(0.5);
    p.set_words(&words_of(&[zero(2000)]), FULL);
    assert!(near(opacity(&p), 0.25), "Key64(0) keeps its clock");
}

#[test]
fn delay_frames_do_not_report_motion() {
    let delayed = AnimationSpec::new("d", 100, [KeyframeStep::at(1.0).opacity(0.0)]).delay_ms(500);
    let mut p = player(&[delayed], FULL);
    for _ in 0..10 {
        let change = p.step(1.0 / 120.0);
        assert!(!change.moved, "nothing visible changes inside the delay");
    }
    assert!(p.is_running());
}
