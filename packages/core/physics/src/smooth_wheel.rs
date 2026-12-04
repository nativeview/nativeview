//! Closed-form exponential smoothing for discrete mouse-wheel detents ([`SmoothWheelSpec`]).

use crate::positive_or;

/// Default remaining distance threshold (logical px) below which smooth wheel snaps to target.
pub const DEFAULT_SMOOTH_WHEEL_EPS: f32 = 0.25;

/// Exponential easing parameters (`alpha = 1 - exp(-dt / tau_s)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothWheelSpec {
    /// Exponential smoothing time constant in seconds (`<= 0.0` snaps instantaneously).
    pub tau_s: f32,
    /// Remaining distance threshold below which `step` snaps to `target` and settles.
    pub stop_eps: f32,
}

impl Default for SmoothWheelSpec {
    #[inline]
    fn default() -> Self {
        Self::default_smooth()
    }
}

impl SmoothWheelSpec {
    /// Creates a [`SmoothWheelSpec`] with time constant `tau_s` and settle threshold `stop_eps`.
    #[inline]
    pub const fn new(tau_s: f32, stop_eps: f32) -> Self {
        Self { tau_s, stop_eps }
    }

    /// Apple-tuned smooth wheel preset (`tau_s = 0.045s`).
    #[inline]
    pub const fn apple() -> Self {
        Self::new(0.045, DEFAULT_SMOOTH_WHEEL_EPS)
    }

    /// Windows-tuned smooth wheel preset (`tau_s = 0.060s`).
    #[inline]
    pub const fn windows() -> Self {
        Self::new(0.060, DEFAULT_SMOOTH_WHEEL_EPS)
    }

    /// Android / Linux default smooth wheel preset (`tau_s = 0.050s`).
    #[inline]
    pub const fn default_smooth() -> Self {
        Self::new(0.050, DEFAULT_SMOOTH_WHEEL_EPS)
    }

    /// Instantaneous wheel preset (`tau_s = 0.0`, snaps immediately to `target`).
    #[inline]
    pub const fn instant() -> Self {
        Self::new(0.0, DEFAULT_SMOOTH_WHEEL_EPS)
    }

    /// Advances `pos` toward `target` by `dt_s` seconds using closed-form exponential smoothing.
    ///
    /// Returns `(next_pos, settled)`.
    #[inline]
    pub fn step(self, pos: f32, target: f32, dt_s: f32) -> (f32, bool) {
        if !target.is_finite() {
            return (0.0, true);
        }
        if !pos.is_finite() {
            return (target, true);
        }
        let eps = positive_or(self.stop_eps, DEFAULT_SMOOTH_WHEEL_EPS);
        if !self.tau_s.is_finite() || self.tau_s <= 0.0 {
            return (target, true);
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
            let settled = (target - pos).abs() < eps;
            return (if settled { target } else { pos }, settled);
        }
        let tau = f64::from(self.tau_s);
        let alpha = -(-f64::from(dt_s) / tau).exp_m1();
        let next = (f64::from(pos) + (f64::from(target) - f64::from(pos)) * alpha) as f32;
        let ulp_tol = eps.max(target.abs() * f32::EPSILON * 4.0);
        let ulp_stalled = next == pos && (target - pos).abs() <= ulp_tol;
        if !next.is_finite() || (target - next).abs() < eps || ulp_stalled {
            (target, true)
        } else {
            (next, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_wheel_is_step_size_invariant_and_converges() {
        let spec = SmoothWheelSpec::apple();
        let mut fine = 0.0_f32;
        for _ in 0..4 {
            let (next, _) = spec.step(fine, 120.0, 0.016);
            fine = next;
        }
        let (coarse, _) = spec.step(0.0, 120.0, 0.064);
        assert!((fine - coarse).abs() < 1e-4);

        let mut pos = 0.0_f32;
        let mut settled = false;
        for _ in 0..200 {
            let (next, done) = spec.step(pos, 120.0, 1.0 / 60.0);
            pos = next;
            if done {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(pos, 120.0);
    }

    #[test]
    fn instant_wheel_snaps_immediately() {
        assert_eq!(SmoothWheelSpec::instant().step(0.0, 80.0, 0.001), (80.0, true));
    }
}
