//! Closed-form, unconditionally stable damped harmonic oscillator spring physics
//! ([`SpringSpec`], [`SpringState`]).
//!
//! All three physical damping regimes (under-damped, critically-damped, over-damped) are solved
//! analytically in `f64` so arbitrary frame deltas (`1ms`, `8.3ms`, `16.6ms`, or a `250ms` hitch)
//! never diverge, explode, or drift, while mid-flight [`SpringState::retarget`] preserves exact
//! live velocity.

mod closed_form;
mod preset;

use std::f64::consts::TAU;

pub(crate) use closed_form::Trajectory;
pub use preset::SpringPreset;

use crate::{finite_or, non_negative_or, positive_or};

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
/// Lower clamp for an active spring's settle duration in seconds.
pub(super) const MIN_SETTLE_S: f64 = 0.01;
/// Upper clamp for any settle duration in seconds.
const MAX_SETTLE_S: f64 = 10.0;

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

    /// Sanitized `(rest_displacement, rest_velocity)` settle thresholds.
    #[inline]
    fn rest_thresholds(&self) -> (f32, f32) {
        (
            positive_or(self.rest_displacement, DEFAULT_REST_DISPLACEMENT),
            positive_or(self.rest_velocity, DEFAULT_REST_VELOCITY),
        )
    }

    /// Runs this spring at `rate` times its original speed, preserving its damping
    /// ratio and displacement tolerance. Velocity tolerance scales with the clock.
    /// Nonpositive or nonfinite rates resolve to the original, sanitized spring.
    #[must_use]
    pub fn retimed(self, rate: f32) -> Self {
        let (mass, stiffness, damping) = self.physical();
        let (rest_displacement, rest_velocity) = self.rest_thresholds();
        // Clamp one shared rate. Clipping k or c independently would change zeta.
        // Zero damping imposes no upper bound on the rate.
        let max = f64::from(f32::MAX);
        let fastest = (max / stiffness).sqrt().min(max / damping);
        let slowest = (MIN_STIFFNESS / stiffness).sqrt();
        let rate = f64::from(positive_or(rate, 1.0)).clamp(slowest, fastest);
        Self {
            stiffness: (stiffness * rate * rate) as f32,
            damping: (damping * rate) as f32,
            mass: mass as f32,
            rest_displacement,
            rest_velocity: ((f64::from(rest_velocity) * rate).min(max) as f32).max(f32::from_bits(1)),
        }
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
        let (m, k, c) = self.physical();
        let omega = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());
        if zeta <= 0.0 {
            return MAX_SETTLE_S as f32;
        }
        let max_tau = MAX_SETTLE_S * omega;
        let tau = if zeta < 1.0 {
            // Smooth, globally log-concave upper envelope matching `(1 + tau) e^-tau` at
            // `zeta -> 1-` with near-matched slope:
            // `E(tau) = e^(-zeta * tau) * (1 + zeta * tau / sqrt(1 + 0.5 * (1 - zeta^2) * tau^2))`.
            let tau0 = LN_1E3 / zeta;
            if tau0 >= max_tau {
                return MAX_SETTLE_S as f32;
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
                return MAX_SETTLE_S as f32;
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
        (tau / omega).clamp(MIN_SETTLE_S, MAX_SETTLE_S) as f32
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
        let (rest_d, rest_v) = spec.rest_thresholds();
        (self.value - self.target).abs() <= rest_d && self.velocity.abs() <= rest_v
    }

    /// Copy with a non-finite `target` sanitized to `0.0` (the same repair [`Self::step`] applies).
    #[inline]
    fn sanitized(&self) -> Self {
        Self {
            target: finite_or(self.target, 0.0),
            ..*self
        }
    }

    /// Closed-form trajectory of `self` (displacement relative to `target`) under `spec`.
    #[inline]
    pub(crate) fn trajectory(&self, spec: &SpringSpec) -> Trajectory {
        Trajectory::new(
            spec.physical(),
            f64::from(self.value) - f64::from(self.target),
            f64::from(self.velocity),
        )
    }

    /// Evaluates the exact analytical `(value, velocity)` at `t_s` seconds from now without
    /// mutating `self`.
    ///
    /// Bit-identical to the state a single [`Self::step`]`(spec, t_s)` produces (before its f32
    /// ULP-stall guard), across under-, critically-, and over-damped regimes: an already-settled
    /// state or a settled result snaps to `(target, 0.0)`, and every
    /// `t_s >= `[`Self::settle_duration_s`] snaps. Non-positive or non-finite `t_s` returns the
    /// current `(value, velocity)` unchanged; a non-finite state snaps to its (sanitized) target.
    ///
    /// Web hosts use this to recover the exact live position and velocity from a WAAPI
    /// animation's `currentTime` when interrupting mid-flight.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use nativeview_physics::{SpringSpec, SpringState};
    ///
    /// let spec = SpringSpec::bouncy();
    /// let state = SpringState::with_velocity(0.0, 250.0, 100.0);
    /// let (value, velocity) = state.eval_at(&spec, 0.12);
    ///
    /// let mut stepped = state;
    /// stepped.step(&spec, 0.12);
    /// assert_eq!((value, velocity), (stepped.value, stepped.velocity));
    /// assert_eq!(state.eval_at(&spec, state.settle_duration_s(&spec)), (100.0, 0.0));
    /// ```
    pub fn eval_at(&self, spec: &SpringSpec, t_s: f32) -> (f32, f32) {
        let s = self.sanitized();
        if s.is_settled(spec) {
            return (s.target, 0.0);
        }
        if !t_s.is_finite() || t_s <= 0.0 {
            return (s.value, s.velocity);
        }
        let (x, v) = s.trajectory(spec).at(f64::from(t_s));
        let (rest_d, rest_v) = spec.rest_thresholds();
        let next = Self {
            value: (f64::from(s.target) + x) as f32,
            velocity: v as f32,
            target: s.target,
        };
        if (x.abs() <= f64::from(rest_d) && v.abs() <= f64::from(rest_v)) || next.is_settled(spec) {
            (s.target, 0.0)
        } else {
            (next.value, next.velocity)
        }
    }

    /// Exact time in seconds until this spring settles within `spec`'s rest thresholds,
    /// accounting for both the current displacement and the current velocity.
    ///
    /// Computed from conservative closed-form decay envelopes of `|x(t)|` and `|v(t)|`, so
    /// [`Self::eval_at`] returns `(target, 0.0)` for every `t >= settle_duration_s`. Returns
    /// `0.0` when already settled (or non-finite); otherwise clamped to `[0.01, 10.0]` (an
    /// undamped or extremely soft spring reports `10.0` while still moving).
    pub fn settle_duration_s(&self, spec: &SpringSpec) -> f32 {
        let s = self.sanitized();
        if s.is_settled(spec) {
            return 0.0;
        }
        let (rest_d, rest_v) = spec.rest_thresholds();
        let t = s
            .trajectory(spec)
            .settle_time(f64::from(rest_d), f64::from(rest_v), MAX_SETTLE_S);
        // Round up so `eval_at(settle_duration_s)` lands on or after the envelope crossing.
        let t_f32 = t as f32;
        let t_f32 = if f64::from(t_f32) < t { t_f32.next_up() } else { t_f32 };
        t_f32.clamp(MIN_SETTLE_S as f32, MAX_SETTLE_S as f32)
    }

    /// Advances the spring analytically by `dt_s` seconds under `spec` (via [`Self::eval_at`]),
    /// snapping cleanly to `(target, 0.0)` once settled. Returns `true` when settled after this
    /// step.
    pub fn step(&mut self, spec: &SpringSpec, dt_s: f32) -> bool {
        self.target = finite_or(self.target, 0.0);
        if self.is_settled(spec) {
            self.snap_to_target();
            return true;
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return false;
        }
        let prev_val = self.value;
        (self.value, self.velocity) = self.eval_at(spec, dt_s);

        // Guard against f32 ULP limit cycles at high target magnitudes + tiny `dt` (e.g. 1000Hz)
        // where `v * dt` rounds below half an ULP while the remaining oscillation amplitude is
        // within `max(rest_displacement, 64 * eps * |target|)`.
        let (rest_d, _) = spec.rest_thresholds();
        let ulp_tol = rest_d.max(self.target.abs() * f32::EPSILON * 64.0);
        let ulp_stalled = self.value == prev_val
            && (self.value - self.target).abs() <= ulp_tol
            && self.velocity.abs() / spec.angular_frequency() <= ulp_tol;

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
    fn retimed_springs_sanitize_inputs_and_preserve_damping_ratio_at_both_limits() {
        for invalid in [f32::NEG_INFINITY, -1.0, f32::NAN, f32::INFINITY] {
            let raw = SpringSpec {
                rest_displacement: invalid, rest_velocity: invalid,
                ..SpringSpec::from_raw(invalid, invalid, invalid)
            };
            assert_eq!(raw.retimed(2.0), SpringSpec::snappy().retimed(2.0));
            assert_eq!(raw.retimed(invalid), SpringSpec::snappy());
        }
        let base = SpringSpec::bouncy().with_rest_thresholds(0.5, 0.25);
        assert_eq!(base.retimed(0.0), base);
        assert_eq!(base.retimed(2.0), SpringSpec::new(1280.0, 28.0, 1.0).with_rest_thresholds(0.5, 0.5));
        for spring in [
            base, SpringSpec::stiff(), SpringSpec::new(10.0, 0.0, 1.0),
            SpringSpec::new(10.0, f32::MAX, 1.0).with_rest_thresholds(0.1, f32::MAX),
            SpringSpec::new(f32::MAX, 1.0e19, 0.1),
        ] {
            for rate in [f32::from_bits(1), f32::MIN_POSITIVE, 0.5, 3.0, f32::MAX] {
                let s = spring.retimed(rate);
                assert!(s.stiffness.is_finite() && s.stiffness > 0.0);
                assert!(s.damping.is_finite() && s.damping >= 0.0);
                assert!(s.rest_velocity.is_finite() && s.rest_velocity > 0.0);
                assert_eq!(s.rest_displacement, spring.rest_displacement);
                assert_eq!(s.mass, spring.mass);
                let zeta = spring.damping_ratio();
                assert!((s.damping_ratio() - zeta).abs() <= 4.0 * f32::EPSILON * zeta);
            }
        }
    }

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
