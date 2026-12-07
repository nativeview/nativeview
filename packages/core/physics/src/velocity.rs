//! Zero-allocation `Copy` exponential moving average (EMA) gesture velocity tracker
//! ([`VelocityTracker`], [`VelocityTrackerConfig`]).

use crate::positive_or;

/// Monotonic millisecond duration or timestamp used by [`VelocityTracker`] and
/// [`VelocityTrackerConfig`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct VelocityMs(pub u64);

impl VelocityMs {
    /// Wraps a raw millisecond value.
    #[inline]
    pub const fn new(ms: u64) -> Self {
        Self(ms)
    }

    /// Returns the underlying millisecond value as `u64`.
    #[inline]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Configuration for [`VelocityTracker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VelocityTrackerConfig {
    /// EMA blending factor for new samples in `(0.0, 1.0]` (`v = alpha * inst + (1 - alpha) * v`).
    pub alpha: f32,
    /// Pause duration in milliseconds beyond which stored velocity resets to `0.0`.
    pub pause_reset_ms: VelocityMs,
    /// Minimum `dt_ms` floor when consecutive samples share a timestamp (`0` ignores `dt_ms == 0`
    /// samples; positive values floor small deltas to `min_dt_ms` for pointer-event drags).
    pub min_dt_ms: VelocityMs,
    /// Symmetric velocity clamp (`[-max_velocity, max_velocity]`, units/sec).
    pub max_velocity: f32,
}

impl VelocityTrackerConfig {
    /// Scroll-gesture velocity tracking preset (`alpha = 0.7`, `pause_reset_ms = 80`,
    /// `min_dt_ms = 0`, `max_velocity = 6000.0`).
    pub const SCROLL: Self = Self {
        alpha: 0.7,
        pause_reset_ms: VelocityMs(80),
        min_dt_ms: VelocityMs(0),
        max_velocity: 6000.0,
    };

    /// Pointer/sheet drag velocity tracking preset (`alpha = 0.7`, `pause_reset_ms = 100`,
    /// `min_dt_ms = 8`, `max_velocity = 6000.0`).
    pub const DRAG: Self = Self {
        alpha: 0.7,
        pause_reset_ms: VelocityMs(100),
        min_dt_ms: VelocityMs(8),
        max_velocity: 6000.0,
    };
}

impl Default for VelocityTrackerConfig {
    #[inline]
    fn default() -> Self {
        Self::SCROLL
    }
}

/// Zero-allocation `Copy` EMA velocity estimator for scroll and pointer drags.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VelocityTracker {
    config: VelocityTrackerConfig,
    velocity: f32,
    last_ms: Option<VelocityMs>,
}

impl Default for VelocityTracker {
    #[inline]
    fn default() -> Self {
        Self::new(VelocityTrackerConfig::default())
    }
}

impl VelocityTracker {
    /// Creates a fresh idle tracker with `config`.
    #[inline]
    pub const fn new(config: VelocityTrackerConfig) -> Self {
        Self {
            config,
            velocity: 0.0,
            last_ms: None,
        }
    }

    /// Creates a tracker seeded with an existing `velocity` estimate (for stateless EMA updates).
    /// Non-finite seeds are sanitized to `0.0`.
    #[inline]
    pub const fn with_velocity(config: VelocityTrackerConfig, velocity: f32) -> Self {
        Self {
            config,
            velocity: if velocity.is_finite() { velocity } else { 0.0 },
            last_ms: None,
        }
    }

    /// Begins a new gesture at `now_ms`, clearing any prior velocity.
    #[inline]
    pub fn start(&mut self, now_ms: u64) {
        self.velocity = 0.0;
        self.last_ms = Some(VelocityMs(now_ms));
    }

    /// Records a displacement `delta` that occurred over `dt_ms` milliseconds.
    #[inline]
    pub fn record_dt(&mut self, delta: f32, dt_ms: u64) {
        if !delta.is_finite() {
            return;
        }
        let min_dt_ms = self.config.min_dt_ms.0;
        let pause_reset_ms = self.config.pause_reset_ms.0;
        let effective_dt_ms = if dt_ms == 0 {
            if min_dt_ms == 0 {
                return;
            }
            min_dt_ms
        } else if dt_ms > pause_reset_ms {
            self.velocity = 0.0;
            return;
        } else {
            dt_ms.max(min_dt_ms)
        };

        let max_v = f64::from(positive_or(self.config.max_velocity, 6000.0));
        let alpha = f64::from(sanitize_alpha(self.config.alpha));
        let dt_s = (effective_dt_ms as f64) * 0.001;
        let inst = (f64::from(delta) / dt_s).clamp(-max_v, max_v);
        let next = if !self.velocity.is_finite() || self.velocity == 0.0 {
            inst
        } else {
            (alpha * inst + (1.0 - alpha) * f64::from(self.velocity)).clamp(-max_v, max_v)
        };
        self.velocity = next as f32;
    }

    /// Records a displacement `delta` observed at monotonic timestamp `now_ms`.
    /// Backward timestamps (`now_ms < prev_ms`) are ignored without mutating state.
    #[inline]
    pub fn record_at(&mut self, delta: f32, now_ms: u64) {
        match self.last_ms {
            Some(prev_ms) => {
                let Some(dt_ms) = now_ms.checked_sub(prev_ms.0) else {
                    return;
                };
                self.last_ms = Some(VelocityMs(now_ms));
                self.record_dt(delta, dt_ms);
            }
            None => {
                self.last_ms = Some(VelocityMs(now_ms));
            }
        }
    }

    /// Returns the current estimated velocity (units/sec).
    #[inline]
    pub const fn velocity(&self) -> f32 {
        self.velocity
    }

    /// Returns the release velocity at `now_ms`, zeroing it if idle longer than `pause_reset_ms`.
    #[inline]
    pub const fn velocity_at(&self, now_ms: u64) -> f32 {
        match self.last_ms {
            Some(prev_ms) if now_ms.saturating_sub(prev_ms.0) > self.config.pause_reset_ms.0 => {
                0.0
            }
            _ => self.velocity,
        }
    }

    /// Returns the last recorded monotonic timestamp, if any.
    #[inline]
    pub const fn last_timestamp_ms(&self) -> Option<u64> {
        match self.last_ms {
            Some(ms) => Some(ms.0),
            None => None,
        }
    }

    /// Resets velocity and timestamp state to idle.
    #[inline]
    pub fn reset(&mut self) {
        self.velocity = 0.0;
        self.last_ms = None;
    }
}

#[inline]
fn sanitize_alpha(alpha: f32) -> f32 {
    if alpha.is_finite() && alpha > 0.0 {
        alpha.min(1.0)
    } else {
        0.7
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ema_blending_pause_reset_and_clamp_match_scroll_semantics() {
        let mut t = VelocityTracker::new(VelocityTrackerConfig::SCROLL);
        // dt_ms == 0 is ignored under SCROLL config.
        t.record_dt(20.0, 0);
        assert_eq!(t.velocity(), 0.0);

        // First valid sample seeds directly without blending with 0.
        t.record_dt(16.0, 16);
        assert!((t.velocity() - 1000.0).abs() < 1e-3);

        // Second sample blends 0.7 * inst + 0.3 * prev.
        t.record_dt(32.0, 16);
        let expected = 0.7 * 2000.0 + 0.3 * 1000.0;
        assert!((t.velocity() - expected).abs() < 1e-2);

        // Pause beyond 80ms resets velocity to 0.
        t.record_dt(10.0, 81);
        assert_eq!(t.velocity(), 0.0);

        // Velocity clamps symmetrically.
        t.record_dt(1000.0, 1);
        assert_eq!(t.velocity(), 6000.0);
    }

    #[test]
    fn record_at_and_velocity_at_handle_same_ms_drag_and_pause() {
        let mut t = VelocityTracker::new(VelocityTrackerConfig::DRAG);
        t.start(1000);
        // Same-millisecond event under DRAG floors dt to min_dt_ms = 8ms.
        t.record_at(40.0, 1000);
        assert!((t.velocity() - 5000.0).abs() < 1e-2);
        assert!((t.velocity_at(1050) - 5000.0).abs() < 1e-2);
        // Idle past 100ms zeroes release velocity.
        assert_eq!(t.velocity_at(1150), 0.0);
        t.reset();
        assert_eq!(t.velocity(), 0.0);
        assert_eq!(t.last_timestamp_ms(), None);
    }
}
