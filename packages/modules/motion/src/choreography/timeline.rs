//! [`Timeline`]: animations of several [`MotionValue`]s on one schedule.

use nativeview_abi::{ColorRgba, DurationMs};
use nativeview_physics::EasingCurve;
use super::stagger::{stagger, StaggerFrom};
use crate::spring::MotionPreference;
use crate::value::{with_timing, with_delay, with_sequence, MotionAnimation, MotionValue, MAX_ANIMATION_NODES};

/// Typed destination of a timeline segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineValue {
    /// A numeric source.
    Scalar(MotionValue<f32>),
    /// A direct color source.
    Color(MotionValue<ColorRgba>),
}

/// One scheduled animation of a [`Timeline`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineSegment {
    /// The animated value.
    pub value: TimelineValue,
    /// Target tint for a color step.
    pub color: Option<ColorRgba>,
    /// Start time from [`Timeline::play`] (ms).
    pub start_ms: DurationMs,
    /// Duration (ms; `u32::MAX` for an infinite repeat).
    pub duration_ms: DurationMs,
    /// The animation.
    pub animation: MotionAnimation,
    /// Where the value rests after it, as scheduled.
    end_value: f32,
    /// The velocity it ends with (a contiguous next step of the value inherits it).
    end_velocity: f32,
}

impl TimelineSegment {
    /// End time (ms, saturating).
    #[inline]
    pub fn end_ms(&self) -> u32 {
        self.start_ms.raw().saturating_add(self.duration_ms.raw())
    }
}

/// Animations of several [`MotionValue`]s at fixed offsets: GSAP-style `to` (after everything
/// so far), `with` (together with the previous step), `at` (an absolute time), `wait`, and
/// `stagger_to`.
///
/// Durations are resolved when a step is added, by the same resolver that plays the animation
/// (a spring's settle time from the value and velocity it will start with), so the schedule is
/// exact for timing, decay, and spring steps alike. A value plays one step at a time: a step
/// scheduled while an earlier step of the same value still runs starts when that one ends.
///
/// [`Self::play`] starts every value at once with its steps folded into one
/// `with_delay` / `with_sequence` animation, so the whole timeline runs wherever motion values
/// run (native publish overrides, Skia, Web Animations with `delay`) without a per-frame driver.
/// For folds longer than [`MAX_ANIMATION_NODES`], the arena advances through as many parts
/// as the frame crosses before sampling downstream values. Replacing the animation drops its tail.
///
/// ```rust
/// use nativeview_motion::value::{with_spring, with_timing};
/// use nativeview_motion::{EasingCurve, MotionValues, SpringSpec, Timeline};
///
/// let values = MotionValues::new();
/// let (fade, lift, x) = (values.create(0.0), values.create(40.0), values.create(0.0));
/// let intro = Timeline::new()
///     .to(fade, with_timing(1.0, 200, EasingCurve::EaseOut))
///     .with(lift, with_timing(0.0, 300, EasingCurve::EaseOut))
///     .wait(50)
///     .to(x, with_timing(100.0, 100, EasingCurve::Linear))
///     .to(x, with_spring(0.0, SpringSpec::snappy()));
/// assert_eq!(intro.segments()[2].start_ms.raw(), 350);
/// intro.play();
/// while values.tick(1.0 / 120.0) {}
/// assert_eq!((fade.get(), lift.get(), x.get()), (1.0, 0.0, 0.0));
/// ```
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Timeline {
    segments: Vec<TimelineSegment>,
    cursor_ms: DurationMs,
    last_start_ms: DurationMs,
}

impl Timeline {
    /// An empty timeline.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Plays `animation` on `value` after everything scheduled so far.
    #[must_use]
    pub fn to(self, value: MotionValue<f32>, animation: MotionAnimation) -> Self {
        let at = self.cursor_ms.raw();
        self.schedule(at, TimelineValue::Scalar(value), animation, None)
    }

    /// Plays `animation` on `value` together with the previous step.
    #[must_use]
    pub fn with(self, value: MotionValue<f32>, animation: MotionAnimation) -> Self {
        let at = self.last_start_ms.raw();
        self.schedule(at, TimelineValue::Scalar(value), animation, None)
    }

    /// Plays `animation` on `value` at `offset_ms` from the start.
    #[must_use]
    pub fn at(self, offset_ms: u32, value: MotionValue<f32>, animation: MotionAnimation) -> Self {
        self.schedule(offset_ms, TimelineValue::Scalar(value), animation, None)
    }

    /// Animates a direct color source after the preceding steps.
    #[must_use]
    pub fn to_color(self, value: MotionValue<ColorRgba>, to: ColorRgba, ms: u32, easing: EasingCurve) -> Self {
        let at = self.cursor_ms.raw();
        self.at_color(at, value, to, ms, easing)
    }

    /// Animates a direct color source at an absolute offset.
    #[must_use]
    pub fn at_color(self, at: u32, value: MotionValue<ColorRgba>, to: ColorRgba, ms: u32, easing: EasingCurve) -> Self {
        self.schedule(at, TimelineValue::Color(value), with_timing(1.0, ms, easing), Some(to))
    }

    /// Moves the next [`Self::to`] `delay_ms` later.
    #[must_use]
    pub fn wait(mut self, delay_ms: u32) -> Self {
        self.cursor_ms = DurationMs(self.cursor_ms.raw().saturating_add(delay_ms));
        self
    }

    /// Plays `make(i)` on `values[i]` after everything scheduled so far, each item delayed by
    /// [`stagger`]`(delay_ms, i, values.len(), from)`.
    #[must_use]
    pub fn stagger_to(
        mut self,
        values: &[MotionValue<f32>],
        delay_ms: u32,
        from: StaggerFrom,
        make: impl Fn(usize) -> MotionAnimation,
    ) -> Self {
        let base = self.cursor_ms.raw();
        for (i, &value) in values.iter().enumerate() {
            let at = base.saturating_add(stagger(delay_ms, i, values.len(), from));
            self = self.schedule(at, TimelineValue::Scalar(value), make(i), None);
        }
        self.last_start_ms = DurationMs(base);
        self
    }

    /// The scheduled steps, in the order they were added.
    #[inline]
    pub fn segments(&self) -> &[TimelineSegment] {
        &self.segments
    }

    /// When the last step ends (or the last [`Self::wait`], if later), in ms.
    pub fn total_duration_ms(&self) -> u32 {
        self.segments.iter().map(TimelineSegment::end_ms).fold(self.cursor_ms.raw(), u32::max)
    }

    /// Starts every step at its offset from now, replacing whatever the values were doing.
    pub fn play(&self) {
        self.for_each_value(|value, steps| {
            let mut parts: Vec<(MotionAnimation, Option<ColorRgba>)> = Vec::new();
            let mut t = 0u32;
            for s in steps {
                let gap = s.start_ms.raw().saturating_sub(t);
                let step = if gap == 0 {
                    s.animation
                } else if s.animation.nodes().len() + 1 < MAX_ANIMATION_NODES {
                    with_delay(gap, s.animation)
                } else {
                    append(&mut parts, with_delay(gap, with_sequence([])));
                    s.animation
                };
                if s.color.is_some() {
                    parts.push((step, s.color));
                } else {
                    append(&mut parts, step);
                }
                t = s.end_ms();
            }
            match value {
                TimelineValue::Scalar(v) => v.animate_parts(parts),
                TimelineValue::Color(v) => v.animate_parts(parts),
            }
        });
    }

    /// Stops every value of the timeline where it is.
    pub fn stop(&self) {
        self.for_each_value(|value, _| match value {
            TimelineValue::Scalar(v) => v.cancel(),
            TimelineValue::Color(v) => v.cancel(),
        });
    }

    /// Calls `f` once per distinct value with its steps in start order.
    fn for_each_value(&self, mut f: impl FnMut(TimelineValue, &mut dyn Iterator<Item = &TimelineSegment>)) {
        for (i, s) in self.segments.iter().enumerate() {
            if self.segments[..i].iter().any(|p| p.value == s.value) {
                continue;
            }
            let mut steps: Vec<&TimelineSegment> = self.segments[i..].iter().filter(|p| p.value == s.value).collect();
            steps.sort_by_key(|p| p.start_ms);
            f(s.value, &mut steps.into_iter());
        }
    }

    fn schedule(mut self, at: u32, value: TimelineValue, animation: MotionAnimation, color: Option<ColorRgba>) -> Self {
        let previous = self.segments.iter().rev().find(|s| s.value == value);
        let (start_ms, from, velocity) = match previous {
            // A step right after the previous one continues with its velocity (as the folded
            // sequence plays it); after a gap the value rests.
            Some(p) => {
                let start_ms = at.max(p.end_ms());
                (start_ms, p.end_value, if start_ms == p.end_ms() { p.end_velocity } else { 0.0 })
            }
            None => (at, match value { TimelineValue::Scalar(v) => v.get(), TimelineValue::Color(_) => 0.0 }, 0.0),
        };
        let resolved = animation.start(from, velocity, MotionPreference::Full);
        let end = resolved.span(animation.root());
        let finite = end.duration_s.is_finite();
        let segment = TimelineSegment {
            value,
            color,
            start_ms: DurationMs(start_ms),
            duration_ms: DurationMs(ms(end.duration_s)),
            animation,
            end_value: if finite { end.end } else { from },
            end_velocity: if finite { end.end_velocity } else { 0.0 },
        };
        self.cursor_ms = DurationMs(self.cursor_ms.raw().max(segment.end_ms()));
        self.last_start_ms = DurationMs(start_ms);
        self.segments.push(segment);
        self
    }
}

/// Seconds to whole milliseconds (saturating; infinite durations become `u32::MAX`).
fn ms(s: f32) -> u32 {
    if s.is_nan() { 0 } else { (f64::from(s) * 1000.0).round() as u32 }
}

/// Appends `step` to the last part when the fold fits, else starts a new part.
fn append(parts: &mut Vec<(MotionAnimation, Option<ColorRgba>)>, step: MotionAnimation) {
    match parts.last_mut() {
        Some((last, None)) if last.nodes().len() + step.nodes().len() < MAX_ANIMATION_NODES => {
            *last = with_sequence([*last, step]);
        }
        _ => parts.push((step, None)),
    }
}
