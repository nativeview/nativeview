//! Closed-form, unconditionally stable damped harmonic oscillator spring physics
//! ([`SpringSpec`], [`SpringState`]).
//!
//! All three physical damping regimes (under-damped, critically-damped, over-damped) are solved
//! analytically in `f64` so arbitrary frame deltas (`1ms`, `8.3ms`, `16.6ms`, or a `250ms` hitch)
//! never diverge, explode, or drift, while mid-flight [`SpringState::retarget`] preserves exact
//! live velocity.

use std::f64::consts::TAU;

use crate::{non_negative_or, positive_or};

/// Default positional threshold below which a spring is considered settled.
pub const DEFAULT_REST_DISPLACEMENT: f32 = 1e-3;
/// Default velocity threshold (units/sec) below which a spring is considered settled.
pub const DEFAULT_REST_VELOCITY: f32 = 1e-3;

const MIN_MASS: f64 = 1e-4;
const MIN_STIFFNESS: f64 = 1e-4;
const MIN_OMEGA: f64 = 1e-2;
const MAX_OMEGA: f64 = 1e18;
const MIN_RESPONSE_S: f64 = 0.01;
const MAX_RESPONSE_S: f64 = 600.0;
const MAX_DAMPING_RATIO: f64 = 1e10;
const CRITICAL_EPS: f64 = 1e-6;

/// Physical spring parameters for an interruptible damped harmonic oscillator.
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::{SpringSpec, SpringState};
///
/// let spec = SpringSpec::from_duration_bounce(0.35, 0.15);
/// let mut state = SpringState::new(0.0, 1.0);
/// while !state.step(&spec, 1.0 / 60.0) {}
/// assert_eq!(state.value, 1.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringSpec {
    /// Spring stiffness constant `k` (higher values snap faster).
    pub stiffness: f32,
    /// Viscous damping coefficient `c` (higher values reduce oscillation).
    pub damping: f32,
    /// Effective oscillator mass `m` (defaults to `1.0`).
    pub mass: f32,
    /// Positional tolerance below which the spring snaps to `target`.
    pub rest_displacement: f32,
    /// Velocity tolerance (units/sec) below which the spring snaps to `target`.
    pub rest_velocity: f32,
}

impl Default for SpringSpec {
    #[inline]
    fn default() -> Self {
        Self::snappy()
    }
}

impl SpringSpec {
    /// Creates a sanitized [`SpringSpec`] with default settle thresholds.
    #[inline]
    pub fn new(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness: positive_or(stiffness, 400.0),
            damping: non_negative_or(damping, 30.0),
            mass: positive_or(mass, 1.0),
            rest_displacement: DEFAULT_REST_DISPLACEMENT,
            rest_velocity: DEFAULT_REST_VELOCITY,
        }
    }

    /// Compile-time constructor for static/const spring presets using default rest thresholds.
    ///
    /// Invalid or non-finite values are still sanitized on evaluation by [`SpringState::step`].
    #[inline]
    pub const fn from_raw(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness,
            damping,
            mass,
            rest_displacement: DEFAULT_REST_DISPLACEMENT,
            rest_velocity: DEFAULT_REST_VELOCITY,
        }
    }

    /// Configures custom position and velocity settle thresholds.
    #[inline]
    pub fn with_rest_thresholds(mut self, displacement: f32, velocity: f32) -> Self {
        self.rest_displacement = positive_or(displacement, DEFAULT_REST_DISPLACEMENT);
        self.rest_velocity = positive_or(velocity, DEFAULT_REST_VELOCITY);
        self
    }

    /// Crisp, responsive UI spring (slight underdamping, `zeta ~ 0.75`).
    #[inline]
    pub const fn snappy() -> Self {
        Self::from_raw(400.0, 30.0, 1.0)
    }

    /// Smooth, low-overshoot spring for larger layout or sheet transitions (`zeta ~ 0.91`).
    #[inline]
    pub const fn gentle() -> Self {
        Self::from_raw(120.0, 20.0, 1.0)
    }

    /// Expressive, bouncy spring with pronounced overshoot (`zeta ~ 0.39`).
    #[inline]
    pub const fn bouncy() -> Self {
        Self::from_raw(320.0, 14.0, 1.0)
    }

    /// Fast, nearly critically damped spring with virtually zero overshoot (`zeta ~ 0.98`).
    #[inline]
    pub const fn stiff() -> Self {
        Self::from_raw(600.0, 48.0, 1.0)
    }

    /// Critically damped spring (`zeta = 1.0`, `mass = 1.0`) from natural angular frequency
    /// `omega` in rad/s (`stiffness = omega^2`, `damping = 2 * omega`, clamped to
    /// `[1e-2, 1e18]` so `stiffness` never overflows `f32` or underflows `MIN_STIFFNESS`).
    #[inline]
    pub fn from_omega(omega: f32) -> Self {
        let w = f64::from(positive_or(omega, 20.0)).clamp(MIN_OMEGA, MAX_OMEGA);
        Self {
            stiffness: (w * w) as f32,
            damping: (2.0 * w) as f32,
            mass: 1.0,
            rest_displacement: DEFAULT_REST_DISPLACEMENT,
            rest_velocity: DEFAULT_REST_VELOCITY,
        }
    }

    /// Parameterizes a unit-mass spring from dimensionless `damping_ratio` (`zeta`, where `1.0` is
    /// critically damped, `< 1.0` under-damped, `> 1.0` over-damped) and undamped natural period
    /// `response_s` in seconds (clamped to `[0.01, 600.0]`).
    #[inline]
    pub fn from_damping_ratio(damping_ratio: f32, response_s: f32) -> Self {
        let response = if response_s.is_finite() && response_s > 0.0 {
            f64::from(response_s).clamp(MIN_RESPONSE_S, MAX_RESPONSE_S)
        } else {
            0.35
        };
        let zeta = f64::from(non_negative_or(damping_ratio, 1.0)).min(MAX_DAMPING_RATIO);
        let omega0 = TAU / response;
        Self {
            stiffness: (omega0 * omega0) as f32,
            damping: (2.0 * zeta * omega0) as f32,
            mass: 1.0,
            rest_displacement: DEFAULT_REST_DISPLACEMENT,
            rest_velocity: DEFAULT_REST_VELOCITY,
        }
    }

    /// Apple SwiftUI-style intuitive spring parameterization:
    ///
    /// - `duration_s`: perceptual settle duration in seconds (clamped to `[0.01, 600.0]`).
    /// - `bounce`: bounciness in `[-1.0, 1.0]` (`0.0` = critically damped, `> 0.0` = underdamped
    ///   with overshoot, `< 0.0` = overdamped). Clamped internally to `[-0.95, 0.99]` so damping
    ///   stays strictly positive and finite.
    pub fn from_duration_bounce(duration_s: f32, bounce: f32) -> Self {
        let duration = if duration_s.is_finite() && duration_s > 0.0 {
            f64::from(duration_s).clamp(MIN_RESPONSE_S, MAX_RESPONSE_S)
        } else {
            0.35
        };
        let b = if bounce.is_finite() {
            f64::from(bounce).clamp(-0.95, 0.99)
        } else {
            0.0
        };
        let omega0 = TAU / duration;
        let stiffness = omega0 * omega0;
        let damping = if b >= 0.0 {
            2.0 * omega0 * (1.0 - b)
        } else {
            2.0 * omega0 / (1.0 + b)
        };
        Self {
            stiffness: stiffness as f32,
            damping: damping as f32,
            mass: 1.0,
            rest_displacement: DEFAULT_REST_DISPLACEMENT,
            rest_velocity: DEFAULT_REST_VELOCITY,
        }
    }

    /// Sanitized physical `(mass, stiffness, damping)` in `f64` — the single source every derived
    /// quantity and [`SpringState::step`] use (invalid/non-finite values fall back to
    /// [`SpringSpec::new`]'s [`SpringSpec::snappy`] defaults).
    #[inline]
    fn physical(&self) -> (f64, f64, f64) {
        (
            f64::from(positive_or(self.mass, 1.0)).max(MIN_MASS),
            f64::from(positive_or(self.stiffness, 400.0)).max(MIN_STIFFNESS),
            f64::from(non_negative_or(self.damping, 30.0)),
        )
    }

    /// Natural angular frequency `omega_0 = sqrt(stiffness / mass)` in rad/s.
    #[inline]
    pub fn angular_frequency(&self) -> f32 {
        let (m, k, _) = self.physical();
        (k / m).sqrt() as f32
    }

    /// Dimensionless damping ratio `zeta = damping / (2 * sqrt(stiffness * mass))`.
    /// `< 1` is underdamped, `== 1` is critically damped, `> 1` is overdamped.
    #[inline]
    pub fn damping_ratio(&self) -> f32 {
        let (m, k, c) = self.physical();
        (c / (2.0 * (k * m).sqrt())) as f32
    }

    /// Time in seconds for a step response envelope to stay within `0.1 %` (`1e-3`) of its
    /// target, continuous across all damping ratios `zeta` (including `zeta == 1`) and clamped
    /// to `[0.01, 10]`.
    pub fn settle_duration_s(&self) -> f32 {
        const LN_1E3: f64 = 6.907_755_278_982_137;
        const MIN_SECS: f64 = 0.01;
        const MAX_SECS: f64 = 10.0;
        let (m, k, c) = self.physical();
        let omega = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());
        if zeta <= 0.0 {
            return MAX_SECS as f32;
        }
        let max_tau = MAX_SECS * omega;
        let tau = if zeta < 1.0 {
            // Smooth, globally log-concave upper envelope matching `(1 + tau) e^-tau` at
            // `zeta -> 1-` with near-matched slope:
            // `E(tau) = e^(-zeta * tau) * (1 + zeta * tau / sqrt(1 + 0.5 * (1 - zeta^2) * tau^2))`.
            let tau0 = LN_1E3 / zeta;
            if tau0 >= max_tau {
                return MAX_SECS as f32;
            }
            let d2 = 0.5 * (1.0 - zeta * zeta);
            let mut tau = tau0;
            for _ in 0..8 {
                let denom = (1.0 + d2 * tau * tau).sqrt();
                let q = zeta * tau / denom;
                let g = -zeta * tau + (1.0 + q).ln() + LN_1E3;
                if g.abs() < 1e-12 {
                    break;
                }
                let dq = zeta / (denom * denom * denom);
                let dg = -zeta + dq / (1.0 + q);
                if !dg.is_finite() || dg >= 0.0 {
                    break;
                }
                tau -= g / dg;
            }
            tau
        } else {
            // Exact overdamped / critically damped step response magnitude:
            // `f(tau) = e^(-r1 * tau) * (0.5 * (1 + e^(-2 s tau)) + zeta * tau * phi(2 s tau))`
            // with `s = sqrt(zeta^2 - 1)`, `r1 = 1 / (zeta + s)`, `phi(u) = (1 - e^-u) / u`.
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = 1.0 / (zeta + s);
            let tau0 = LN_1E3 / r1;
            if tau0 >= max_tau {
                return MAX_SECS as f32;
            }
            let mut tau = tau0;
            for _ in 0..8 {
                let u = 2.0 * s * tau;
                let exp_neg_u = (-u).exp();
                let phi = if u > 1e-12 { -(-u).exp_m1() / u } else { 1.0 - 0.5 * u };
                let amp = 0.5 * (1.0 + exp_neg_u) + zeta * tau * phi;
                let g = -r1 * tau + amp.ln() + LN_1E3;
                if g.abs() < 1e-12 {
                    break;
                }
                let dg = -(tau * phi) / amp;
                if !dg.is_finite() || dg >= 0.0 {
                    break;
                }
                tau -= g / dg;
            }
            tau
        };
        (tau / omega).clamp(MIN_SECS, MAX_SECS) as f32
    }
}

/// Live scalar spring state (`value`, `velocity`, `target`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpringState {
    /// Current scalar value.
    pub value: f32,
    /// Current scalar velocity (units/sec).
    pub velocity: f32,
    /// Target equilibrium value.
    pub target: f32,
}

impl SpringState {
    /// Creates an already-settled spring at `value` (`velocity = 0.0`, `target = value`).
    #[inline]
    pub const fn settled(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
        }
    }

    /// Creates a spring starting at `value` with zero initial velocity moving toward `target`.
    #[inline]
    pub const fn new(value: f32, target: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target,
        }
    }

    /// Creates a spring with explicit initial `value`, `velocity`, and `target`.
    #[inline]
    pub const fn with_velocity(value: f32, velocity: f32, target: f32) -> Self {
        Self {
            value,
            velocity,
            target,
        }
    }

    /// Retargets this spring mid-flight to `new_target` while preserving exact `value` and
    /// `velocity` (zero jump, full physical momentum conservation).
    #[inline]
    pub fn retarget(&mut self, new_target: f32) {
        if new_target.is_finite() {
            self.target = new_target;
        }
    }

    /// Snaps immediately to `target` with zero velocity.
    #[inline]
    pub fn snap_to_target(&mut self) {
        if !self.target.is_finite() {
            self.target = 0.0;
        }
        self.value = self.target;
        self.velocity = 0.0;
    }

    /// Returns `true` when displacement from `target` and velocity are both within `spec`'s
    /// rest thresholds, allowing hosts/display-links to drop to 0% idle CPU/GPU.
    #[inline]
    pub fn is_settled(&self, spec: &SpringSpec) -> bool {
        if !self.value.is_finite() || !self.velocity.is_finite() || !self.target.is_finite() {
            return true;
        }
        let rest_d = positive_or(spec.rest_displacement, DEFAULT_REST_DISPLACEMENT);
        let rest_v = positive_or(spec.rest_velocity, DEFAULT_REST_VELOCITY);
        (self.value - self.target).abs() <= rest_d && self.velocity.abs() <= rest_v
    }

    /// Evaluates the closed-form displacement `(x, v)` relative to `target` at elapsed time `t`
    /// in `f64`, returning `(displacement, velocity, omega0)`.
    #[inline]
    fn evaluate_f64(spec: &SpringSpec, x0: f64, v0: f64, t: f64) -> (f64, f64, f64) {
        let (m, k, c) = spec.physical();
        let omega0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());

        let (x, v) = if zeta < 1.0 - CRITICAL_EPS {
            // Underdamped: decaying sinusoid.
            let alpha = zeta * omega0;
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let decay = (-alpha * t).exp();
            let a = x0;
            let b = (v0 + alpha * x0) / omega_d;
            let (sin_wt, cos_wt) = (omega_d * t).sin_cos();
            let x = decay * (a * cos_wt + b * sin_wt);
            let v = decay
                * ((b * omega_d - a * alpha) * cos_wt - (a * omega_d + b * alpha) * sin_wt);
            (x, v)
        } else if (zeta - 1.0).abs() <= CRITICAL_EPS {
            // Critically damped: fastest monotonic settle with zero oscillation.
            let decay = (-omega0 * t).exp();
            let a = x0;
            let b = v0 + omega0 * x0;
            let x = decay * (a + b * t);
            let v = decay * (b - omega0 * (a + b * t));
            (x, v)
        } else {
            // Overdamped: sum of two strictly negative real exponentials.
            // Rationalize r1 to avoid catastrophic cancellation at high damping ratios.
            let sqrt_term = (zeta * zeta - 1.0).sqrt();
            let gamma = omega0 * sqrt_term;
            let r1 = -omega0 / (zeta + sqrt_term);
            let r2 = -omega0 * (zeta + sqrt_term);
            let inv_2gamma = 0.5 / gamma;
            let c1 = (v0 - r2 * x0) * inv_2gamma;
            let c2 = (r1 * x0 - v0) * inv_2gamma;
            let e1 = (r1 * t).exp();
            let e2 = (r2 * t).exp();
            let x = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (x, v)
        };
        (x, v, omega0)
    }

    /// Evaluates `(value, velocity)` after `dt_s` seconds without mutating `self`.
    #[inline]
    pub fn evaluate(&self, spec: &SpringSpec, dt_s: f32) -> (f32, f32) {
        let target = if self.target.is_finite() { self.target } else { 0.0 };
        if !self.value.is_finite() || !self.velocity.is_finite() {
            return (target, 0.0);
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return (self.value, self.velocity);
        }
        let target_f64 = f64::from(target);
        let x0 = f64::from(self.value) - target_f64;
        let v0 = f64::from(self.velocity);
        let (x, v, _) = Self::evaluate_f64(spec, x0, v0, f64::from(dt_s));
        let next_val = (target_f64 + x) as f32;
        let next_vel = v as f32;
        if !next_val.is_finite() || !next_vel.is_finite() {
            (target, 0.0)
        } else {
            (next_val, next_vel)
        }
    }

    /// Advances the spring analytically by `dt_s` seconds under `spec`, snapping cleanly to
    /// `(target, 0.0)` once settled. Returns `true` when settled after this step.
    pub fn step(&mut self, spec: &SpringSpec, dt_s: f32) -> bool {
        if !self.target.is_finite() {
            self.target = 0.0;
        }
        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.snap_to_target();
            return true;
        }
        if self.is_settled(spec) {
            self.snap_to_target();
            return true;
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return false;
        }

        let target = f64::from(self.target);
        let x0 = f64::from(self.value) - target;
        let v0 = f64::from(self.velocity);
        let (x, v, omega0) = Self::evaluate_f64(spec, x0, v0, f64::from(dt_s));

        let prev_val = self.value;
        let next_val = (target + x) as f32;
        let next_vel = v as f32;
        if !next_val.is_finite() || !next_vel.is_finite() {
            self.snap_to_target();
            return true;
        }
        self.value = next_val;
        self.velocity = next_vel;

        // Guard against f32 ULP limit cycles at high target magnitudes + tiny `dt` (e.g. 1000Hz)
        // where `v * dt` rounds below half an ULP while the analytic spring is decaying toward
        // `target` within `max(rest_displacement, 64 * eps * |target|)`.
        let rest_d = positive_or(spec.rest_displacement, DEFAULT_REST_DISPLACEMENT);
        let ulp_tol = rest_d.max(self.target.abs() * f32::EPSILON * 64.0);
        let ulp_stalled = next_val == prev_val
            && x.abs() <= x0.abs()
            && (next_val - self.target).abs() <= ulp_tol
            && (f64::from(next_vel).abs() / omega0) <= f64::from(ulp_tol);

        if self.is_settled(spec) || ulp_stalled {
            self.snap_to_target();
            true
        } else {
            false
        }
    }

    /// Convenience helper: snaps immediately to `target` when `instant` is `true` (e.g. reduced
    /// motion active), otherwise advances via [`Self::step`].
    #[inline]
    pub fn step_or_snap(&mut self, spec: &SpringSpec, dt_s: f32, instant: bool) -> bool {
        if instant {
            self.snap_to_target();
            true
        } else {
            self.step(spec, dt_s)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_omega_and_from_damping_ratio_produce_expected_regimes() {
        let crit = SpringSpec::from_omega(18.0);
        assert!((crit.angular_frequency() - 18.0).abs() < 1e-4);
        assert!((crit.damping_ratio() - 1.0).abs() < 1e-5);

        let under = SpringSpec::from_damping_ratio(0.5, 0.4);
        assert!((under.damping_ratio() - 0.5).abs() < 1e-4);
        let over = SpringSpec::from_damping_ratio(1.8, 0.4);
        assert!((over.damping_ratio() - 1.8).abs() < 1e-4);
    }

    #[test]
    fn all_three_regimes_are_step_size_invariant_and_converge() {
        let specs = [
            SpringSpec::bouncy(),
            SpringSpec::from_omega(20.0),
            SpringSpec::from_damping_ratio(2.0, 0.35),
        ];
        for spec in specs {
            let mut fine = SpringState::with_velocity(10.0, 45.0, 100.0);
            for _ in 0..10 {
                fine.step(&spec, 0.016);
            }
            let mut coarse = SpringState::with_velocity(10.0, 45.0, 100.0);
            coarse.step(&spec, 0.16);
            assert!((fine.value - coarse.value).abs() < 1e-3);
            assert!((fine.velocity - coarse.velocity).abs() < 1e-2);

            for _ in 0..2000 {
                if fine.step(&spec, 1.0 / 60.0) {
                    break;
                }
            }
            assert!(fine.is_settled(&spec));
            assert_eq!(fine.value, 100.0);
            assert_eq!(fine.velocity, 0.0);
        }
    }

    #[test]
    fn step_or_snap_handles_instant_and_non_finite_inputs() {
        let spec = SpringSpec::snappy();
        let mut s = SpringState::new(0.0, 42.0);
        assert!(s.step_or_snap(&spec, 0.001, true));
        assert_eq!(s.value, 42.0);
        assert_eq!(s.velocity, 0.0);

        let mut bad = SpringState::with_velocity(f32::NAN, f32::INFINITY, 12.0);
        assert!(bad.step(&spec, 0.016));
        assert_eq!(bad.value, 12.0);
        assert_eq!(bad.velocity, 0.0);
    }
}
