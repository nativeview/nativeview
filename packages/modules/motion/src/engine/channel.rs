//! One animated channel ([`ChannelAnim`]): a velocity-preserving closed-form spring or an eased
//! [`TimedTransition`] over any [`ChannelValue`] (`f32`, premultiplied [`ColorRgba`],
//! 7-axis [`Transform2D`]), with zero allocations.

use core::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::ColorRgba;
use nativeview_physics::EasingCurve;
use nativeview_tables::tables::{BackfaceVisibility, TransformStyle};
use nativeview_tables::transform::Transform2D;

use crate::clock::TimedTransition;
use crate::interpolate::{lerp_color_rgba, lerp_f32, lerp_transform_2d};
use crate::spring::{MotionPreference, SpringSpec, SpringState};
use crate::table::TransitionSpec;

static NEXT_TRACK_GEN: AtomicU32 = AtomicU32::new(1);

/// Returns a non-zero monotonic generation ID for compositor-offloaded animation tracks.
#[inline]
pub(crate) fn next_track_generation() -> u32 {
    let g = NEXT_TRACK_GEN.fetch_add(1, Ordering::Relaxed);
    if g == 0 {
        NEXT_TRACK_GEN.fetch_add(1, Ordering::Relaxed).max(1)
    } else {
        g
    }
}

/// A value one [`ChannelAnim`] can animate: decomposes into independent spring axes and
/// interpolates linearly for eased timed transitions.
pub trait ChannelValue: Copy + PartialEq {
    /// Fixed-size spring axis array (`[SpringState; N]`).
    type Springs: Copy + core::fmt::Debug + AsRef<[SpringState]> + AsMut<[SpringState]>;

    /// Builds resting-velocity spring axes starting at `from` and targeting `to`.
    fn springs_between(from: Self, to: Self) -> Self::Springs;
    /// Retargets every axis toward `to`, keeping each axis' live value and velocity.
    fn retarget_springs(springs: &mut Self::Springs, to: Self);
    /// Reassembles the in-flight value from spring axes.
    fn from_springs(springs: &Self::Springs) -> Self;
    /// Interpolates `from -> to` at eased progress `t`.
    fn lerp(from: Self, to: Self, t: f32) -> Self;
    /// Whether `a` and `b` differ beyond the per-type tolerance.
    fn differs(a: Self, b: Self) -> bool;
    /// Whether `target` can be animated toward (non-finite scalars cannot).
    #[inline]
    fn is_valid_target(self) -> bool {
        true
    }
}

impl ChannelValue for f32 {
    type Springs = [SpringState; 1];

    #[inline]
    fn springs_between(from: Self, to: Self) -> Self::Springs {
        [SpringState::new(from, to)]
    }
    #[inline]
    fn retarget_springs(springs: &mut Self::Springs, to: Self) {
        springs[0].retarget(to);
    }
    #[inline]
    fn from_springs(springs: &Self::Springs) -> Self {
        springs[0].value
    }
    #[inline]
    fn lerp(from: Self, to: Self, t: f32) -> Self {
        lerp_f32(from, to, t)
    }
    #[inline]
    fn differs(a: Self, b: Self) -> bool {
        (a - b).abs() > 1e-4
    }
    #[inline]
    fn is_valid_target(self) -> bool {
        self.is_finite()
    }
}

#[inline]
fn color_to_premul(c: ColorRgba) -> [f32; 4] {
    let a = f32::from(c.a) / 255.0;
    [f32::from(c.r) * a, f32::from(c.g) * a, f32::from(c.b) * a, a * 255.0]
}

impl ChannelValue for ColorRgba {
    type Springs = [SpringState; 4];

    #[inline]
    fn springs_between(from: Self, to: Self) -> Self::Springs {
        let (src, dst) = (color_to_premul(from), color_to_premul(to));
        core::array::from_fn(|i| SpringState::new(src[i], dst[i]))
    }
    #[inline]
    fn retarget_springs(springs: &mut Self::Springs, to: Self) {
        let dst = color_to_premul(to);
        for (s, d) in springs.iter_mut().zip(dst) {
            s.retarget(d);
        }
    }
    #[inline]
    fn from_springs(springs: &Self::Springs) -> Self {
        let a_255 = springs[3].value.clamp(0.0, 255.0);
        let a = a_255 / 255.0;
        if a <= 1e-4 {
            return ColorRgba::TRANSPARENT;
        }
        let ch = |i: usize| (springs[i].value / a).round().clamp(0.0, 255.0) as u8;
        ColorRgba::rgba(ch(0), ch(1), ch(2), a_255.round() as u8)
    }
    #[inline]
    fn lerp(from: Self, to: Self, t: f32) -> Self {
        lerp_color_rgba(from, to, t)
    }
    #[inline]
    fn differs(a: Self, b: Self) -> bool {
        a != b
    }
}

#[inline]
fn tf_to_axes(tf: &Transform2D) -> [f32; 15] {
    [
        tf.translate_x,
        tf.translate_y,
        tf.scale_x,
        tf.scale_y,
        tf.rotate_deg,
        tf.origin_x,
        tf.origin_y,
        tf.rotate_x,
        tf.rotate_y,
        tf.translate_z,
        tf.perspective,
        tf.perspective_origin_x,
        tf.perspective_origin_y,
        tf.skew_x,
        tf.skew_y,
    ]
}

/// 15-axis 2D/3D spring state carrying the target's discrete `transform_style` and
/// `backface_visibility` so `preserve-3d` and `backface-hidden` remain active mid-flight.
#[derive(Debug, Clone, Copy)]
pub struct TransformSprings {
    axes: [SpringState; 15],
    transform_style: TransformStyle,
    backface_visibility: BackfaceVisibility,
}

impl AsRef<[SpringState]> for TransformSprings {
    #[inline]
    fn as_ref(&self) -> &[SpringState] {
        &self.axes
    }
}

impl AsMut<[SpringState]> for TransformSprings {
    #[inline]
    fn as_mut(&mut self) -> &mut [SpringState] {
        &mut self.axes
    }
}

impl ChannelValue for Transform2D {
    type Springs = TransformSprings;

    #[inline]
    fn springs_between(from: Self, to: Self) -> Self::Springs {
        let mut src = tf_to_axes(&from);
        let dst = tf_to_axes(&to);
        // Avoid springing perspective across 0 (disabling/enabling perspective snaps to the active distance).
        if (from.perspective <= 0.0) != (to.perspective <= 0.0) {
            src[10] = dst[10];
        }
        TransformSprings {
            axes: core::array::from_fn(|i| SpringState::new(src[i], dst[i])),
            transform_style: to.transform_style,
            backface_visibility: to.backface_visibility,
        }
    }
    #[inline]
    fn retarget_springs(springs: &mut Self::Springs, to: Self) {
        let dst = tf_to_axes(&to);
        for (i, (s, d)) in springs.axes.iter_mut().zip(dst).enumerate() {
            if i == 10 && ((s.value <= 0.0) != (d <= 0.0)) {
                *s = SpringState::new(d, d);
            } else {
                s.retarget(d);
            }
        }
        springs.transform_style = to.transform_style;
        springs.backface_visibility = to.backface_visibility;
    }
    #[inline]
    fn from_springs(s: &Self::Springs) -> Self {
        let a = &s.axes;
        let persp = if a[10].target <= 0.0 {
            0.0
        } else {
            a[10].value.max(1.0)
        };
        Transform2D {
            translate_x: a[0].value,
            translate_y: a[1].value,
            scale_x: a[2].value,
            scale_y: a[3].value,
            rotate_deg: a[4].value,
            origin_x: a[5].value.clamp(0.0, 1.0),
            origin_y: a[6].value.clamp(0.0, 1.0),
            rotate_x: a[7].value,
            rotate_y: a[8].value,
            translate_z: a[9].value,
            perspective: persp,
            perspective_origin_x: a[11].value.clamp(0.0, 1.0),
            perspective_origin_y: a[12].value.clamp(0.0, 1.0),
            skew_x: a[13].value,
            skew_y: a[14].value,
            transform_style: s.transform_style,
            backface_visibility: s.backface_visibility,
        }
    }
    #[inline]
    fn lerp(from: Self, to: Self, t: f32) -> Self {
        lerp_transform_2d(&from, &to, t)
    }
    #[inline]
    fn differs(a: Self, b: Self) -> bool {
        tf_to_axes(&a).iter().zip(tf_to_axes(&b)).any(|(x, y)| (x - y).abs() > 1e-4)
    }
    #[inline]
    fn is_valid_target(self) -> bool {
        tf_to_axes(&self).iter().all(|v| v.is_finite())
    }
}

#[derive(Debug, Clone, Copy)]
enum Kind<V: ChannelValue> {
    Spring {
        spec: SpringSpec,
        springs: V::Springs,
        initial_springs: V::Springs,
        from: V,
        target: V,
        delay_s: f32,
        initial_delay_s: f32,
        elapsed_s: f32,
        reduced_motion_instant: bool,
    },
    Timed {
        from: V,
        to: V,
        timer: TimedTransition,
    },
}

/// One in-flight channel animation.
///
/// Springs keep each axis' live value and velocity when retargeted mid-flight; eased transitions
/// restart from the currently painted value. A freshly started or retargeted channel does not
/// advance until [`Self::clear_just_started`] runs, so its starting value is presented for one
/// frame before the first step (hosts that present synchronously clear it right away).
#[derive(Debug, Clone, Copy)]
pub struct ChannelAnim<V: ChannelValue> {
    kind: Kind<V>,
    generation: u32,
    just_started: bool,
}

/// Scalar channel (`opacity`, `border_radius`, one layout-rect axis).
pub type ScalarAnim = ChannelAnim<f32>;
/// Premultiplied RGBA color channel (`background`, `border_color`, `text_color`).
pub type ColorAnim = ChannelAnim<ColorRgba>;
/// 7-axis 2D transform channel.
pub type TransformAnim = ChannelAnim<Transform2D>;

impl<V: ChannelValue> ChannelAnim<V> {
    /// Starts an animation from `current` toward `target` under `spec`, or retargets `existing`.
    ///
    /// A spring retargeting an in-flight spring keeps its live value and velocity; anything else
    /// starts from `current`. Returns `None` when nothing needs animating: invalid target,
    /// reduced-motion instant snap, already at rest, or a zero-length transition.
    pub fn start_or_retarget(
        existing: Option<Self>,
        current: V,
        target: V,
        spec: &TransitionSpec,
        pref: MotionPreference,
    ) -> Option<Self> {
        if !target.is_valid_target() || (pref.is_reduced() && spec.reduced_motion_instant) {
            return None;
        }
        let from = if current.is_valid_target() { current } else { target };
        let kind = if let EasingCurve::Spring(raw) = spec.easing {
            let spring = SpringSpec::new(raw.stiffness, raw.damping, raw.mass);
            let springs = match existing {
                Some(Self { kind: Kind::Spring { mut springs, .. }, .. }) => {
                    V::retarget_springs(&mut springs, target);
                    springs
                }
                _ => V::springs_between(from, target),
            };
            let delay_s = spec.delay_s().max(0.0);
            if springs.as_ref().iter().all(|s| s.is_settled(&spring)) {
                return None;
            }
            let start_val = V::from_springs(&springs);
            Kind::Spring {
                spec: spring,
                springs,
                initial_springs: springs,
                from: start_val,
                target,
                delay_s,
                initial_delay_s: delay_s,
                elapsed_s: 0.0,
                reduced_motion_instant: spec.reduced_motion_instant,
            }
        } else {
            if !V::differs(from, target) {
                return None;
            }
            let mut timer = TimedTransition::new(0.0, 1.0, spec);
            if timer.step(0.0, pref) {
                return None;
            }
            Kind::Timed { from, to: target, timer }
        };
        Some(Self { kind, generation: next_track_generation(), just_started: true })
    }

    /// The value to present this frame.
    #[inline]
    pub fn current(&self) -> V {
        match &self.kind {
            Kind::Spring { spec, springs, target, .. } => spring_current(spec, springs, *target),
            Kind::Timed { from, to, timer } => V::lerp(*from, *to, timer.progress()),
        }
    }

    /// Target value this channel is animating toward.
    #[inline]
    pub fn target(&self) -> V {
        match &self.kind {
            Kind::Spring { target, .. } => *target,
            Kind::Timed { to, .. } => *to,
        }
    }

    /// Normalized progress in `0.0..=1.0` for timed transitions (or spring convergence estimate).
    #[inline]
    pub fn progress(&self) -> f32 {
        match &self.kind {
            Kind::Timed { timer, .. } => timer.progress().clamp(0.0, 1.0),
            Kind::Spring { spec, springs, .. } => {
                let s = springs.as_ref();
                if s.is_empty() {
                    return 1.0;
                }
                let settled = s.iter().filter(|st| st.is_settled(spec)).count() as f32;
                (settled / s.len() as f32).clamp(0.05, 1.0)
            }
        }
    }

    /// Monotonic generation ID bumped on every start or retarget.
    #[inline]
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Starting value at the last start or retarget.
    #[inline]
    pub fn from_value(&self) -> V {
        match &self.kind {
            Kind::Spring { from, .. } => *from,
            Kind::Timed { from, .. } => *from,
        }
    }

    /// Initial delay in milliseconds.
    #[inline]
    pub fn delay_ms(&self) -> f32 {
        match &self.kind {
            Kind::Spring { initial_delay_s, .. } => *initial_delay_s * 1000.0,
            Kind::Timed { timer, .. } => timer.delay_s * 1000.0,
        }
    }

    /// Elapsed time in milliseconds since start or retarget.
    #[inline]
    pub fn elapsed_ms(&self) -> f32 {
        match &self.kind {
            Kind::Spring { elapsed_s, .. } => *elapsed_s * 1000.0,
            Kind::Timed { timer, .. } => timer.elapsed_s * 1000.0,
        }
    }

    /// Timed transition parameters `(duration_ms, easing)`, or `None` for springs.
    #[inline]
    pub fn timed_params(&self) -> Option<(f32, EasingCurve)> {
        match &self.kind {
            Kind::Timed { timer, .. } => Some((timer.duration_s * 1000.0, timer.easing)),
            Kind::Spring { .. } => None,
        }
    }

    /// Spring parameters `(spec, initial_springs_at_start)`, or `None` for timed transitions.
    #[inline]
    pub fn spring_params(&self) -> Option<(SpringSpec, &[SpringState])> {
        match &self.kind {
            Kind::Spring { spec, initial_springs, .. } => Some((*spec, initial_springs.as_ref())),
            Kind::Timed { .. } => None,
        }
    }

    /// Remaining time until this channel settles, in milliseconds (at least `1` while active).
    #[inline]
    pub fn remaining_ms(&self) -> u32 {
        let rem_s = match &self.kind {
            Kind::Timed { timer, .. } => (timer.delay_s + timer.duration_s - timer.elapsed_s).max(0.0),
            Kind::Spring { spec, springs, delay_s, .. } => {
                let settle_s = springs
                    .as_ref()
                    .iter()
                    .fold(0.0f32, |m, s| m.max(s.settle_duration_s(spec)));
                (*delay_s + settle_s).max(0.0)
            }
        };
        (rem_s * 1000.0).ceil().clamp(1.0, u32::MAX as f32) as u32
    }

    /// The live spring axes (value and velocity per axis), or `None` for eased transitions.
    #[inline]
    pub fn springs(&self) -> Option<&[SpringState]> {
        match &self.kind {
            Kind::Spring { springs, .. } => Some(springs.as_ref()),
            Kind::Timed { .. } => None,
        }
    }

    /// Allows the next [`Self::step`] to advance after the starting value was presented.
    #[inline]
    pub fn clear_just_started(&mut self) {
        self.just_started = false;
    }

    /// Advances by `dt_s` seconds (delay first); returns `(settled, presented_value_changed)`.
    /// Under reduced motion, channels whose spec asks for an instant snap jump to their target.
    pub fn step(&mut self, dt_s: f32, pref: MotionPreference) -> (bool, bool) {
        let instant = pref.is_reduced()
            && match &self.kind {
                Kind::Spring { reduced_motion_instant, .. } => *reduced_motion_instant,
                Kind::Timed { timer, .. } => timer.reduced_motion_instant,
            };
        if instant {
            match &mut self.kind {
                Kind::Spring { springs, delay_s, .. } => {
                    springs.as_mut().iter_mut().for_each(SpringState::snap_to_target);
                    *delay_s = 0.0;
                }
                Kind::Timed { timer, .. } => timer.snap_to_target(),
            }
            self.just_started = false;
            return (true, true);
        }
        if self.just_started {
            return (false, false);
        }
        match &mut self.kind {
            Kind::Spring { spec, springs, target, delay_s, elapsed_s, .. } => {
                if dt_s.is_finite() && dt_s > 0.0 {
                    *elapsed_s += dt_s;
                }
                let dt = consume_delay(delay_s, dt_s);
                if dt <= 0.0 {
                    return (false, false);
                }
                let before = spring_current(spec, springs, *target);
                let mut settled = true;
                for s in springs.as_mut() {
                    settled &= s.step(spec, dt);
                }
                (settled, settled || spring_current(spec, springs, *target) != before)
            }
            Kind::Timed { from, to, timer } => {
                let before = V::lerp(*from, *to, timer.progress());
                let settled = timer.step(dt_s, pref);
                (settled, settled || V::lerp(*from, *to, timer.progress()) != before)
            }
        }
    }
}

impl ScalarAnim {
    /// Shifts the current value and target by finite `delta` without resetting elapsed progress,
    /// delay, or spring velocity (scroll-only anchor updates).
    #[inline]
    pub fn shift_by(&mut self, delta: f32) {
        if !(delta.is_finite() && delta != 0.0) {
            return;
        }
        match &mut self.kind {
            Kind::Spring { springs, target, .. } => {
                springs[0].value += delta;
                springs[0].target += delta;
                *target += delta;
            }
            Kind::Timed { from, to, .. } => {
                *from += delta;
                *to += delta;
            }
        }
    }
}

#[inline]
fn spring_current<V: ChannelValue>(spec: &SpringSpec, springs: &V::Springs, target: V) -> V {
    if springs.as_ref().iter().all(|s| s.is_settled(spec)) {
        target
    } else {
        V::from_springs(springs)
    }
}

/// Consumes the remaining `delay_s` (always `>= 0`) from `dt_s`; returns the time left to step.
#[inline]
fn consume_delay(delay_s: &mut f32, dt_s: f32) -> f32 {
    if !(dt_s.is_finite() && dt_s > 0.0) {
        return 0.0;
    }
    let used = dt_s.min(*delay_s);
    *delay_s -= used;
    dt_s - used
}
