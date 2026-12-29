//! Zero-allocation closed-form analytical damped harmonic oscillator matching
//! `nativeview-physics::SpringState` across under-, critically-, and over-damped regimes.

use core::f64::consts::TAU;

const DEFAULT_REST_DISP: f32 = 1e-3;
const DEFAULT_REST_VEL: f32 = 1e-3;
const MIN_MASS: f64 = 1e-4;
const MIN_STIFFNESS: f64 = 1e-4;
const CRITICAL_EPS: f64 = 1e-6;

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn positive_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
}

#[inline]
fn non_neg_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { fallback }
}

/// Physical spring parameters for an interruptible damped harmonic oscillator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphSpringSpec {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    pub rest_displacement: f32,
    pub rest_velocity: f32,
}

impl Default for MorphSpringSpec {
    #[inline]
    fn default() -> Self {
        Self::snappy()
    }
}

impl MorphSpringSpec {
    #[must_use]
    #[inline]
    pub const fn from_raw(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness,
            damping,
            mass,
            rest_displacement: DEFAULT_REST_DISP,
            rest_velocity: DEFAULT_REST_VEL,
        }
    }

    /// Crisp UI spring (`zeta ~ 0.75`).
    #[must_use]
    #[inline]
    pub const fn snappy() -> Self {
        Self::from_raw(400.0, 30.0, 1.0)
    }

    /// Smooth, low-overshoot panel/sheet spring (`zeta ~ 0.91`).
    #[must_use]
    #[inline]
    pub const fn gentle() -> Self {
        Self::from_raw(180.0, 24.5, 1.0)
    }

    /// Apple SwiftUI-style intuitive `(duration_s, bounce)` parameterization.
    #[must_use]
    pub fn from_duration_bounce(duration_s: f32, bounce: f32) -> Self {
        let duration = if duration_s.is_finite() && duration_s > 0.0 {
            f64::from(duration_s).clamp(0.01, 600.0)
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
        Self::from_raw(stiffness as f32, damping as f32, 1.0)
    }

    #[must_use]
    #[inline]
    pub fn with_rest_thresholds(mut self, displacement: f32, velocity: f32) -> Self {
        self.rest_displacement = positive_or(displacement, DEFAULT_REST_DISP);
        self.rest_velocity = positive_or(velocity, DEFAULT_REST_VEL);
        self
    }

    #[inline]
    fn physical(&self) -> (f64, f64, f64) {
        (
            f64::from(positive_or(self.mass, 1.0)).max(MIN_MASS),
            f64::from(positive_or(self.stiffness, 400.0)).max(MIN_STIFFNESS),
            f64::from(non_neg_or(self.damping, 30.0)),
        )
    }

    #[inline]
    fn rest_thresholds(&self) -> (f32, f32) {
        (
            positive_or(self.rest_displacement, DEFAULT_REST_DISP),
            positive_or(self.rest_velocity, DEFAULT_REST_VEL),
        )
    }
}

/// Live scalar spring state (`value`, `velocity`, `target`) with exact velocity-preserving retarget.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MorphSpringState {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl MorphSpringState {
    #[must_use]
    #[inline]
    pub const fn settled(value: f32) -> Self {
        Self { value, velocity: 0.0, target: value }
    }

    #[must_use]
    #[inline]
    pub const fn with_velocity(value: f32, velocity: f32, target: f32) -> Self {
        Self { value, velocity, target }
    }

    /// Retargets mid-flight while preserving exact live `value` and `velocity`.
    #[inline]
    pub fn retarget(&mut self, new_target: f32) {
        if new_target.is_finite() {
            self.target = new_target;
        }
    }

    #[inline]
    pub fn snap_to_target(&mut self) {
        if !self.target.is_finite() {
            self.target = 0.0;
        }
        self.value = self.target;
        self.velocity = 0.0;
    }

    #[must_use]
    #[inline]
    pub fn is_settled(&self, spec: &MorphSpringSpec) -> bool {
        if !self.value.is_finite() || !self.velocity.is_finite() || !self.target.is_finite() {
            return true;
        }
        let (rest_d, rest_v) = spec.rest_thresholds();
        (self.value - self.target).abs() <= rest_d && self.velocity.abs() <= rest_v
    }

    /// Closed-form analytical evaluation at `t_s` seconds without mutating `self`.
    #[must_use]
    pub fn eval_at(&self, spec: &MorphSpringSpec, t_s: f32) -> (f32, f32) {
        let target = finite_or(self.target, 0.0);
        let s = Self { target, ..*self };
        if s.is_settled(spec) {
            return (target, 0.0);
        }
        if !t_s.is_finite() || t_s <= 0.0 {
            return (s.value, s.velocity);
        }
        let (m, k, c) = spec.physical();
        let omega0 = (k / m).sqrt().clamp(1e-2, 1e9);
        let zeta = (c / (2.0 * (k * m).sqrt())).clamp(0.0, 1e6);
        let x0 = f64::from(s.value) - f64::from(target);
        let v0 = f64::from(s.velocity);
        let t = f64::from(t_s).min(1e6);

        let safe_mul = |coeff: f64, exp_val: f64| -> f64 {
            if exp_val == 0.0 || coeff == 0.0 { 0.0 } else { coeff * exp_val }
        };

        let (x, v) = if zeta < 1.0 - CRITICAL_EPS {
            let alpha = zeta * omega0;
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let a = x0;
            let b = (v0 + alpha * x0) / omega_d;
            let decay = (-alpha * t).exp();
            let (sin_wt, cos_wt) = (omega_d * t).sin_cos();
            (
                safe_mul(a * cos_wt + b * sin_wt, decay),
                safe_mul((b * omega_d - a * alpha) * cos_wt - (a * omega_d + b * alpha) * sin_wt, decay),
            )
        } else if zeta <= 1.0 + CRITICAL_EPS {
            let b = v0 + omega0 * x0;
            let decay = (-omega0 * t).exp();
            (safe_mul(x0 + b * t, decay), safe_mul(v0 - omega0 * b * t, decay))
        } else {
            let sq = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega0 / (zeta + sq);
            let r2 = -omega0 * (zeta + sq);
            let inv_2g = 0.5 / (omega0 * sq);
            let c1 = (v0 - r2 * x0) * inv_2g;
            let c2 = (r1 * x0 - v0) * inv_2g;
            let e1 = (r1 * t).exp();
            let e2 = (r2 * t).exp();
            (
                safe_mul(c1, e1) + safe_mul(c2, e2),
                safe_mul(c1 * r1, e1) + safe_mul(c2 * r2, e2),
            )
        };

        if !x.is_finite() || !v.is_finite() {
            return (target, 0.0);
        }

        let (rest_d, rest_v) = spec.rest_thresholds();
        let next = Self {
            value: (f64::from(target) + x) as f32,
            velocity: v as f32,
            target,
        };
        if !next.value.is_finite()
            || !next.velocity.is_finite()
            || (x.abs() <= f64::from(rest_d) && v.abs() <= f64::from(rest_v))
            || next.is_settled(spec)
        {
            (target, 0.0)
        } else {
            (next.value, next.velocity)
        }
    }

    /// Advances analytically by `dt_s` seconds; returns `true` once settled.
    pub fn step(&mut self, spec: &MorphSpringSpec, dt_s: f32) -> bool {
        self.target = finite_or(self.target, 0.0);
        if self.is_settled(spec) {
            self.snap_to_target();
            return true;
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return false;
        }
        let prev = self.value;
        (self.value, self.velocity) = self.eval_at(spec, dt_s);
        let (rest_d, _) = spec.rest_thresholds();
        let (m, k, _) = spec.physical();
        let omega0 = (k / m).sqrt().clamp(1e-2, 1e9) as f32;
        let ulp_tol = rest_d.max(self.target.abs() * f32::EPSILON * 64.0);
        let stalled = self.value == prev
            && (self.value - self.target).abs() <= ulp_tol
            && self.velocity.abs() / omega0 <= ulp_tol;
        if self.is_settled(spec) || stalled {
            self.snap_to_target();
            true
        } else {
            false
        }
    }

    /// Snaps instantly when `reduced_motion` is `true`, otherwise steps analytically.
    #[inline]
    pub fn step_or_snap(&mut self, spec: &MorphSpringSpec, dt_s: f32, reduced_motion: bool) -> bool {
        if reduced_motion {
            self.snap_to_target();
            true
        } else {
            self.step(spec, dt_s)
        }
    }
}
