//! Timing curves ([`CubicBezier`], [`StepPosition`], [`EasingCurve`]): CSS keyword /
//! `cubic-bezier` curves solved via bracketed Newton-Raphson with bisection fallback, CSS
//! `steps()` curves, and physical springs normalized over their settle duration.

use crate::finite_or;
use crate::linear::{LinearCurve, LinearStop};
use crate::spring::{SpringSpec, SpringState};

/// Standard CSS `cubic-bezier(x1, y1, x2, y2)` control points.
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::CubicBezier;
///
/// assert_eq!(CubicBezier::LINEAR.evaluate(0.25), 0.25);
/// assert!(CubicBezier::EASE_OUT.evaluate(0.5) > 0.6);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    /// First control point X coordinate (clamped to `[0.0, 1.0]` during evaluation).
    pub x1: f32,
    /// First control point Y coordinate.
    pub y1: f32,
    /// Second control point X coordinate (clamped to `[0.0, 1.0]` during evaluation).
    pub x2: f32,
    /// Second control point Y coordinate.
    pub y2: f32,
}

impl Default for CubicBezier {
    #[inline]
    fn default() -> Self {
        Self::EASE
    }
}

impl CubicBezier {
    /// CSS `linear` (`cubic-bezier(0, 0, 1, 1)`).
    pub const LINEAR: Self = Self::new(0.0, 0.0, 1.0, 1.0);
    /// CSS `ease` (`cubic-bezier(0.25, 0.1, 0.25, 1.0)`).
    pub const EASE: Self = Self::new(0.25, 0.1, 0.25, 1.0);
    /// CSS `ease-in` (`cubic-bezier(0.42, 0.0, 1.0, 1.0)`).
    pub const EASE_IN: Self = Self::new(0.42, 0.0, 1.0, 1.0);
    /// CSS `ease-out` (`cubic-bezier(0.0, 0.0, 0.58, 1.0)`).
    pub const EASE_OUT: Self = Self::new(0.0, 0.0, 0.58, 1.0);
    /// CSS `ease-in-out` (`cubic-bezier(0.42, 0.0, 0.58, 1.0)`).
    pub const EASE_IN_OUT: Self = Self::new(0.42, 0.0, 0.58, 1.0);

    /// Creates a [`CubicBezier`] from `(x1, y1, x2, y2)`.
    #[inline]
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// Creates a [`CubicBezier`] from `[x1, y1, x2, y2]`.
    #[inline]
    pub const fn from_array(pts: [f32; 4]) -> Self {
        Self::new(pts[0], pts[1], pts[2], pts[3])
    }

    /// Returns control points as `[x1, y1, x2, y2]`.
    #[inline]
    pub const fn to_array(self) -> [f32; 4] {
        [self.x1, self.y1, self.x2, self.y2]
    }

    /// Returns [`Self::LINEAR`].
    #[inline]
    pub const fn linear() -> Self {
        Self::LINEAR
    }

    /// Returns [`Self::EASE`].
    #[inline]
    pub const fn ease() -> Self {
        Self::EASE
    }

    /// Returns [`Self::EASE_IN`].
    #[inline]
    pub const fn ease_in() -> Self {
        Self::EASE_IN
    }

    /// Returns [`Self::EASE_OUT`].
    #[inline]
    pub const fn ease_out() -> Self {
        Self::EASE_OUT
    }

    /// Returns [`Self::EASE_IN_OUT`].
    #[inline]
    pub const fn ease_in_out() -> Self {
        Self::EASE_IN_OUT
    }

    /// Clamps `x1, x2` to `[0.0, 1.0]` and zeroes any non-finite coordinates.
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            x1: unit(self.x1),
            y1: finite_or(self.y1, 0.0),
            x2: unit(self.x2),
            y2: finite_or(self.y2, 0.0),
        }
    }

    /// Evaluates the cubic Bezier at normalized progress `t` (`<= 0` → `0`, `>= 1` → `1`) using
    /// bracketed Newton-Raphson with guaranteed bisection fallback (`< 1e-6` accuracy).
    pub fn evaluate(self, t: f32) -> f32 {
        if !t.is_finite() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let s = self.sanitized();
        solve_cubic_bezier(s.x1, s.y1, s.x2, s.y2, t)
    }

    /// Alias for [`Self::evaluate`].
    #[inline]
    pub fn sample(self, t: f32) -> f32 {
        self.evaluate(t)
    }
}

/// Jump behavior for CSS [`EasingCurve::Step`] (`steps(count, position)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StepPosition {
    /// Jumps immediately at `t = 0.0` (`jump-start` / `start`).
    JumpStart = 0,
    /// Holds initial value until the first interval ends (`jump-end` / `end`).
    #[default]
    JumpEnd = 1,
    /// Neither jumps at `t = 0.0` nor at `t = 1.0` (`jump-none`; requires `count >= 2`).
    JumpNone = 2,
    /// Jumps at both `t = 0.0` and `t = 1.0` (`jump-both`).
    JumpBoth = 3,
}

impl StepPosition {
    /// All step-position variants indexed by their `u8` discriminant.
    pub const ALL: [Self; 4] = [
        Self::JumpStart,
        Self::JumpEnd,
        Self::JumpNone,
        Self::JumpBoth,
    ];
}

/// Timing function mapping normalized progress `t in [0, 1]` to eased progress.
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::{EasingCurve, StepPosition};
///
/// let steps = EasingCurve::steps(4, StepPosition::JumpEnd);
/// assert_eq!(steps.evaluate(0.24), 0.0);
/// assert_eq!(steps.evaluate(0.25), 0.25);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum EasingCurve {
    /// Constant-rate linear interpolation (`f(t) = t`).
    Linear,
    /// CSS `ease` (`cubic-bezier(0.25, 0.1, 0.25, 1.0)`).
    #[default]
    Ease,
    /// CSS `ease-in` (`cubic-bezier(0.42, 0.0, 1.0, 1.0)`).
    EaseIn,
    /// CSS `ease-out` (`cubic-bezier(0.0, 0.0, 0.58, 1.0)`).
    EaseOut,
    /// CSS `ease-in-out` (`cubic-bezier(0.42, 0.0, 0.58, 1.0)`).
    EaseInOut,
    /// Standard CSS `cubic-bezier(x1, y1, x2, y2)` with `x1, x2` clamped to `[0.0, 1.0]`.
    CubicBezier(f32, f32, f32, f32),
    /// Discrete CSS `steps(count, position)` timing function.
    Step {
        /// Number of discrete step intervals (`>= 1`, or `>= 2` for [`StepPosition::JumpNone`]).
        count: u32,
        /// Jump placement relative to interval boundaries.
        position: StepPosition,
    },
    /// Damped spring step response from `0` to `1`, time-scaled so `t = 1` is the spring's
    /// [`SpringSpec::settle_duration_s`] (overshoot is preserved; `t >= 1` is exactly `1`).
    Spring(SpringSpec),
    /// Piecewise-linear CSS Easing Functions Level 2 `linear(...)` curve ([`LinearCurve`]).
    LinearStops(LinearCurve),
}

impl EasingCurve {
    /// Creates a [`Self::CubicBezier`] curve from a [`CubicBezier`].
    #[inline]
    pub const fn from_bezier(bezier: CubicBezier) -> Self {
        Self::CubicBezier(bezier.x1, bezier.y1, bezier.x2, bezier.y2)
    }

    /// Creates a [`Self::Step`] curve (`count` clamped to `>= 1` on sanitization/evaluation).
    #[inline]
    pub const fn steps(count: u32, position: StepPosition) -> Self {
        Self::Step { count, position }
    }

    /// Creates a [`Self::LinearStops`] curve by interning `stops` into the deduplicated pool.
    #[inline]
    pub fn linear_stops(stops: &[LinearStop]) -> Self {
        Self::LinearStops(LinearCurve::intern(stops))
    }

    /// Creates a [`Self::LinearStops`] curve from a `'static` slice (zero allocs, zero locks).
    #[inline]
    pub const fn linear_stops_static(stops: &'static [LinearStop]) -> Self {
        Self::LinearStops(LinearCurve::from_static(stops))
    }

    /// Evaluates the curve at normalized progress `t`.
    ///
    /// - [`Self::LinearStops`] follows CSS Easing Functions Level 2 §2.2.3 directly, preserving
    ///   non-`0`/`1` endpoints, overshoot/undershoot, vertical discontinuities, and extrapolation
    ///   outside `[0, 1]` (non-finite `t` → `0`).
    /// - [`Self::Step`] follows CSS Easing Functions Level 1 §2.3.1 (`t == 0.0` evaluates directly
    ///   so `JumpStart` and `JumpBoth` jump immediately at `0.0`).
    /// - All other curves clamp `< 0` or non-finite → `0` and `>= 1` → `1`.
    pub fn evaluate(&self, t: f32) -> f32 {
        if let Self::LinearStops(curve) = *self {
            return curve.evaluate(t);
        }
        if !t.is_finite() || t < 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        if let Self::Step { count, position } = *self {
            let min_count = if position == StepPosition::JumpNone { 2 } else { 1 };
            return eval_step(count.max(min_count), position, t);
        }
        if t == 0.0 {
            return 0.0;
        }
        match self.sanitized() {
            Self::Linear => t,
            Self::Ease => solve_cubic_bezier(0.25, 0.1, 0.25, 1.0, t),
            Self::EaseIn => solve_cubic_bezier(0.42, 0.0, 1.0, 1.0, t),
            Self::EaseOut => solve_cubic_bezier(0.0, 0.0, 0.58, 1.0, t),
            Self::EaseInOut => solve_cubic_bezier(0.42, 0.0, 0.58, 1.0, t),
            Self::CubicBezier(x1, y1, x2, y2) => solve_cubic_bezier(x1, y1, x2, y2, t),
            Self::Step { count, position } => eval_step(count, position, t),
            Self::Spring(spec) => {
                let mut state = SpringState::new(0.0, 1.0);
                state.step(&spec, t * spec.settle_duration_s());
                state.value
            }
            Self::LinearStops(curve) => curve.evaluate(t),
        }
    }

    /// Alias for [`Self::evaluate`].
    #[inline]
    pub fn sample(&self, t: f32) -> f32 {
        self.evaluate(t)
    }

    /// Canonical form: `cubic-bezier` x control points clamped to `[0, 1]` with non-finite
    /// coordinates zeroed; step counts clamped to `>= 1` (`>= 2` for `JumpNone`); springs reduced
    /// to their physical parameters (rest thresholds are a property of a live `SpringState`);
    /// linear stop curves normalized to finite monotonic stops.
    pub fn sanitized(self) -> Self {
        match self {
            Self::CubicBezier(x1, y1, x2, y2) => {
                Self::CubicBezier(unit(x1), finite_or(y1, 0.0), unit(x2), finite_or(y2, 0.0))
            }
            Self::Step { count, position } => {
                let min_count = if position == StepPosition::JumpNone { 2 } else { 1 };
                Self::Step {
                    count: count.max(min_count),
                    position,
                }
            }
            Self::Spring(s) => Self::Spring(SpringSpec::new(s.stiffness, s.damping, s.mass)),
            Self::LinearStops(curve) => Self::LinearStops(curve.sanitized()),
            other => other,
        }
    }
}

impl From<LinearCurve> for EasingCurve {
    #[inline]
    fn from(curve: LinearCurve) -> Self {
        Self::LinearStops(curve)
    }
}

impl From<CubicBezier> for EasingCurve {
    #[inline]
    fn from(bezier: CubicBezier) -> Self {
        Self::from_bezier(bezier)
    }
}

#[inline]
fn unit(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

#[inline]
fn eval_step(count: u32, position: StepPosition, t: f32) -> f32 {
    let t = if t == 0.0 { 0.0_f64 } else { f64::from(t) };
    let n = f64::from(count.max(1));
    let mut step = (t * n).floor();
    let jumps = match position {
        StepPosition::JumpStart => {
            step += 1.0;
            n
        }
        StepPosition::JumpEnd => n,
        StepPosition::JumpNone => {
            if count <= 1 {
                return 0.0;
            }
            n - 1.0
        }
        StepPosition::JumpBoth => {
            step += 1.0;
            n + 1.0
        }
    };
    let res = (step / jumps).clamp(0.0, 1.0) as f32;
    if res == 0.0 { 0.0 } else { res }
}

/// Evaluates a CSS cubic Bezier `(0,0) -> (x1,y1) -> (x2,y2) -> (1,1)` at `x = t` using
/// bracketed Newton-Raphson with guaranteed bisection fallback (`< 1e-6` accuracy even on
/// flat-`dx` curves).
fn solve_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let (x1, y1, x2, y2, t) = (
        f64::from(x1),
        f64::from(y1),
        f64::from(x2),
        f64::from(y2),
        f64::from(t),
    );
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;

    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;

    let sample_x = |u: f64| ((ax * u + bx) * u + cx) * u;
    let sample_dx = |u: f64| (3.0 * ax * u + 2.0 * bx) * u + cx;
    let sample_y = |u: f64| ((ay * u + by) * u + cy) * u;

    let tol = 1e-12_f64.min(1e-6 * t.min(1.0 - t));
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut u = t;

    for _ in 0..8 {
        let err = sample_x(u) - t;
        if err.abs() < tol {
            return finite_bezier_y(sample_y(u));
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let dx = sample_dx(u);
        if dx.abs() > 1e-12 {
            let candidate = u - err / dx;
            if candidate > lo && candidate < hi {
                u = candidate;
                continue;
            }
        }
        u = 0.5 * (lo + hi);
    }

    for _ in 0..40 {
        let err = sample_x(u) - t;
        if err.abs() < tol || (hi - lo) < 1e-10 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    finite_bezier_y(sample_y(u))
}

#[inline]
fn finite_bezier_y(y_f64: f64) -> f32 {
    let y = y_f64 as f32;
    if y.is_finite() {
        y
    } else if y_f64.is_finite() {
        y_f64.signum() as f32 * f32::MAX
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_bezier_presets_and_overshoot_evaluate_accurately() {
        assert_eq!(CubicBezier::LINEAR.evaluate(0.35), 0.35);
        assert!(CubicBezier::EASE_IN.evaluate(0.5) < 0.4);
        assert!(CubicBezier::EASE_OUT.evaluate(0.5) > 0.6);
        assert!((CubicBezier::EASE_IN_OUT.evaluate(0.5) - 0.5).abs() < 1e-4);
        assert!(CubicBezier::new(0.34, 1.56, 0.64, 1.0).evaluate(0.7) > 1.0);
        assert_eq!(CubicBezier::EASE.evaluate(-1.0), 0.0);
        assert_eq!(CubicBezier::EASE.evaluate(2.0), 1.0);
        assert_eq!(CubicBezier::EASE.evaluate(f32::NAN), 0.0);
    }

    #[test]
    fn step_easing_matches_css_spec_positions() {
        let end = EasingCurve::steps(4, StepPosition::JumpEnd);
        assert_eq!(end.evaluate(0.24), 0.0);
        assert_eq!(end.evaluate(0.25), 0.25);
        assert_eq!(end.evaluate(0.99), 0.75);

        let start = EasingCurve::steps(4, StepPosition::JumpStart);
        assert_eq!(start.evaluate(0.01), 0.25);
        assert_eq!(start.evaluate(0.75), 1.0);

        let none = EasingCurve::steps(4, StepPosition::JumpNone);
        assert_eq!(none.evaluate(0.1), 0.0);
        assert!((none.evaluate(0.3) - (1.0 / 3.0)).abs() < 1e-6);
        assert_eq!(none.evaluate(0.8), 1.0);

        let both = EasingCurve::steps(4, StepPosition::JumpBoth);
        assert!((both.evaluate(0.1) - 0.2).abs() < 1e-6);
        assert!((both.evaluate(0.8) - 0.8).abs() < 1e-6);
    }
}
