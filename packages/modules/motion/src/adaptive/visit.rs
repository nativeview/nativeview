//! A visit is resolved once, then shared by all the channels of a surface.

use nativeview_abi::DurationMs;

use super::{EasingCurve, MotionPreference, TransitionSpec, VisitDecaySpec, visit_decay_scale};

/// A decay curve with a hard cutoff. The cutoff wins even when it falls within
/// the curve's full visits. A cutoff of zero suppresses even the first intro.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisitDecayPolicy {
    /// Initial full visits, half life and floors for intermediate visits.
    pub curve: VisitDecaySpec,
    /// Last visit allowed to animate, inclusive.
    pub drop_after_visits: u32,
}

impl Default for VisitDecayPolicy {
    fn default() -> Self {
        Self::new(1, 8)
    }
}

impl VisitDecayPolicy {
    /// Uses the standard exponential curve between the two inclusive thresholds.
    pub const fn new(full_visits: u32, drop_after_visits: u32) -> Self {
        Self {
            curve: VisitDecaySpec {
                full_visits,
                ..VisitDecaySpec::STANDARD
            },
            drop_after_visits,
        }
    }

    /// Resolves the current visit without touching storage. Zero denotes the first visit.
    pub fn resolve(self, count: u32, preference: MotionPreference) -> VisitDecay {
        let count = count.max(1);
        let scale = if count > self.drop_after_visits {
            0.0
        } else {
            visit_decay_scale(count, self.curve, preference)
        };
        let min_ms = if self.curve.min_scale.is_finite() && self.curve.min_scale > 0.0 {
            self.curve.min_duration_ms
        } else {
            DurationMs::ZERO
        };
        VisitDecay { count, scale, min_ms }
    }
}

/// A copyable timing decision for one open. Reuse it across all intro channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisitDecay {
    count: u32,
    scale: f32,
    min_ms: DurationMs,
}

impl VisitDecay {
    /// One-based visit number.
    pub const fn count(self) -> u32 {
        self.count
    }

    /// Multiplier before rounding and the optional duration floor. Zero skips the intro.
    pub const fn scale(self) -> f32 {
        self.scale
    }

    /// Scales a duration in milliseconds, snapping invalid or nonpositive inputs to zero.
    /// The duration floor never lengthens a short animation.
    pub fn duration_ms(self, base_ms: impl Into<f64>) -> u32 {
        let base = base_ms.into();
        if self.scale <= 0.0 || !base.is_finite() || base <= 0.0 {
            return 0;
        }
        let scaled = (base * f64::from(self.scale)).round() as u32;
        scaled.max(self.min_ms.0).min(base.round() as u32)
    }
}

impl TransitionSpec {
    /// Applies a visit once to both the delay and the animation. Even spring
    /// drivers that ignore nominal durations snap when the intro is skipped.
    /// A spring without a nominal duration uses its natural settle time.
    /// The result always sets `reduced_motion_instant` to `true`.
    #[must_use]
    pub fn for_visit(mut self, visit: VisitDecay) -> Self {
        if let EasingCurve::Spring(spring) = self.easing
            && self.duration_ms.0 == 0
        {
            self.duration_ms = Self::spring(self.property, spring).duration_ms;
        }
        let ms = visit.duration_ms(self.duration_ms.0);
        if ms == 0 {
            return Self::new(self.property, 0);
        }
        self.reduced_motion_instant = true;
        self.delay_ms.0 = (f64::from(self.delay_ms.0) * f64::from(visit.scale)).round() as u32;
        if ms != self.duration_ms.0 {
            if let EasingCurve::Spring(spring) = self.easing {
                self.easing = EasingCurve::Spring(spring.retimed(self.duration_ms.0 as f32 / ms as f32));
            }
            self.duration_ms.0 = ms;
        }
        self
    }
}
