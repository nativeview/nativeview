//! CSS Animations / Web Animations timing model ([`AnimationTiming`]): delay, fractional and
//! infinite iteration counts, direction, and fill mode resolved to a keyframe-space progress.
//!
//! Times are `f64` seconds so an infinite animation keeps sub-frame precision indefinitely
//! (an `f32` clock stops advancing by a 120 Hz frame after about a day and a half).

use super::{AnimationDirection, AnimationFillMode};

/// Timing parameters of one animation, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationTiming {
    /// Length of one cycle (`>= 0`).
    pub duration_s: f64,
    /// Wait before the first cycle (`>= 0`).
    pub delay_s: f64,
    /// Cycle count (`>= 0`, `f64::INFINITY` = forever).
    pub iterations: f64,
    /// Cycle direction.
    pub direction: AnimationDirection,
    /// Fill behaviour.
    pub fill_mode: AnimationFillMode,
}

impl AnimationTiming {
    #[inline]
    fn duration(&self) -> f64 {
        if self.duration_s.is_finite() { self.duration_s.max(0.0) } else { 0.0 }
    }

    #[inline]
    fn delay(&self) -> f64 {
        if self.delay_s.is_finite() { self.delay_s.max(0.0) } else { 0.0 }
    }

    #[inline]
    fn iterations(&self) -> f64 {
        if self.iterations.is_nan() { 0.0 } else { self.iterations.max(0.0) }
    }

    /// Whether the animation repeats forever.
    #[inline]
    pub fn is_infinite(&self) -> bool {
        self.iterations().is_infinite()
    }

    /// Duration of all cycles together (`f64::INFINITY` for an infinite count).
    #[inline]
    pub fn active_duration_s(&self) -> f64 {
        let (d, n) = (self.duration(), self.iterations());
        if d == 0.0 || n == 0.0 { 0.0 } else { d * n }
    }

    /// Time after which the animation has no further visual change (`f64::INFINITY` when it
    /// repeats forever).
    #[inline]
    pub fn end_s(&self) -> f64 {
        self.delay() + self.active_duration_s()
    }

    /// Whether the clock at `t_s` is past the last cycle (the pose no longer changes).
    #[inline]
    pub fn is_finished(&self, t_s: f64) -> bool {
        t_s >= self.end_s()
    }

    /// Keyframe-space progress (`0.0..=1.0`) at local time `t_s` (seconds since the animation
    /// started, including its delay), or `None` when the animation has no effect at `t_s`
    /// (before the delay without backwards fill, after the end without forwards fill).
    pub fn progress_at(&self, t_s: f64) -> Option<f32> {
        let (d, n, delay) = (self.duration(), self.iterations(), self.delay());
        let ad = self.active_duration_s();
        let t = if t_s.is_nan() { 0.0 } else { t_s };
        let active = t - delay;
        let (overall, at_end) = if active < 0.0 {
            if !self.fill_mode.fills_backwards() {
                return None;
            }
            (0.0, false)
        } else if active < ad {
            (active / d, false)
        } else {
            if !self.fill_mode.fills_forwards() {
                return None;
            }
            (n, true)
        };
        // Infinite overall progress only happens for a zero-length infinite animation: its
        // iteration progress is the start of a cycle.
        let overall = if overall.is_finite() { overall } else { 0.0 };
        let mut simple = overall.fract();
        let mut iteration = overall.floor();
        if at_end && simple == 0.0 && n != 0.0 && overall != 0.0 {
            simple = 1.0;
            iteration -= 1.0;
        }
        let odd = iteration.rem_euclid(2.0) >= 1.0;
        let forward = match self.direction {
            AnimationDirection::Normal => true,
            AnimationDirection::Reverse => false,
            AnimationDirection::Alternate => !odd,
            AnimationDirection::AlternateReverse => odd,
        };
        Some((if forward { simple } else { 1.0 - simple }) as f32)
    }
}
