//! Per-channel declarative animation state (`ScalarAnim`, `ColorAnim`, `TransformAnim`) unifying
//! velocity-preserving closed-form springs and eased timed transitions with zero allocations.

use nativeview_abi::ColorRgba;
use nativeview_physics::EasingCurve;
use nativeview_tables::transform::Transform2D;

use crate::clock::TimedTransition;
use crate::interpolate::{lerp_color_rgba, lerp_transform_2d};
use crate::spring::{MotionPreference, SpringSpec, SpringState};
use crate::table::TransitionSpec;

/// Scalar animation channel (`opacity` or `border_radius`): velocity-preserving closed-form spring
/// or eased [`TimedTransition`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum ScalarAnim {
    Spring {
        spec: SpringSpec,
        state: SpringState,
        delay_s: f32,
        reduced_motion_instant: bool,
        just_started: bool,
    },
    Timed {
        timer: TimedTransition,
        just_started: bool,
    },
}

impl ScalarAnim {
    pub(crate) fn start_or_retarget(
        existing: Option<Self>,
        current_value: f32,
        target: f32,
        spec: &TransitionSpec,
        pref: MotionPreference,
    ) -> Option<Self> {
        if !target.is_finite() || (pref.is_reduced() && spec.reduced_motion_instant) {
            return None;
        }
        let from = if current_value.is_finite() {
            current_value
        } else {
            target
        };
        if let EasingCurve::Spring(raw_spring) = spec.easing {
            let spring = SpringSpec::new(raw_spring.stiffness, raw_spring.damping, raw_spring.mass);
            let (val, vel) = match existing {
                Some(Self::Spring { state, .. }) => (state.value, state.velocity),
                _ => (from, 0.0),
            };
            let state = SpringState::with_velocity(val, vel, target);
            let delay_s = spec.delay_s().max(0.0);
            if delay_s <= 0.0 && state.is_settled(&spring) {
                return None;
            }
            Some(Self::Spring {
                spec: spring,
                state,
                delay_s,
                reduced_motion_instant: spec.reduced_motion_instant,
                just_started: true,
            })
        } else {
            let mut timer = TimedTransition::new(from, target, spec);
            if timer.step(0.0, pref) {
                return None;
            }
            Some(Self::Timed {
                timer,
                just_started: true,
            })
        }
    }

    #[inline]
    pub(crate) fn value(&self) -> f32 {
        match self {
            Self::Spring { state, .. } => state.value,
            Self::Timed { timer, .. } => timer.value,
        }
    }

    #[inline]
    pub(crate) fn clear_just_started(&mut self) {
        match self {
            Self::Spring { just_started, .. } | Self::Timed { just_started, .. } => {
                *just_started = false;
            }
        }
    }

    /// Advances by `dt_s`; returns `(settled, visible_value_changed)`.
    pub(crate) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        match self {
            Self::Spring {
                spec,
                state,
                delay_s,
                reduced_motion_instant,
                just_started,
            } => {
                if pref.is_reduced() && *reduced_motion_instant {
                    let moved = (state.value - state.target).abs() > 1e-6 || state.velocity != 0.0;
                    state.snap_to_target();
                    *delay_s = 0.0;
                    *just_started = false;
                    return (true, moved || true);
                }
                if *just_started {
                    return (false, false);
                }
                let dt = consume_delay(delay_s, dt_s);
                if dt <= 0.0 {
                    return (false, false);
                }
                let before = state.value;
                let settled = state.step(spec, dt);
                (settled, settled || state.value.to_bits() != before.to_bits())
            }
            Self::Timed {
                timer,
                just_started,
            } => {
                if pref.is_reduced() && timer.reduced_motion_instant {
                    timer.snap_to_target();
                    *just_started = false;
                    return (true, true);
                }
                if *just_started {
                    return (false, false);
                }
                let before = timer.value;
                let settled = timer.step(dt_s, pref);
                (settled, settled || timer.value.to_bits() != before.to_bits())
            }
        }
    }
}

/// Premultiplied RGBA color animation channel (`background`, `border_color`, `text_color`).
#[derive(Debug, Clone, Copy)]
pub(crate) enum ColorAnim {
    Spring {
        spec: SpringSpec,
        channels: [SpringState; 4],
        target: ColorRgba,
        delay_s: f32,
        reduced_motion_instant: bool,
        just_started: bool,
    },
    Timed {
        from: ColorRgba,
        to: ColorRgba,
        timer: TimedTransition,
        just_started: bool,
    },
}

#[inline]
fn color_to_premul(c: ColorRgba) -> [f32; 4] {
    let a = f32::from(c.a) / 255.0;
    [
        f32::from(c.r) * a,
        f32::from(c.g) * a,
        f32::from(c.b) * a,
        a * 255.0,
    ]
}

#[inline]
fn premul_to_color(ch: [f32; 4]) -> ColorRgba {
    let a_255 = ch[3].clamp(0.0, 255.0);
    let a = a_255 / 255.0;
    if a <= 1e-4 {
        return ColorRgba::TRANSPARENT;
    }
    ColorRgba::rgba(
        (ch[0] / a).round().clamp(0.0, 255.0) as u8,
        (ch[1] / a).round().clamp(0.0, 255.0) as u8,
        (ch[2] / a).round().clamp(0.0, 255.0) as u8,
        a_255.round().clamp(0.0, 255.0) as u8,
    )
}

impl ColorAnim {
    pub(crate) fn start_or_retarget(
        existing: Option<Self>,
        current_value: ColorRgba,
        target: ColorRgba,
        spec: &TransitionSpec,
        pref: MotionPreference,
    ) -> Option<Self> {
        if pref.is_reduced() && spec.reduced_motion_instant {
            return None;
        }
        if let EasingCurve::Spring(raw_spring) = spec.easing {
            let spring = SpringSpec::new(raw_spring.stiffness, raw_spring.damping, raw_spring.mass);
            let dst = color_to_premul(target);
            let channels = match existing {
                Some(Self::Spring { mut channels, .. }) => {
                    for i in 0..4 {
                        channels[i].retarget(dst[i]);
                    }
                    channels
                }
                _ => {
                    let src = color_to_premul(current_value);
                    core::array::from_fn(|i| SpringState::new(src[i], dst[i]))
                }
            };
            let delay_s = spec.delay_s().max(0.0);
            if delay_s <= 0.0 && channels.iter().all(|s| s.is_settled(&spring)) {
                return None;
            }
            Some(Self::Spring {
                spec: spring,
                channels,
                target,
                delay_s,
                reduced_motion_instant: spec.reduced_motion_instant,
                just_started: true,
            })
        } else {
            if current_value == target {
                return None;
            }
            let mut timer = TimedTransition::new(0.0, 1.0, spec);
            if timer.step(0.0, pref) {
                return None;
            }
            Some(Self::Timed {
                from: current_value,
                to: target,
                timer,
                just_started: true,
            })
        }
    }

    #[inline]
    pub(crate) fn current(&self) -> ColorRgba {
        match self {
            Self::Spring {
                spec,
                channels,
                target,
                ..
            } => {
                if channels.iter().all(|s| s.is_settled(spec)) {
                    *target
                } else {
                    premul_to_color([
                        channels[0].value,
                        channels[1].value,
                        channels[2].value,
                        channels[3].value,
                    ])
                }
            }
            Self::Timed { from, to, timer, .. } => lerp_color_rgba(*from, *to, timer.progress()),
        }
    }

    #[inline]
    pub(crate) fn clear_just_started(&mut self) {
        match self {
            Self::Spring { just_started, .. } | Self::Timed { just_started, .. } => {
                *just_started = false;
            }
        }
    }

    pub(crate) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        match self {
            Self::Spring {
                spec,
                channels,
                delay_s,
                reduced_motion_instant,
                just_started,
                ..
            } => {
                if pref.is_reduced() && *reduced_motion_instant {
                    for s in channels.iter_mut() {
                        s.snap_to_target();
                    }
                    *delay_s = 0.0;
                    *just_started = false;
                    return (true, true);
                }
                if *just_started {
                    return (false, false);
                }
                let dt = consume_delay(delay_s, dt_s);
                if dt <= 0.0 {
                    return (false, false);
                }
                let before = premul_to_color([
                    channels[0].value,
                    channels[1].value,
                    channels[2].value,
                    channels[3].value,
                ]);
                let mut all_settled = true;
                for s in channels.iter_mut() {
                    if !s.step(spec, dt) {
                        all_settled = false;
                    }
                }
                let after = premul_to_color([
                    channels[0].value,
                    channels[1].value,
                    channels[2].value,
                    channels[3].value,
                ]);
                (all_settled, all_settled || after != before)
            }
            Self::Timed {
                from,
                to,
                timer,
                just_started,
            } => {
                if pref.is_reduced() && timer.reduced_motion_instant {
                    timer.snap_to_target();
                    *just_started = false;
                    return (true, true);
                }
                if *just_started {
                    return (false, false);
                }
                let before = lerp_color_rgba(*from, *to, timer.progress());
                let settled = timer.step(dt_s, pref);
                let after = lerp_color_rgba(*from, *to, timer.progress());
                (settled, settled || after != before)
            }
        }
    }
}

/// 7-axis [`Transform2D`] animation channel preserving per-axis spring velocity on interruption.
#[derive(Debug, Clone, Copy)]
pub(crate) enum TransformAnim {
    Spring {
        spec: SpringSpec,
        axes: [SpringState; 7],
        target: Transform2D,
        delay_s: f32,
        reduced_motion_instant: bool,
        just_started: bool,
    },
    Timed {
        from: Transform2D,
        to: Transform2D,
        timer: TimedTransition,
        just_started: bool,
    },
}

#[inline]
fn tf_to_axes(tf: &Transform2D) -> [f32; 7] {
    [
        tf.translate_x,
        tf.translate_y,
        tf.scale_x,
        tf.scale_y,
        tf.rotate_deg,
        tf.origin_x,
        tf.origin_y,
    ]
}

#[inline]
fn axes_to_tf(a: [f32; 7]) -> Transform2D {
    Transform2D {
        translate_x: a[0],
        translate_y: a[1],
        scale_x: a[2],
        scale_y: a[3],
        rotate_deg: a[4],
        origin_x: a[5].clamp(0.0, 1.0),
        origin_y: a[6].clamp(0.0, 1.0),
    }
}

#[inline]
pub(crate) fn transform_differs(a: &Transform2D, b: &Transform2D) -> bool {
    let xa = tf_to_axes(a);
    let xb = tf_to_axes(b);
    (0..7).any(|i| (xa[i] - xb[i]).abs() > 1e-4)
}

impl TransformAnim {
    pub(crate) fn start_or_retarget(
        existing: Option<Self>,
        current_value: Transform2D,
        target: Transform2D,
        spec: &TransitionSpec,
        pref: MotionPreference,
    ) -> Option<Self> {
        if pref.is_reduced() && spec.reduced_motion_instant {
            return None;
        }
        if let EasingCurve::Spring(raw_spring) = spec.easing {
            let spring = SpringSpec::new(raw_spring.stiffness, raw_spring.damping, raw_spring.mass);
            let dst = tf_to_axes(&target);
            let axes = match existing {
                Some(Self::Spring { mut axes, .. }) => {
                    for i in 0..7 {
                        axes[i].retarget(dst[i]);
                    }
                    axes
                }
                _ => {
                    let src = tf_to_axes(&current_value);
                    core::array::from_fn(|i| SpringState::new(src[i], dst[i]))
                }
            };
            let delay_s = spec.delay_s().max(0.0);
            if delay_s <= 0.0 && axes.iter().all(|s| s.is_settled(&spring)) {
                return None;
            }
            Some(Self::Spring {
                spec: spring,
                axes,
                target,
                delay_s,
                reduced_motion_instant: spec.reduced_motion_instant,
                just_started: true,
            })
        } else {
            if !transform_differs(&current_value, &target) {
                return None;
            }
            let mut timer = TimedTransition::new(0.0, 1.0, spec);
            if timer.step(0.0, pref) {
                return None;
            }
            Some(Self::Timed {
                from: current_value,
                to: target,
                timer,
                just_started: true,
            })
        }
    }

    #[inline]
    pub(crate) fn current(&self) -> Transform2D {
        match self {
            Self::Spring {
                spec,
                axes,
                target,
                ..
            } => {
                if axes.iter().all(|s| s.is_settled(spec)) {
                    *target
                } else {
                    axes_to_tf(core::array::from_fn(|i| axes[i].value))
                }
            }
            Self::Timed { from, to, timer, .. } => lerp_transform_2d(from, to, timer.progress()),
        }
    }

    #[inline]
    pub(crate) fn clear_just_started(&mut self) {
        match self {
            Self::Spring { just_started, .. } | Self::Timed { just_started, .. } => {
                *just_started = false;
            }
        }
    }

    pub(crate) fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        match self {
            Self::Spring {
                spec,
                axes,
                delay_s,
                reduced_motion_instant,
                just_started,
                ..
            } => {
                if pref.is_reduced() && *reduced_motion_instant {
                    for s in axes.iter_mut() {
                        s.snap_to_target();
                    }
                    *delay_s = 0.0;
                    *just_started = false;
                    return (true, true);
                }
                if *just_started {
                    return (false, false);
                }
                let dt = consume_delay(delay_s, dt_s);
                if dt <= 0.0 {
                    return (false, false);
                }
                let mut all_settled = true;
                let mut any_moved = false;
                for s in axes.iter_mut() {
                    let prev = s.value;
                    if !s.step(spec, dt) {
                        all_settled = false;
                    }
                    if s.value.to_bits() != prev.to_bits() {
                        any_moved = true;
                    }
                }
                (all_settled, all_settled || any_moved)
            }
            Self::Timed {
                timer,
                just_started,
                ..
            } => {
                if pref.is_reduced() && timer.reduced_motion_instant {
                    timer.snap_to_target();
                    *just_started = false;
                    return (true, true);
                }
                if *just_started {
                    return (false, false);
                }
                let before = timer.progress();
                let settled = timer.step(dt_s, pref);
                (settled, settled || timer.progress().to_bits() != before.to_bits())
            }
        }
    }
}

#[inline]
fn consume_delay(delay_s: &mut f32, dt_s: f32) -> f32 {
    if !(dt_s.is_finite() && dt_s > 0.0) {
        return 0.0;
    }
    if *delay_s <= 0.0 {
        return dt_s;
    }
    if dt_s <= *delay_s {
        *delay_s -= dt_s;
        0.0
    } else {
        let rem = dt_s - *delay_s;
        *delay_s = 0.0;
        rem
    }
}
