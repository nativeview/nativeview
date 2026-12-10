//! Closed-form damped harmonic oscillator trajectories ([`Trajectory`]) and conservative
//! monotone decay envelopes ([`Envelope`]).
//!
//! One trajectory solver backs [`super::SpringState::eval_at`], [`super::SpringState::step`],
//! [`super::SpringState::settle_duration_s`], and the WAAPI stop sampler, so every consumer sees
//! the exact same `(displacement, velocity)` curve.

/// Damping-ratio band around `zeta == 1` solved with the critically damped closed form.
const CRITICAL_EPS: f64 = 1e-6;
/// Iteration cap for envelope crossings (Newton typically converges in under 8; the bisection
/// fallback alone reaches `10 s / 2^48 ~ 4e-14 s`).
const CROSSING_ITERS: u32 = 48;
/// Relative bracket width at which an envelope crossing is considered converged.
const CROSSING_TOL: f64 = 1e-10;

#[derive(Debug, Clone, Copy)]
enum Regime {
    /// `x(t) = e^(-alpha t) (a cos(omega_d t) + b sin(omega_d t))`.
    Under { omega_d: f64, a: f64, b: f64 },
    /// `x(t) = e^(-omega0 t) (a + b t)`.
    Critical { a: f64, b: f64 },
    /// `x(t) = c1 e^(r1 t) + c2 e^(r2 t)` with `r2 < r1 < 0`.
    Over { r1: f64, r2: f64, c1: f64, c2: f64 },
}

/// Closed-form displacement/velocity trajectory of a damped oscillator relative to its target.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Trajectory {
    regime: Regime,
    x0: f64,
    v0: f64,
    omega0: f64,
    /// `zeta * omega0` (exactly `omega0` in the critical band).
    alpha: f64,
    /// Slowest exponential decay rate `lambda > 0` (`alpha` for `zeta <= 1`, `-r1` otherwise).
    slow_rate: f64,
}

impl Trajectory {
    /// Builds the trajectory for sanitized physical `(mass, stiffness, damping)` from initial
    /// displacement `x0` and velocity `v0`.
    pub(crate) fn new((m, k, c): (f64, f64, f64), x0: f64, v0: f64) -> Self {
        let omega0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());
        if zeta < 1.0 - CRITICAL_EPS {
            let alpha = zeta * omega0;
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let regime = Regime::Under {
                omega_d,
                a: x0,
                b: (v0 + alpha * x0) / omega_d,
            };
            Self { regime, x0, v0, omega0, alpha, slow_rate: alpha }
        } else if zeta <= 1.0 + CRITICAL_EPS {
            let regime = Regime::Critical {
                a: x0,
                b: v0 + omega0 * x0,
            };
            Self { regime, x0, v0, omega0, alpha: omega0, slow_rate: omega0 }
        } else {
            // Rationalize r1 to avoid catastrophic cancellation at high damping ratios.
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega0 / (zeta + s);
            let r2 = -omega0 * (zeta + s);
            let inv_2gamma = 0.5 / (omega0 * s);
            let regime = Regime::Over {
                r1,
                r2,
                c1: (v0 - r2 * x0) * inv_2gamma,
                c2: (r1 * x0 - v0) * inv_2gamma,
            };
            Self { regime, x0, v0, omega0, alpha: zeta * omega0, slow_rate: -r1 }
        }
    }

    /// Rate in `1/s` at which the trajectory's fastest non-oscillatory component decays: the
    /// amplitude envelope rate `alpha = zeta * omega0` when under-damped (not the oscillation
    /// frequency, which stays constant over the whole flight), `omega0` when critical, and the
    /// fast mode `-r2` when over-damped. Continuous across `zeta == 1`.
    #[inline]
    pub(crate) const fn transient_rate(&self) -> f64 {
        match self.regime {
            Regime::Over { r2, .. } => -r2,
            Regime::Under { .. } | Regime::Critical { .. } => self.alpha,
        }
    }

    /// Exact acceleration `x'' = -(2 alpha v + omega0^2 x)` at displacement `x`, velocity `v`.
    #[inline]
    pub(crate) fn acceleration(&self, x: f64, v: f64) -> f64 {
        -(2.0 * self.alpha * v + self.omega0 * self.omega0 * x)
    }

    /// Damped oscillation frequency `omega_d` in rad/s (`0.0` when not under-damped).
    #[inline]
    pub(crate) const fn damped_frequency(&self) -> f64 {
        match self.regime {
            Regime::Under { omega_d, .. } => omega_d,
            Regime::Critical { .. } | Regime::Over { .. } => 0.0,
        }
    }

    /// Exact `(displacement, velocity)` at elapsed time `t >= 0`.
    #[inline]
    pub(crate) fn at(&self, t: f64) -> (f64, f64) {
        match self.regime {
            Regime::Under { omega_d, a, b } => {
                let alpha = self.alpha;
                let decay = (-alpha * t).exp();
                let (sin_wt, cos_wt) = (omega_d * t).sin_cos();
                let x = decay * (a * cos_wt + b * sin_wt);
                let v = decay
                    * ((b * omega_d - a * alpha) * cos_wt - (a * omega_d + b * alpha) * sin_wt);
                (x, v)
            }
            Regime::Critical { a, b } => {
                let w = self.omega0;
                let decay = (-w * t).exp();
                // `v = e^(-w t) (b - w (a + b t))` with `b = v0 + w a`, written without the
                // `w a - w a` cancellation at small `t`.
                (decay * (a + b * t), decay * (self.v0 - w * b * t))
            }
            Regime::Over { r1, r2, c1, c2 } => {
                let e1 = (r1 * t).exp();
                let e2 = (r2 * t).exp();
                (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
            }
        }
    }

    /// Conservative upper bounds of `|x(t)|` (`[0]`) and `|v(t)|` (`[1]`), two per signal.
    ///
    /// The first bound is regime-agnostic and continuous across `zeta == 1`:
    /// `|x| <= e^(-lambda t) (|x0| + |v0 + alpha x0| t)` and
    /// `|v| <= e^(-lambda t) (|v0| + |omega0^2 x0 + alpha v0| t)` (from `|sin u| <= u`,
    /// `sinh u <= u cosh u`). The second is the regime's tight modal bound (amplitude envelope
    /// when under-damped, per-mode magnitudes when over-damped), which wins far from critical.
    fn envelopes(&self) -> [[Envelope; 2]; 2] {
        let (x0, v0, w0, alpha, lambda) = (self.x0, self.v0, self.omega0, self.alpha, self.slow_rate);
        let linear_x = Envelope::linear(x0.abs(), (v0 + alpha * x0).abs(), lambda);
        let linear_v = Envelope::linear(v0.abs(), (w0 * w0 * x0 + alpha * v0).abs(), lambda);
        let (modal_x, modal_v) = match self.regime {
            Regime::Under { a, b, .. } => {
                let r = a.hypot(b);
                (Envelope::linear(r, 0.0, alpha), Envelope::linear(r * w0, 0.0, alpha))
            }
            Regime::Critical { .. } => (linear_x, linear_v),
            Regime::Over { r1, r2, c1, c2 } => (
                Envelope::modes(c1.abs(), -r1, c2.abs(), -r2),
                Envelope::modes((c1 * r1).abs(), -r1, (c2 * r2).abs(), -r2),
            ),
        };
        [[linear_x, modal_x], [linear_v, modal_v]]
    }

    /// Earliest time after which `|x| <= rest_d` and `|v| <= rest_v` hold forever, or
    /// `f64::INFINITY` when not reached within `t_max` seconds.
    pub(crate) fn settle_time(&self, rest_d: f64, rest_v: f64, t_max: f64) -> f64 {
        let [x_env, v_env] = self.envelopes();
        let first = |envs: [Envelope; 2], eps: f64| {
            envs[0].crossing(eps, t_max).min(envs[1].crossing(eps, t_max))
        };
        first(x_env, rest_d).max(first(v_env, rest_v))
    }
}

/// Monotone-after-peak bound `(p + q t) e^(-lambda t) + s e^(-mu t)`, always either linear
/// (`s == 0`, built by [`Envelope::linear`]) or modal (`q == 0`, built by [`Envelope::modes`]).
#[derive(Debug, Clone, Copy)]
struct Envelope {
    p: f64,
    q: f64,
    lambda: f64,
    s: f64,
    mu: f64,
}

impl Envelope {
    #[inline]
    const fn linear(p: f64, q: f64, lambda: f64) -> Self {
        Self { p, q, lambda, s: 0.0, mu: 1.0 }
    }

    #[inline]
    const fn modes(p: f64, lambda: f64, s: f64, mu: f64) -> Self {
        Self { p, q: 0.0, lambda, s, mu }
    }

    #[inline]
    fn at(&self, t: f64) -> f64 {
        self.value_and_slope(t).0
    }

    /// Earliest `t` such that the envelope stays `<= eps` for every later time, searched within
    /// `[0, t_max]` (`f64::INFINITY` when the bound never decays below `eps` in that window).
    fn crossing(&self, eps: f64, t_max: f64) -> f64 {
        let grows = (self.lambda <= 0.0 && (self.p > 0.0 || self.q > 0.0))
            || (self.mu <= 0.0 && self.s > 0.0);
        if grows || !self.p.is_finite() || !self.q.is_finite() || !self.s.is_finite() {
            return f64::INFINITY;
        }
        // `(p + q t) e^(-lambda t)` rises until `1 / lambda - p / q`, then decays monotonically.
        let peak = if self.q > 0.0 {
            (1.0 / self.lambda - self.p / self.q).max(0.0)
        } else {
            0.0
        };
        if self.at(peak) <= eps {
            return 0.0;
        }
        if peak >= t_max || self.at(t_max) > eps {
            return f64::INFINITY;
        }
        // Safeguarded Newton on `g(t) = ln E(t) - ln eps` (strictly decreasing past `peak`),
        // keeping the bracket `E(lo) > eps >= E(hi)` and falling back to bisection whenever a
        // Newton step leaves it. Returns the conservative (`E <= eps`) side.
        let ln_eps = eps.ln();
        let (mut lo, mut hi) = (peak, t_max);
        let mut t = if self.q == 0.0 && self.s == 0.0 {
            ((self.p.ln() - ln_eps) / self.lambda).clamp(lo, hi)
        } else {
            0.5 * (lo + hi)
        };
        for _ in 0..CROSSING_ITERS {
            let (e, de) = self.value_and_slope(t);
            if e <= eps {
                hi = t;
            } else {
                lo = t;
            }
            let newton = t - (e.ln() - ln_eps) * e / de;
            let converged = (newton - t).abs() <= CROSSING_TOL * t;
            if hi - lo <= CROSSING_TOL * hi || (converged && e <= eps) {
                break;
            }
            t = if converged {
                // Converged from the non-conservative side: step just past the root.
                (t * (1.0 + 4.0 * CROSSING_TOL)).min(hi)
            } else if newton.is_finite() && newton > lo && newton < hi {
                newton
            } else {
                0.5 * (lo + hi)
            };
        }
        hi
    }

    /// `(E(t), E'(t))`.
    #[inline]
    fn value_and_slope(&self, t: f64) -> (f64, f64) {
        let e1 = (-self.lambda * t).exp();
        let e2 = (-self.mu * t).exp();
        let lin = self.p + self.q * t;
        (
            lin * e1 + self.s * e2,
            (self.q - self.lambda * lin) * e1 - self.mu * self.s * e2,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Reference: plain bisection on the monotone tail.
    fn bisect(env: &Envelope, eps: f64, t_max: f64) -> f64 {
        let peak = if env.q > 0.0 { (1.0 / env.lambda - env.p / env.q).max(0.0) } else { 0.0 };
        if env.at(peak) <= eps {
            return 0.0;
        }
        if env.at(t_max) > eps {
            return f64::INFINITY;
        }
        let (mut lo, mut hi) = (peak, t_max);
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            if env.at(mid) <= eps { hi = mid } else { lo = mid }
        }
        hi
    }

    #[test]
    fn newton_crossing_matches_reference_bisection_and_stays_conservative() {
        let mut cases = 0;
        for p in [0.0, 1e-4, 0.5, 30.0, 4e3] {
            for q in [0.0, 1e-3, 2.0, 900.0, 5e5] {
                for lambda in [0.05, 1.0, 7.0, 31.0, 2e4] {
                    for (s, mu) in [(0.0, 1.0), (12.0, 3e2), (5e3, 2.5e4)] {
                        // Envelopes are either linear (`s == 0`) or modal (`q == 0`).
                        if s > 0.0 && q > 0.0 {
                            continue;
                        }
                        let env = Envelope { p, q, lambda, s, mu };
                        for eps in [1e-3, 0.7] {
                            let got = env.crossing(eps, 10.0);
                            let want = bisect(&env, eps, 10.0);
                            if want.is_infinite() {
                                assert!(got.is_infinite(), "{env:?} eps={eps}: {got}");
                                continue;
                            }
                            assert!(env.at(got) <= eps, "{env:?} eps={eps}: E({got}) > eps");
                            assert!((got - want).abs() <= 1e-8 * want.max(1e-6), "{env:?}: {got} vs {want}");
                            cases += 1;
                        }
                    }
                }
            }
        }
        assert!(cases > 200);
    }
}
