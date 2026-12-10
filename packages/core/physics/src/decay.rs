//! Closed-form exponential decay physics ([`DecaySpec`], [`DecayState`]) for inertial momentum,
//! exact boundary hit-time intersection, projected stopping distance, and snap-target launch
//! velocity inversion.

use crate::{finite_or, positive_or};

/// Default Apple-style per-millisecond deceleration factor (`0.998`).
pub const DEFAULT_DECELERATION_PER_MS: f32 = 0.998;
/// Default velocity magnitude (units/sec) below which decay stops cleanly.
pub const DEFAULT_STOP_VELOCITY_EPS: f32 = 10.0;
/// Default symmetric maximum velocity clamp (units/sec).
pub const DEFAULT_MAX_VELOCITY: f32 = 6000.0;

const MIN_DECELERATION: f64 = 0.5;
const MAX_DECELERATION: f64 = 0.999_99;

/// Per-millisecond velocity retention factor in `(0.0, 1.0)` for [`DecaySpec`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct DecelerationPerMs(pub f32);

impl DecelerationPerMs {
    /// Wraps a per-millisecond velocity retention factor in `(0.0, 1.0)`.
    #[inline]
    pub const fn new(factor: f32) -> Self {
        Self(factor)
    }

    /// Returns the underlying `f32` retention factor.
    #[inline]
    pub const fn as_f32(self) -> f32 {
        self.0
    }
}

/// Exponential deceleration parameters (`v(t) = v0 * d^(1000 * t)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecaySpec {
    /// Per-millisecond velocity retention factor in `(0.0, 1.0)` (e.g. `0.998` Apple, `0.997`
    /// Android, `0.996` Windows/Linux).
    pub deceleration_per_ms: DecelerationPerMs,
    /// Velocity threshold (units/sec) below which decay snaps to rest.
    pub stop_velocity_eps: f32,
    /// Symmetric velocity cap (units/sec).
    pub max_velocity: f32,
}

impl Default for DecaySpec {
    #[inline]
    fn default() -> Self {
        Self::apple()
    }
}

impl DecaySpec {
    /// Creates a sanitized [`DecaySpec`].
    #[inline]
    pub fn new(deceleration_per_ms: f32, stop_velocity_eps: f32, max_velocity: f32) -> Self {
        Self {
            deceleration_per_ms: DecelerationPerMs(sanitize_deceleration(deceleration_per_ms) as f32),
            stop_velocity_eps: positive_or(stop_velocity_eps, DEFAULT_STOP_VELOCITY_EPS),
            max_velocity: positive_or(max_velocity, DEFAULT_MAX_VELOCITY),
        }
    }

    /// Apple UIScrollView / NSScrollView deceleration preset (`0.998 / ms`).
    #[inline]
    pub const fn apple() -> Self {
        Self {
            deceleration_per_ms: DecelerationPerMs(0.998),
            stop_velocity_eps: DEFAULT_STOP_VELOCITY_EPS,
            max_velocity: DEFAULT_MAX_VELOCITY,
        }
    }

    /// Android OverScroller-tuned deceleration preset (`0.997 / ms`).
    #[inline]
    pub const fn android() -> Self {
        Self {
            deceleration_per_ms: DecelerationPerMs(0.997),
            stop_velocity_eps: DEFAULT_STOP_VELOCITY_EPS,
            max_velocity: DEFAULT_MAX_VELOCITY,
        }
    }

    /// Desktop Windows/Linux deceleration preset (`0.996 / ms`).
    #[inline]
    pub const fn desktop() -> Self {
        Self {
            deceleration_per_ms: DecelerationPerMs(0.996),
            stop_velocity_eps: DEFAULT_STOP_VELOCITY_EPS,
            max_velocity: DEFAULT_MAX_VELOCITY,
        }
    }

    /// Continuous-time decay rate `k = 1000 * ln(deceleration_per_ms) < 0` in `1/s`.
    #[inline]
    pub fn decay_rate(&self) -> f64 {
        1000.0 * sanitize_deceleration(self.deceleration_per_ms.0).ln()
    }

    #[inline]
    fn stop_eps_f64(&self) -> f64 {
        f64::from(positive_or(
            self.stop_velocity_eps,
            DEFAULT_STOP_VELOCITY_EPS,
        ))
    }

    #[inline]
    fn max_vel_f64(&self) -> f64 {
        f64::from(positive_or(self.max_velocity, DEFAULT_MAX_VELOCITY))
    }

    /// Evaluates exact `(position, velocity)` at `elapsed_s` seconds from `(start_pos, start_vel)`
    /// without mutating state.
    ///
    /// Clamps `start_vel` to `[-self.max_velocity, self.max_velocity]` consistently with
    /// [`Self::projected_distance`], [`Self::stop_time_s`], [`Self::time_to_reach`], and
    /// [`DecayState::step`], so `evaluate(0.0, v, stop_time_s(v)).0 == projected_distance(v)`.
    #[inline]
    pub fn evaluate(&self, start_pos: f32, start_vel: f32, elapsed_s: f32) -> (f32, f32) {
        if !start_pos.is_finite() {
            return (0.0, 0.0);
        }
        if !start_vel.is_finite() || start_vel == 0.0 {
            return (start_pos, 0.0);
        }
        let max_v = self.max_vel_f64();
        let v0 = f64::from(start_vel).clamp(-max_v, max_v);
        if !elapsed_s.is_finite() || elapsed_s <= 0.0 {
            return (start_pos, v0 as f32);
        }
        let k = self.decay_rate();
        let t = f64::from(elapsed_s);
        let x0 = f64::from(start_pos);
        let cur_v = (v0 * (k * t).exp()) as f32;
        let cur_x = (x0 + (v0 / k) * (k * t).exp_m1()) as f32;
        if !cur_x.is_finite() || !cur_v.is_finite() {
            (start_pos, 0.0)
        } else {
            (cur_x, cur_v)
        }
    }

    /// Exact closed-form elapsed time `t >= 0` when the free (never-stopping) trajectory starting
    /// at `(start_pos, start_vel)` (with `start_vel` clamped to `[-self.max_velocity,
    /// self.max_velocity]`) reaches `target_pos`, or `None` if unreachable.
    ///
    /// Any non-zero velocity reaches `target_pos == start_pos` at `t == 0.0`; a zero velocity
    /// reaches nothing.
    #[inline]
    pub fn time_to_reach(&self, start_pos: f32, start_vel: f32, target_pos: f32) -> Option<f32> {
        if !start_pos.is_finite() || !start_vel.is_finite() || !target_pos.is_finite() {
            return None;
        }
        let max_v = self.max_vel_f64();
        let v0 = f64::from(start_vel).clamp(-max_v, max_v);
        // `|k (target - start) / v0| <= 693 * 7e38 / 1.4e-45 ~ 3e86` stays finite in `f64` for
        // every non-zero `f32` velocity, so only an exact zero is unsolvable.
        if v0 == 0.0 {
            return None;
        }
        let k = self.decay_rate();
        let q = 1.0 + k * (f64::from(target_pos) - f64::from(start_pos)) / v0;
        if q > 0.0 {
            let t = (q.ln() / k) as f32;
            if t.is_finite() && t >= 0.0 {
                return Some(if t == 0.0 { 0.0 } else { t });
            }
        }
        None
    }

    /// Total signed distance traveled from `velocity` (clamped to `[-self.max_velocity,
    /// self.max_velocity]`) until `|v| == stop_velocity_eps`.
    #[inline]
    pub fn projected_distance(&self, velocity: f32) -> f32 {
        if !velocity.is_finite() {
            return 0.0;
        }
        let eps = self.stop_eps_f64();
        let max_v = self.max_vel_f64();
        let v = f64::from(velocity).clamp(-max_v, max_v);
        if v.abs() <= eps {
            return 0.0;
        }
        let k = self.decay_rate();
        let dist = (-(v - v.signum() * eps) / k) as f32;
        if dist.is_finite() {
            dist
        } else {
            v.signum() as f32 * f32::MAX
        }
    }

    /// Exact inverse of [`Self::projected_distance`]: initial launch velocity required to travel
    /// `distance` before decelerating to `stop_velocity_eps` (clamped to `[-max_velocity,
    /// max_velocity]`).
    #[inline]
    pub fn initial_velocity_for_distance(&self, distance: f32) -> f32 {
        if !distance.is_finite() || distance == 0.0 {
            return 0.0;
        }
        let k = self.decay_rate();
        let eps = self.stop_eps_f64();
        let max_v = self.max_vel_f64();
        let d = f64::from(distance);
        let v0 = -k * d + d.signum() * eps;
        v0.clamp(-max_v, max_v) as f32
    }

    /// Time in seconds until `velocity` decays to `stop_velocity_eps` (`0.0` if already below).
    #[inline]
    pub fn stop_time_s(&self, velocity: f32) -> f32 {
        if !velocity.is_finite() {
            return 0.0;
        }
        let eps = self.stop_eps_f64();
        let max_v = self.max_vel_f64();
        let v_abs = f64::from(velocity).abs().min(max_v);
        if v_abs <= eps {
            return 0.0;
        }
        let k = self.decay_rate();
        let t = ((eps / v_abs).ln() / k).max(0.0) as f32;
        if t.is_finite() { t } else { 0.0 }
    }
}

/// Live scalar exponential-decay state (`value`, `velocity`).
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::{DecaySpec, DecayState};
///
/// let spec = DecaySpec::apple();
/// let mut state = DecayState::new(0.0, 1000.0);
/// while !state.step(&spec, 1.0 / 60.0) {}
/// assert!(state.is_settled(&spec));
/// assert!(state.value > 0.0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DecayState {
    /// Current scalar position.
    pub value: f32,
    /// Current scalar velocity (units/sec).
    pub velocity: f32,
}

impl DecayState {
    /// Creates a new [`DecayState`] at `value` with initial `velocity`.
    #[inline]
    pub const fn new(value: f32, velocity: f32) -> Self {
        Self { value, velocity }
    }

    /// Creates an already-settled [`DecayState`] at `value` (`velocity = 0.0`).
    #[inline]
    pub const fn settled(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
        }
    }

    /// Returns `true` when the velocity (clamped to `spec.max_velocity`, as in
    /// [`DecaySpec::stop_time_s`]) is at or below `spec.stop_velocity_eps`, or the state is
    /// non-finite.
    #[inline]
    pub fn is_settled(&self, spec: &DecaySpec) -> bool {
        if !self.value.is_finite() || !self.velocity.is_finite() {
            return true;
        }
        f64::from(self.velocity).abs().min(spec.max_vel_f64()) <= spec.stop_eps_f64()
    }

    /// Exact closed-form time in seconds until `|v(t)|` decays to `spec.stop_velocity_eps`
    /// (velocity clamped to `spec.max_velocity` first), or `0.0` when already settled.
    #[inline]
    pub fn settle_duration_s(&self, spec: &DecaySpec) -> f32 {
        if self.is_settled(spec) {
            0.0
        } else {
            spec.stop_time_s(self.velocity)
        }
    }

    /// Evaluates the exact analytical `(value, velocity)` at `t_s` seconds from now without
    /// mutating `self`.
    ///
    /// The trajectory stops exactly at [`Self::settle_duration_s`]: every
    /// `t_s >= settle_duration_s` returns `(value + projected_distance, 0.0)`, so the resting
    /// position is independent of frame timing and equals [`DecaySpec::projected_distance`].
    /// Non-positive or non-finite `t_s` returns the current state (velocity clamped to
    /// `spec.max_velocity`); a settled state returns `(value, 0.0)` and a non-finite `value`
    /// returns `(0.0, 0.0)`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use nativeview_physics::{DecaySpec, DecayState};
    ///
    /// let spec = DecaySpec::apple();
    /// let fling = DecayState::new(0.0, 1500.0);
    /// let (mid, velocity) = fling.eval_at(&spec, 0.25);
    /// assert!(mid > 0.0 && velocity > 0.0 && velocity < 1500.0);
    ///
    /// let (rest, v_rest) = fling.eval_at(&spec, fling.settle_duration_s(&spec));
    /// assert!((rest - spec.projected_distance(1500.0)).abs() < 1e-3 && v_rest == 0.0);
    /// ```
    pub fn eval_at(&self, spec: &DecaySpec, t_s: f32) -> (f32, f32) {
        if !self.value.is_finite() {
            return (0.0, 0.0);
        }
        if self.is_settled(spec) {
            return (self.value, 0.0);
        }
        if !t_s.is_finite() || t_s <= 0.0 {
            return spec.evaluate(self.value, self.velocity, 0.0);
        }
        let t_stop = spec.stop_time_s(self.velocity);
        if t_s >= t_stop {
            (spec.evaluate(self.value, self.velocity, t_stop).0, 0.0)
        } else {
            spec.evaluate(self.value, self.velocity, t_s)
        }
    }

    /// [`Self::eval_at`] constrained to `[min, max]`: the trajectory stops dead at the first
    /// boundary it reaches (exact closed-form hit time via [`DecaySpec::time_to_reach`]).
    ///
    /// A start position outside the range snaps to the nearest bound with zero velocity. NaN
    /// bounds are treated as unbounded, swapped bounds are reordered, and infinite bounds behave
    /// like [`Self::eval_at`].
    pub fn eval_at_clamped(&self, spec: &DecaySpec, t_s: f32, min: f32, max: f32) -> (f32, f32) {
        let (lo, hi) = sanitize_range(min, max);
        let value = finite_or(self.value, 0.0);
        if !(lo..=hi).contains(&value) || !self.value.is_finite() {
            return (value.clamp(lo, hi), 0.0);
        }
        match self.boundary_hit(spec, lo, hi) {
            Some((t_hit, bound)) if t_s.is_finite() && t_s >= t_hit => (bound, 0.0),
            _ => {
                let (x, v) = self.eval_at(spec, t_s);
                (x.clamp(lo, hi), v)
            }
        }
    }

    /// `(duration_s, resting_value)` of [`Self::eval_at_clamped`] over `[min, max]` (bounds
    /// sanitized as in [`Self::eval_at_clamped`]): the exact time the clamped trajectory stops
    /// (boundary hit or settle time, `0.0` when it starts settled or outside the range) and the
    /// value it rests at.
    ///
    /// ```rust
    /// use nativeview_physics::{DecaySpec, DecayState};
    ///
    /// let spec = DecaySpec::apple();
    /// let fling = DecayState::new(0.0, 2000.0);
    /// let (t_stop, rest) = fling.clamped_settle(&spec, -300.0, 300.0);
    /// assert_eq!(rest, 300.0);
    /// assert_eq!(fling.eval_at_clamped(&spec, t_stop, -300.0, 300.0), (300.0, 0.0));
    /// ```
    pub fn clamped_settle(&self, spec: &DecaySpec, min: f32, max: f32) -> (f32, f32) {
        let (lo, hi) = sanitize_range(min, max);
        self.clamped_rest(spec, lo, hi)
    }

    /// `(duration_s, resting_value)` of [`Self::eval_at_clamped`] over the sanitized `[lo, hi]`.
    pub(crate) fn clamped_rest(&self, spec: &DecaySpec, lo: f32, hi: f32) -> (f32, f32) {
        let value = finite_or(self.value, 0.0);
        if !(lo..=hi).contains(&value) || !self.value.is_finite() {
            return (0.0, value.clamp(lo, hi));
        }
        if let Some((t_hit, bound)) = self.boundary_hit(spec, lo, hi) {
            return (t_hit, bound);
        }
        let t = self.settle_duration_s(spec);
        (t, self.eval_at(spec, t).0.clamp(lo, hi))
    }

    /// First `(t_hit, bound)` where the free trajectory reaches `lo`/`hi` before stopping.
    fn boundary_hit(&self, spec: &DecaySpec, lo: f32, hi: f32) -> Option<(f32, f32)> {
        if self.is_settled(spec) {
            return None;
        }
        let bound = if self.velocity > 0.0 { hi } else { lo };
        let t_hit = spec.time_to_reach(self.value, self.velocity, bound)?;
        (t_hit <= self.settle_duration_s(spec)).then_some((t_hit, bound))
    }

    /// Advances the decay state analytically by `dt_s` seconds via [`Self::eval_at`] (initial
    /// velocity clamped to `[-spec.max_velocity, spec.max_velocity]`, stopping exactly at the
    /// projected resting position). Returns `true` once settled.
    pub fn step(&mut self, spec: &DecaySpec, dt_s: f32) -> bool {
        if !self.value.is_finite() {
            self.value = 0.0;
            self.velocity = 0.0;
            return true;
        }
        if self.is_settled(spec) {
            self.velocity = 0.0;
            return true;
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return false;
        }
        (self.value, self.velocity) = self.eval_at(spec, dt_s);
        if self.is_settled(spec) {
            self.velocity = 0.0;
            true
        } else {
            false
        }
    }
}

/// Sanitizes a clamp range: NaN bounds become unbounded, swapped bounds are reordered, and an
/// empty infinite range (`(inf, inf)`, `(-inf, -inf)`) becomes fully unbounded so clamping
/// never produces a non-finite value.
#[inline]
pub(crate) fn sanitize_range(min: f32, max: f32) -> (f32, f32) {
    let lo = if min.is_nan() { f32::NEG_INFINITY } else { min };
    let hi = if max.is_nan() { f32::INFINITY } else { max };
    if lo == hi && !lo.is_finite() {
        (f32::NEG_INFINITY, f32::INFINITY)
    } else if lo <= hi {
        (lo, hi)
    } else {
        (hi, lo)
    }
}

#[inline]
fn sanitize_deceleration(d: f32) -> f64 {
    if d.is_finite() && d > 0.0 && d < 1.0 {
        f64::from(d).clamp(MIN_DECELERATION, MAX_DECELERATION)
    } else {
        f64::from(DEFAULT_DECELERATION_PER_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_distance_and_initial_velocity_are_exact_inverses() {
        for spec in [DecaySpec::apple(), DecaySpec::android(), DecaySpec::desktop()] {
            for v in [-2400.0_f32, -350.0, 200.0, 1500.0, 4800.0] {
                let d = spec.projected_distance(v);
                assert_eq!(d.signum(), v.signum());
                let v_back = spec.initial_velocity_for_distance(d);
                assert!(
                    (v_back - v).abs() < 1e-2,
                    "inverse mismatch: v={v} d={d} v_back={v_back}"
                );
                let t_stop = spec.stop_time_s(v);
                let (x_end, v_end) = spec.evaluate(0.0, v, t_stop);
                assert!((x_end - d).abs() < 1e-2, "x_end={x_end} d={d}");
                assert!((v_end.abs() - spec.stop_velocity_eps).abs() < 1e-2);
            }
        }
    }

    #[test]
    fn decay_state_step_is_step_size_invariant_and_matches_projection() {
        let spec = DecaySpec::apple();
        let mut fine = DecayState::new(50.0, 1200.0);
        for _ in 0..10 {
            fine.step(&spec, 0.016);
        }
        let mut coarse = DecayState::new(50.0, 1200.0);
        coarse.step(&spec, 0.16);
        assert!((fine.value - coarse.value).abs() < 1e-2);
        assert!((fine.velocity - coarse.velocity).abs() < 1e-1);

        let target_dist = spec.projected_distance(1200.0);
        let mut st = DecayState::new(0.0, 1200.0);
        for _ in 0..1000 {
            if st.step(&spec, 1.0 / 120.0) {
                break;
            }
        }
        assert!(st.is_settled(&spec));
        assert!((st.value - target_dist).abs() < 0.5);
    }

    #[test]
    fn time_to_reach_finds_exact_boundary_crossing() {
        let spec = DecaySpec::apple();
        let t = spec
            .time_to_reach(0.0, 1000.0, 200.0)
            .expect("200px is within projected range of 1000 px/s");
        let (x, _) = spec.evaluate(0.0, 1000.0, t);
        assert!((x - 200.0).abs() < 1e-3);
        assert!(spec.time_to_reach(0.0, 1000.0, 5000.0).is_none());
    }
}
