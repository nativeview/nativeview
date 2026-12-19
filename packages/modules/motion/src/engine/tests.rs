//! Engine-level guarantees shared by every host: velocity-preserving spring retargeting for every
//! value type, eased restarts from the presented value, delay consumption, one-frame start
//! deferral, reduced-motion snapping, and node/rect channel-set bookkeeping.

use nativeview_abi::ColorRgba;
use nativeview_physics::EasingCurve;
use nativeview_tables::transform::Transform2D;

use super::*;
use crate::spring::{MotionPreference, SpringSpec, SpringState};
use crate::table::{TransitionProperty, TransitionSpec};

const DT: f32 = 1.0 / 120.0;
const FULL: MotionPreference = MotionPreference::Full;
const REDUCE: MotionPreference = MotionPreference::Reduce;

fn spring_spec() -> TransitionSpec {
    TransitionSpec::spring(TransitionProperty::All, SpringSpec::new(170.0, 12.0, 1.0))
}

fn started<V: ChannelValue>(from: V, to: V, spec: &TransitionSpec) -> ChannelAnim<V> {
    let mut a = ChannelAnim::start_or_retarget(None, from, to, spec, FULL).expect("animates");
    a.clear_just_started();
    a
}

/// Steps `n` frames, asserting the channel never settles early.
fn run<V: ChannelValue>(a: &mut ChannelAnim<V>, n: usize) {
    for _ in 0..n {
        assert!(!a.step(DT, FULL).0, "settled too early");
    }
}

/// Retargets an in-flight spring and checks every axis keeps its exact value and velocity, then
/// that the next frames follow a reference `SpringState` seeded with that velocity.
fn assert_velocity_preserved<V: ChannelValue>(from: V, mid: V, to: V) {
    let spec = spring_spec();
    let mut a = started(from, mid, &spec);
    run(&mut a, 6);
    let before: Vec<SpringState> = a.springs().expect("spring").to_vec();
    assert!(before.iter().any(|s| s.velocity.abs() > 1.0), "mid-flight velocity is non-trivial");

    let presented = a.current();
    let mut b = ChannelAnim::start_or_retarget(Some(a), presented, to, &spec, FULL).expect("retarget");
    let after = b.springs().expect("spring");
    for (x, y) in before.iter().zip(after) {
        assert_eq!(x.value.to_bits(), y.value.to_bits(), "value preserved");
        assert_eq!(x.velocity.to_bits(), y.velocity.to_bits(), "velocity preserved");
    }

    let raw = SpringSpec::new(170.0, 12.0, 1.0);
    let mut reference: Vec<SpringState> = after.to_vec();
    let mut restarted: Vec<SpringState> =
        after.iter().map(|s| SpringState::new(s.value, s.target)).collect();
    b.clear_just_started();
    let mut diverged = false;
    for _ in 0..4 {
        b.step(DT, FULL);
        for (r, z) in reference.iter_mut().zip(restarted.iter_mut()) {
            r.step(&raw, DT);
            z.step(&raw, DT);
            diverged |= (r.value - z.value).abs() > 1e-2;
        }
        for (r, s) in reference.iter().zip(b.springs().expect("spring")) {
            assert_eq!(r.value.to_bits(), s.value.to_bits(), "follows preserved-velocity spring");
        }
    }
    assert!(diverged, "test discriminates velocity preservation from a rest restart");
}

#[test]
fn spring_retarget_preserves_value_and_velocity_for_scalar_color_and_transform() {
    assert_velocity_preserved(0.0f32, 100.0, 20.0);
    assert_velocity_preserved(
        ColorRgba::rgb(10, 20, 30),
        ColorRgba::rgb(250, 120, 40),
        ColorRgba::rgba(0, 200, 255, 128),
    );
    assert_velocity_preserved(
        Transform2D::IDENTITY,
        Transform2D { translate_x: 120.0, scale_x: 1.5, rotate_deg: 45.0, ..Transform2D::IDENTITY },
        Transform2D { translate_y: -60.0, scale_y: 0.5, ..Transform2D::IDENTITY },
    );
}

#[test]
fn eased_retarget_restarts_from_the_presented_value() {
    let spec = TransitionSpec::all(100).easing(EasingCurve::Linear);
    let mut a = started(0.0f32, 100.0, &spec);
    a.step(0.05, FULL);
    assert!((a.current() - 50.0).abs() < 1e-3);
    let mut b = ChannelAnim::start_or_retarget(Some(a), a.current(), 0.0, &spec, FULL).expect("retarget");
    assert!(b.springs().is_none());
    assert!((b.current() - 50.0).abs() < 1e-3, "restart from presented value");
    b.clear_just_started();
    b.step(0.05, FULL);
    assert!((b.current() - 25.0).abs() < 1e-3);
    assert_eq!(b.step(0.05, FULL), (true, true));
    assert_eq!(b.current(), 0.0);
}

#[test]
fn spring_delay_holds_then_steps_only_the_remainder() {
    let spec = spring_spec().delay_ms(50);
    let mut a = started(0.0f32, 10.0, &spec);
    assert_eq!(a.step(0.03, FULL), (false, false), "inside delay");
    assert_eq!(a.current(), 0.0);
    let (settled, moved) = a.step(0.03, FULL);
    assert!(!settled && moved);
    let mut reference = SpringState::new(0.0, 10.0);
    reference.step(&SpringSpec::new(170.0, 12.0, 1.0), 0.01);
    assert!((a.current() - reference.value).abs() < 1e-5, "only the 10 ms past the delay stepped");
    // A delayed spring already at rest has nothing to animate: it never burns frames on its delay.
    assert!(ChannelAnim::start_or_retarget(None, 3.0f32, 3.0, &spec, FULL).is_none());
    assert!(ChannelAnim::start_or_retarget(None, 3.0f32, 3.0, &spring_spec(), FULL).is_none());
}

#[test]
fn fresh_channels_defer_their_first_step_until_presented() {
    let spec = spring_spec();
    let mut a = ChannelAnim::start_or_retarget(None, 0.0f32, 1.0, &spec, FULL).expect("animates");
    assert_eq!(a.step(DT, FULL), (false, false));
    assert_eq!(a.current(), 0.0);
    a.clear_just_started();
    assert_eq!(a.step(DT, FULL), (false, true));
}

#[test]
fn reduced_motion_snaps_instant_channels_and_keeps_opt_outs() {
    let snap = spring_spec();
    assert!(ChannelAnim::start_or_retarget(None, 0.0f32, 1.0, &snap, REDUCE).is_none());
    let mut a = started(ColorRgba::BLACK, ColorRgba::WHITE, &snap);
    run(&mut a, 3);
    assert_eq!(a.step(DT, REDUCE), (true, true));
    assert_eq!(a.current(), ColorRgba::WHITE);

    let keep = spring_spec().reduced_motion_instant(false);
    let mut k = ChannelAnim::start_or_retarget(None, 0.0f32, 1.0, &keep, REDUCE).expect("opt-out animates");
    k.clear_just_started();
    assert!(!k.step(DT, REDUCE).0);
    let timed = TransitionSpec::all(200).reduced_motion_instant(false);
    assert!(ChannelAnim::start_or_retarget(None, 0.0f32, 1.0, &timed, REDUCE).is_some());
}

#[test]
fn invalid_scalar_targets_and_non_finite_starts_are_safe() {
    let spec = spring_spec();
    assert!(ChannelAnim::start_or_retarget(None, 0.0f32, f32::NAN, &spec, FULL).is_none());
    assert!(ChannelAnim::start_or_retarget(None, f32::INFINITY, 5.0, &spec, FULL).is_none());
    let mut a = started(0.0f32, 5.0, &spec);
    a.shift_by(f32::NAN);
    a.shift_by(10.0);
    assert_eq!(a.current(), 10.0);
    assert!(!a.step(DT, FULL).0);
    assert!(a.current() > 10.0 && a.current() < 15.0);

    let tf = Transform2D::translate(10.0, 0.0);
    let bad = Transform2D { rotate_deg: f32::NAN, ..tf };
    assert!(ChannelAnim::start_or_retarget(None, tf, bad, &spec, FULL).is_none());
    // A non-finite start falls back to the target: nothing to animate, the target is presented.
    assert!(ChannelAnim::start_or_retarget(None, bad, tf, &spec, FULL).is_none());
    let timed = TransitionSpec::new(TransitionProperty::Transform, 200);
    let inf = Transform2D { scale_x: f32::INFINITY, ..tf };
    assert!(ChannelAnim::start_or_retarget(None, inf, tf, &timed, FULL).is_none());
    let mut t = started(Transform2D::IDENTITY, tf, &timed);
    t.step(0.1, FULL);
    let mid = t.current();
    assert!(mid.translate_x > 0.0 && mid.translate_x < 10.0);
    // Retargeting with a non-finite presented value restarts from the new target, never NaN.
    assert!(ChannelAnim::start_or_retarget(Some(t), bad, tf, &timed, FULL).is_none());
}

#[test]
fn rect_retarget_reports_a_stopped_axis_while_others_keep_running() {
    let spec = spring_spec();
    let specs = rect_axis_specs(|_| Some(spec));
    let mut r = RectChannels::default();
    assert!(r.retarget([0.0; 4], [10.0, 10.0, 10.0, 10.0], &specs, FULL));
    // `x` moves but lost its spec (stops) while `y` keeps animating: still a change.
    let mut x_unspecified = specs;
    x_unspecified[0] = None;
    let next = [20.0, 10.0, 10.0, 10.0];
    assert!(r.retarget([10.0, 10.0, 10.0, 10.0], next, &x_unspecified, FULL));
    assert!(r.axes[0].is_none() && r.axes[1].is_some());
}

#[test]
fn timed_color_frames_that_round_to_the_same_rgba_are_not_reported_as_moved() {
    let spec = TransitionSpec::new(TransitionProperty::BackgroundColor, 10_000).easing(EasingCurve::Linear);
    let mut a = ChannelAnim::start_or_retarget(None, ColorRgba::rgb(0, 0, 0), ColorRgba::rgb(1, 1, 1), &spec, FULL)
        .expect("animates");
    a.clear_just_started();
    assert_eq!(a.step(0.001, FULL), (false, false), "sub-LSB progress keeps the same 8-bit color");
}

#[test]
fn channel_mask_differing_uses_exact_colors_and_tolerant_scalars() {
    let a = ChannelValues::default();
    let mut b = a;
    b.opacity += 5e-5;
    b.transform.translate_x += 5e-5;
    assert!(ChannelMask::differing(&a, &b).is_empty());
    b.background = ColorRgba::rgba(0, 0, 0, 1);
    b.border_radius = 2.0;
    b.transform.rotate_deg = 1.0;
    let m = ChannelMask::differing(&a, &b);
    assert!(m.contains(Channel::Background) && m.contains(Channel::BorderRadius));
    assert!(m.contains(Channel::Transform));
    assert!(!m.contains(Channel::Opacity) && !m.contains(Channel::TextColor));
}

#[test]
fn node_channels_retarget_step_overlay_and_cancellation_groups() {
    let mut n = NodeChannels::default();
    let from = ChannelValues::default();
    let to = ChannelValues {
        background: ColorRgba::WHITE,
        opacity: 0.0,
        text_color: ColorRgba::WHITE,
        transform: Transform2D::translate(40.0, 0.0),
        ..from
    };
    let all = ChannelMask::differing(&from, &to);
    let spec = spring_spec();
    let out = n.retarget(all, true, &from, &to, |_| Some(spec), FULL);
    assert!(out.started && out.cancelled == SettledGroups::default());
    assert_eq!(n.active_mask(), all);
    // Deferred first step until presented.
    assert!(!n.step(DT, FULL).moved());
    n.clear_just_started();
    let s = n.step(DT, FULL);
    assert!(s.paint_moved && s.composite_moved);
    let cur = n.overlay(from);
    assert!(cur.opacity < 1.0 && cur.opacity >= 0.0);
    assert!(cur.transform.translate_x > 0.0);

    // Losing the text-color spec cancels only that channel and reports the `text` group.
    let out = n.retarget(
        ChannelMask::of(Channel::TextColor),
        true,
        &cur,
        &ChannelValues { text_color: ColorRgba::BLACK, ..to },
        |p| (p != TransitionProperty::Color).then_some(spec),
        FULL,
    );
    assert_eq!(out.cancelled, SettledGroups { visual: false, text: true, transform: false });
    assert!(n.text_color.is_none() && n.background.is_some());

    let mut settled = SettledGroups::default();
    for _ in 0..2000 {
        settled.merge(n.step(DT, FULL).settled);
        if !n.has_active() {
            break;
        }
    }
    assert!(!n.has_active());
    assert_eq!(settled, SettledGroups { visual: true, text: false, transform: true });
}

#[test]
fn rect_channels_retarget_shift_and_cancel_per_axis() {
    let spec = spring_spec();
    let specs = rect_axis_specs(|p| (p != TransitionProperty::Height).then_some(spec));
    let mut r = RectChannels::default();
    let prev = [0.0, 0.0, 100.0, 50.0];
    let next = [80.0, 0.0, 140.0, 90.0];
    assert!(r.retarget(prev, next, &specs, FULL));
    assert!(r.axes[0].is_some() && r.axes[1].is_none() && r.axes[2].is_some());
    assert!(r.axes[3].is_none(), "height without spec jumps");
    r.clear_just_started();
    for _ in 0..5 {
        r.step(DT, FULL);
    }
    let x_vel = r.axes[0].and_then(|a| a.springs().map(|s| s[0].velocity)).expect("x spring");
    let cur = r.current(next);
    assert!(!r.shift(next, [next[0], next[1] + 30.0, next[2], next[3]]), "y not animating");
    assert!(r.shift(next, [next[0] - 25.0, next[1], next[2], next[3]]));
    let shifted = r.axes[0].expect("x");
    assert!((shifted.current() - (cur[0] - 25.0)).abs() < 1e-4);
    assert_eq!(shifted.springs().expect("spring")[0].velocity, x_vel, "shift keeps velocity");

    // Removing the width spec cancels only that axis.
    let no_width = rect_axis_specs(|p| (p == TransitionProperty::Inset).then_some(spec));
    assert!(r.cancel_unspecified(&no_width));
    assert!(r.axes[0].is_some() && r.axes[2].is_none());
    // Reduced motion with an unchanged target cancels the running axis.
    assert!(r.retarget(next, next, &specs, REDUCE));
    assert!(!r.is_active());
    assert_eq!(RectChannels::default().current([1.0, 2.0, -3.0, 4.0]), [1.0, 2.0, 0.0, 4.0]);
}

#[test]
fn transform_3d_spring_and_keyframe_preserve_flags_and_respect_reduced_motion() {
    use nativeview_store::FlatResource;
    use nativeview_tables::tables::{BackfaceVisibility, TransformStyle};

    use crate::keyframes::{
        evaluate_animation, AnimationSpec, Animations, AnimationsView, KeyframeStep, MotionChannel,
        ReducedMotionBehavior,
    };

    // 1. 3D spring flip (0 deg -> 180 deg): smoothly interpolates rotate_y, rotate_x, translate_z,
    //    and perspective while preserving `Preserve3d` and `BackfaceVisibility::Hidden` on every frame!
    let from = Transform2D::perspective(900.0)
        .with_rotate_y(0.0)
        .with_rotate_x(0.0)
        .with_translate_z(0.0)
        .preserve_3d()
        .backface_hidden();
    let to = Transform2D::perspective(600.0)
        .with_rotate_y(180.0)
        .with_rotate_x(12.0)
        .with_translate_z(40.0)
        .preserve_3d()
        .backface_hidden();
    let spec = spring_spec();
    let mut anim = ChannelAnim::start_or_retarget(None, from, to, &spec, FULL).expect("3D spring starts");
    anim.clear_just_started();
    let mut saw_mid = false;
    for _ in 0..600 {
        let (settled, _) = anim.step(DT, FULL);
        let cur = anim.current();
        assert_eq!(cur.transform_style, TransformStyle::Preserve3d);
        assert_eq!(cur.backface_visibility, BackfaceVisibility::Hidden);
        assert!(cur.perspective >= 500.0 && cur.perspective <= 950.0, "persp={}", cur.perspective);
        if cur.rotate_y > 30.0 && cur.rotate_y < 150.0 {
            saw_mid = true;
            assert!(cur.translate_z > 0.0);
        }
        if settled {
            break;
        }
    }
    assert!(saw_mid, "3D card flip spring must pass smoothly through intermediate angles");
    assert!((anim.current().rotate_y - 180.0).abs() < 1e-2);

    // 2. Under reduced motion, default 3D spring snaps immediately (no spinning).
    assert!(ChannelAnim::start_or_retarget(None, from, to, &spec, REDUCE).is_none());

    // 3. Keyframes with 3D channels (`rotate_x`, `rotate_y`, `translate_z`, `perspective`) + FadeOnly.
    let anim_spec = AnimationSpec::new(
        "flip-3d",
        400,
        [
            KeyframeStep::at(0.0).opacity(0.2).rotate_y(0.0).rotate_x(0.0).translate_z(0.0).perspective(1000.0),
            KeyframeStep::at(1.0).opacity(1.0).rotate_y(180.0).rotate_x(20.0).translate_z(30.0).perspective(800.0),
        ],
    )
    .easing(EasingCurve::Linear)
    .reduced_motion(ReducedMotionBehavior::FadeOnly);
    let mut words = Vec::new();
    assert!(Animations::new([anim_spec]).write_words(&mut words));
    let view = AnimationsView::from_words(&words).expect("valid 3D keyframe words");
    let spec_view = view.get(0).unwrap();

    // Full motion evaluates all 3D channels at t=0.5.
    let (vals, mask) = evaluate_animation(spec_view, 0.5, ChannelValues::default(), [200.0, 120.0], MotionChannel::ALL_BITS);
    assert!(mask.contains(Channel::Transform) && mask.contains(Channel::Opacity));
    assert!((vals.transform.rotate_y - 90.0).abs() < 1e-3);
    assert!((vals.transform.rotate_x - 10.0).abs() < 1e-3);
    assert!((vals.transform.translate_z - 15.0).abs() < 1e-3);
    assert!((vals.transform.perspective - 900.0).abs() < 1e-3);
    assert!((vals.opacity - 0.6).abs() < 1e-3);

    // Reduced motion `FadeOnly` cross-fades opacity without applying 3D rotation!
    let (reduced_vals, reduced_mask) = evaluate_animation(
        spec_view,
        0.5,
        ChannelValues::default(),
        [200.0, 120.0],
        MotionChannel::Opacity.bit(),
    );
    assert!(reduced_mask.contains(Channel::Opacity) && !reduced_mask.contains(Channel::Transform));
    assert_eq!(reduced_vals.transform.rotate_y, 0.0);
    assert!((reduced_vals.opacity - 0.6).abs() < 1e-3);
}
