//! 4-axis velocity-preserving shared-element / FLIP flight solver ([`FlipFlight4D`]) and
//! compositor distortion-correction helpers ([`inverse_child_scale`],
//! [`compensated_border_radius`], [`alpha_compensated_crossfade`]).
//!
//! A flight drives five independent [`SpringState`]s — center x, center y, width, height, and
//! corner radius — instead of one normalized `0..1` progress scalar. Retargeting mid-flight
//! (`A -> B -> C`, window resize, reflow) therefore keeps the exact live 2D velocity and curves
//! smoothly toward the new destination instead of restarting along a straight line.

use crate::{finite_or, non_negative_or, FlipTransform, HeroRect, SpringSpec, SpringState};

/// Smallest scale factor the distortion-correction helpers divide by.
const MIN_SCALE: f32 = 1e-3;
/// Squared-length threshold below which a from→to delta is treated as zero.
const MIN_DELTA_SQ: f64 = 1e-12;
/// From→to corner-radius change below which a radius-only flight reports no progress ratio.
const MIN_RADIUS_DELTA: f64 = 1e-6;

/// Axis indices into the 4-axis geometry `[center_x, center_y, width, height]`.
const CX: usize = 0;
const CY: usize = 1;
const W: usize = 2;
const H: usize = 3;

/// Interactive scrub pose (`progress` along from→to plus a free 2D finger offset).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scrub {
    progress: f32,
    drag: (f32, f32),
}

/// Interruptible, zero-allocation 4-axis spring-driven FLIP shared-element flight.
///
/// The node is laid out at `to`; [`Self::sample`] returns the [`FlipTransform`] that renders it
/// at the live flying rectangle. All state is `Copy` (five springs, two rectangles).
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::{FlipFlight4D, HeroRect, SpringSpec};
///
/// let a = HeroRect::new(16.0, 40.0, 80.0, 80.0, 12.0);
/// let b = HeroRect::new(0.0, 0.0, 390.0, 260.0, 0.0);
/// let c = HeroRect::new(200.0, 500.0, 120.0, 120.0, 60.0);
/// let mut flight = FlipFlight4D::new(a, b, SpringSpec::snappy());
/// for _ in 0..8 {
///     flight.step(1.0 / 120.0);
/// }
/// let [vx, vy, ..] = flight.velocity();
/// flight.retarget_to(c); // A -> B -> C keeps the live velocity
/// assert_eq!(flight.velocity()[..2], [vx, vy]);
/// while !flight.is_settled() {
///     flight.step(1.0 / 120.0);
/// }
/// assert!(flight.sample().is_identity());
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlipFlight4D {
    from: HeroRect,
    to: HeroRect,
    spec: SpringSpec,
    axes: [SpringState; 4],
    radius: SpringState,
    forward: bool,
    scrub: Option<Scrub>,
    reduced_motion: bool,
}

impl FlipFlight4D {
    /// Starts a flight at `from` springing toward `to` (where the node is laid out).
    ///
    /// Non-finite coordinates become `0.0`; negative or non-finite extents and radii become
    /// `0.0`.
    pub fn new(from: HeroRect, to: HeroRect, spec: SpringSpec) -> Self {
        let (from, to) = (sanitize_rect(from), sanitize_rect(to));
        let (g_from, g_to) = (geometry(from), geometry(to));
        Self {
            from,
            to,
            spec,
            axes: core::array::from_fn(|i| SpringState::new(g_from[i], g_to[i])),
            radius: SpringState::new(from.border_radius, to.border_radius),
            forward: true,
            scrub: None,
            reduced_motion: false,
        }
    }

    /// Enables `prefers-reduced-motion`: the flight snaps to its target immediately and every
    /// later retarget, reverse, or release snaps instead of animating.
    #[inline]
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced_motion = reduced;
        self.retarget_springs();
        self
    }

    /// Source rectangle (`progress == 0.0`).
    #[inline]
    pub const fn from_rect(&self) -> HeroRect {
        self.from
    }

    /// Destination rectangle the node is laid out at (`progress == 1.0`).
    #[inline]
    pub const fn to_rect(&self) -> HeroRect {
        self.to
    }

    /// `true` while flying toward [`Self::to_rect`], `false` after [`Self::reverse`] or a
    /// non-committing [`Self::release`] (flying back toward [`Self::from_rect`]).
    #[inline]
    pub const fn is_forward(&self) -> bool {
        self.forward
    }

    /// `true` while paused under interactive [`Self::scrub`] control.
    #[inline]
    pub const fn is_scrubbing(&self) -> bool {
        self.scrub.is_some()
    }

    /// Spring every axis follows.
    #[inline]
    pub const fn spec(&self) -> SpringSpec {
        self.spec
    }

    /// Live 4-axis velocity `[vx, vy, vw, vh]` in dp/s (center x, center y, width, height).
    #[inline]
    pub fn velocity(&self) -> [f32; 4] {
        self.axes.map(|a| a.velocity)
    }

    /// Returns `true` when not scrubbing and all five springs have settled.
    #[inline]
    pub fn is_settled(&self) -> bool {
        self.scrub.is_none()
            && self.radius.is_settled(&self.spec)
            && self.axes.iter().all(|a| a.is_settled(&self.spec))
    }

    /// Seconds until every axis settles from the current state (`0.0` when settled or
    /// scrubbing) — the WAAPI `duration` for the remaining flight.
    ///
    /// Capped at `10.0` seconds per axis ([`SpringState::settle_duration_s`]): with an undamped
    /// or very soft spec the flight can still be moving at the reported duration.
    pub fn settle_duration_s(&self) -> f32 {
        if self.scrub.is_some() {
            return 0.0;
        }
        self.axes
            .iter()
            .fold(self.radius.settle_duration_s(&self.spec), |t, a| {
                t.max(a.settle_duration_s(&self.spec))
            })
    }

    /// Fits the live settle envelope to `seconds` without changing the pose,
    /// direction, or any axis velocity. Paused and settled flights have no
    /// envelope to retime. Nonpositive and nonfinite durations are ignored.
    pub fn retime_to_duration(&mut self, seconds: f32) {
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        let natural = self.settle_duration_s();
        if natural == 0.0 {
            return;
        }
        self.spec = self.spec.retimed((natural / seconds).min(f32::MAX));

        // The first fit is exact for a launch at rest. Keeping physical
        // velocity instead of scaling it with the clock changes the envelope.
        // Correct a late tail once, outside the per-frame path. Below the
        // solver's time floor a second estimate would only measure the floor.
        if seconds >= crate::spring::MIN_SETTLE_S as f32
            && self.spec.damping > 0.0
            && (self.radius.velocity != 0.0 || self.axes.iter().any(|a| a.velocity != 0.0))
        {
            let fitted = self.settle_duration_s();
            if fitted > seconds {
                self.spec = self.spec.retimed(fitted / seconds);
            }
        }
    }

    /// Current [`FlipTransform`] relative to [`Self::to_rect`] without advancing time.
    #[inline]
    pub fn sample(&self) -> FlipTransform {
        self.transform(self.axes.map(|a| a.value), self.radius.value)
    }

    /// Advances all springs by `dt_s` seconds (no-op while scrubbing) and returns the updated
    /// [`FlipTransform`].
    pub fn step(&mut self, dt_s: f32) -> FlipTransform {
        if self.reduced_motion {
            self.retarget_springs();
        } else if self.scrub.is_none() {
            for axis in &mut self.axes {
                axis.step(&self.spec, dt_s);
            }
            self.radius.step(&self.spec, dt_s);
        }
        self.sample()
    }

    /// Evaluates the exact analytical transform and 4-axis velocity `[vx, vy, vw, vh]` at `t_s`
    /// seconds from now without mutating `self` (each axis via [`SpringState::eval_at`]).
    ///
    /// Web hosts call this with a WAAPI animation's `currentTime / 1000.0` to recover the live
    /// pose and velocity before launching a velocity-preserving replacement animation. While
    /// scrubbing, returns the scrub pose with zero velocity. Under reduced motion, returns the
    /// snapped target pose with zero velocity (what the next [`Self::step`] produces, even
    /// while scrubbing).
    pub fn eval_at(&self, t_s: f32) -> (FlipTransform, [f32; 4]) {
        if self.reduced_motion {
            let mut snapped = *self;
            snapped.retarget_springs();
            return (snapped.sample(), [0.0; 4]);
        }
        if self.scrub.is_some() {
            return (self.sample(), [0.0; 4]);
        }
        let evaluated = self.axes.map(|a| a.eval_at(&self.spec, t_s));
        let radius = self.radius.eval_at(&self.spec, t_s).0;
        (
            self.transform(evaluated.map(|(v, _)| v), radius),
            evaluated.map(|(_, vel)| vel),
        )
    }

    /// Reverses direction mid-air (toward `from` ↔ toward `to`) preserving the live 4-axis
    /// velocity.
    pub fn reverse(&mut self) {
        self.scrub = None;
        self.forward = !self.forward;
        self.retarget_springs();
    }

    /// Moves the destination live (3-way `A -> B -> C` interruption, window resize, reflow)
    /// without resetting position or velocity. While scrubbing, the scrub pose is re-applied
    /// against the new destination.
    pub fn retarget_to(&mut self, new_to: HeroRect) {
        self.to = sanitize_rect(new_to);
        if let Some(scrub) = self.scrub {
            self.apply_scrub(scrub);
        } else {
            self.retarget_springs();
        }
    }

    /// Synchronously shifts the live pose, its target, and both endpoint rectangles by
    /// `(dx, dy)` without touching velocity (a scroll container carrying an in-flight element).
    /// Non-finite deltas are ignored.
    pub fn shift_by(&mut self, dx: f32, dy: f32) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        for rect in [&mut self.from, &mut self.to] {
            rect.x += dx;
            rect.y += dy;
        }
        for (axis, d) in [(CX, dx), (CY, dy)] {
            self.axes[axis].value += d;
            self.axes[axis].target += d;
        }
    }

    /// Pauses spring integration and poses the element at `progress` along from→to (clamped to
    /// `[0.0, 1.0]`) plus a free 2D `drag_offset` in dp (e.g. an edge-swipe-back finger).
    pub fn scrub(&mut self, progress: f32, drag_offset: (f32, f32)) -> FlipTransform {
        let scrub = Scrub {
            progress: finite_or(progress, 0.0).clamp(0.0, 1.0),
            drag: (finite_or(drag_offset.0, 0.0), finite_or(drag_offset.1, 0.0)),
        };
        self.scrub = Some(scrub);
        self.apply_scrub(scrub);
        self.sample()
    }

    /// Hands control from scrubbing back to the springs toward `to` (`commit_to_target`) or
    /// `from`, seeding the center axes with the exact 2D finger velocity `(vel_x, vel_y)` in
    /// dp/s.
    ///
    /// Width, height, and radius receive the matching progress rate: the finger velocity
    /// projected onto the from→to center delta, scaled by each axis's from→to change (zero
    /// when the centers coincide; use [`Self::release_with_progress_velocity`] for a gesture
    /// measured in progress). Non-finite velocities are treated as `0.0`.
    pub fn release(&mut self, vel_x: f32, vel_y: f32, commit_to_target: bool) {
        let (vx, vy) = (finite_or(vel_x, 0.0), finite_or(vel_y, 0.0));
        let (g_from, g_to) = (geometry(self.from), geometry(self.to));
        let (dx, dy) = (
            f64::from(g_to[CX] - g_from[CX]),
            f64::from(g_to[CY] - g_from[CY]),
        );
        let len_sq = dx * dx + dy * dy;
        let rate = if len_sq > MIN_DELTA_SQ {
            (f64::from(vx) * dx + f64::from(vy) * dy) / len_sq
        } else {
            0.0
        };
        self.launch(rate, Some((vx, vy)), commit_to_target);
    }

    /// Hands control from scrubbing back to the springs toward `to` (`commit_to_target`) or
    /// `from` with a normalized progress velocity `progress_per_s` (progress/s along from→to,
    /// e.g. an edge-swipe-back gesture).
    ///
    /// Every axis (center x/y, width, height, radius) receives `progress_per_s` times its own
    /// from→to change, so flights whose endpoints share a center (centered modal expansion,
    /// in-place resize, radius-only morph) keep the gesture's momentum. Non-finite rates are
    /// treated as `0.0`.
    pub fn release_with_progress_velocity(&mut self, progress_per_s: f32, commit_to_target: bool) {
        self.launch(f64::from(finite_or(progress_per_s, 0.0)), None, commit_to_target);
    }

    /// Ends scrubbing, seeds all five springs with `rate` progress/s along from→to (the center
    /// axes with `center_velocity` instead when given), and retargets toward
    /// [`Self::target_rect`].
    fn launch(&mut self, rate: f64, center_velocity: Option<(f32, f32)>, commit_to_target: bool) {
        self.scrub = None;
        self.forward = commit_to_target;
        let along = |from: f32, to: f32| (rate * f64::from(to - from)) as f32;
        let (g_from, g_to) = (geometry(self.from), geometry(self.to));
        for (axis, (from, to)) in self.axes.iter_mut().zip(g_from.into_iter().zip(g_to)) {
            axis.velocity = along(from, to);
        }
        if let Some((vx, vy)) = center_velocity {
            self.axes[CX].velocity = vx;
            self.axes[CY].velocity = vy;
        }
        self.radius.velocity = along(self.from.border_radius, self.to.border_radius);
        self.retarget_springs();
    }

    /// Rectangle the springs currently fly toward.
    #[inline]
    fn target_rect(&self) -> HeroRect {
        if self.forward { self.to } else { self.from }
    }

    /// Points all five springs at [`Self::target_rect`] (keeping value and velocity), snapping
    /// there instead under reduced motion.
    fn retarget_springs(&mut self) {
        self.apply_target(self.reduced_motion);
    }

    fn apply_target(&mut self, snap: bool) {
        let target = self.target_rect();
        for (axis, t) in self.axes.iter_mut().zip(geometry(target)) {
            axis.target = t;
        }
        self.radius.target = target.border_radius;
        if snap {
            self.scrub = None;
            for axis in &mut self.axes {
                axis.snap_to_target();
            }
            self.radius.snap_to_target();
        }
    }

    /// Ends a scrub or flight on its current destination, including the
    /// original source after a cancellation. Future retargets may animate.
    pub fn snap_to_target(&mut self) {
        self.apply_target(true);
    }

    fn apply_scrub(&mut self, scrub: Scrub) {
        let pose = self.from.lerp(self.to, scrub.progress);
        let mut g = geometry(pose);
        g[CX] += scrub.drag.0;
        g[CY] += scrub.drag.1;
        for (axis, v) in self.axes.iter_mut().zip(g) {
            axis.value = v;
            axis.velocity = 0.0;
        }
        self.radius.value = pose.border_radius;
        self.radius.velocity = 0.0;
    }

    /// Builds the transform for 4-axis geometry `g` and `radius`, reporting progress as the
    /// scrub progress or the least-squares projection of `g` onto the from→to geometry delta.
    fn transform(&self, g: [f32; 4], radius: f32) -> FlipTransform {
        let w = g[W].max(0.0);
        let h = g[H].max(0.0);
        let current = HeroRect::new(g[CX] - 0.5 * w, g[CY] - 0.5 * h, w, h, radius.max(0.0));
        let progress = match self.scrub {
            Some(scrub) => scrub.progress,
            None => self.projected_progress(g, radius),
        };
        FlipTransform::from_rects(current, self.to, progress)
    }

    /// Least-squares progress of geometry `g` along the from→to geometry delta, falling back to
    /// the radius ratio for a radius-only morph.
    fn projected_progress(&self, g: [f32; 4], radius: f32) -> f32 {
        let (g_from, g_to) = (geometry(self.from), geometry(self.to));
        let (mut num, mut den) = (0.0_f64, 0.0_f64);
        for i in 0..4 {
            let d = f64::from(g_to[i]) - f64::from(g_from[i]);
            num += (f64::from(g[i]) - f64::from(g_from[i])) * d;
            den += d * d;
        }
        let d_radius = f64::from(self.to.border_radius) - f64::from(self.from.border_radius);
        if den > MIN_DELTA_SQ {
            (num / den) as f32
        } else if d_radius.abs() > MIN_RADIUS_DELTA {
            ((f64::from(radius) - f64::from(self.from.border_radius)) / d_radius) as f32
        } else if self.forward {
            1.0
        } else {
            0.0
        }
    }
}

/// Inverse scale `(1 / scale_x, 1 / scale_y)` a child applies to cancel its FLIP-scaled
/// ancestor's distortion (keeps text, icons, and avatars undistorted during `layout` flights).
///
/// Scales are clamped to `>= 1e-3`; non-finite scales count as `1.0`.
#[inline]
pub fn inverse_child_scale(scale_x: f32, scale_y: f32) -> (f32, f32) {
    (1.0 / sanitize_scale(scale_x), 1.0 / sanitize_scale(scale_y))
}

/// Elliptical corner radii `(rx, ry)` in pre-scale units that render as a circular `radius` dp
/// corner after a non-uniform FLIP scale `(scale_x, scale_y)` (CSS
/// `border-radius: rx / ry`).
///
/// Negative or non-finite radii count as `0.0`; scales follow [`inverse_child_scale`].
#[inline]
pub fn compensated_border_radius(radius: f32, scale_x: f32, scale_y: f32) -> (f32, f32) {
    let r = non_negative_or(radius, 0.0);
    let (inv_x, inv_y) = inverse_child_scale(scale_x, scale_y);
    (r * inv_x, r * inv_y)
}

/// Cross-fade opacities `(src_opacity, dst_opacity)` at `progress` (clamped to `[0.0, 1.0]`,
/// NaN as `0.0`) for two shared elements flying along the same trajectory.
///
/// One layer always stays fully opaque (`dst` fades in over the first half, `src` fades out
/// over the second), so the source-over composite coverage `1 - (1 - src) (1 - dst)` stays
/// exactly `1.0` in either stacking order. A linear cross-fade (`1 - p`, `p`) dips to `0.75`
/// coverage at `p = 0.5`, letting the background show through mid-flight.
#[inline]
pub fn alpha_compensated_crossfade(progress: f32) -> (f32, f32) {
    let p = finite_or(progress, 0.0).clamp(0.0, 1.0);
    ((2.0 * (1.0 - p)).min(1.0), (2.0 * p).min(1.0))
}

#[inline]
fn sanitize_scale(s: f32) -> f32 {
    if s.is_finite() { s.max(MIN_SCALE) } else { 1.0 }
}

#[inline]
fn sanitize_rect(r: HeroRect) -> HeroRect {
    HeroRect::new(
        finite_or(r.x, 0.0),
        finite_or(r.y, 0.0),
        non_negative_or(r.width, 0.0),
        non_negative_or(r.height, 0.0),
        non_negative_or(r.border_radius, 0.0),
    )
}

/// `[center_x, center_y, width, height]` of a sanitized rectangle.
#[inline]
fn geometry(r: HeroRect) -> [f32; 4] {
    [r.x + 0.5 * r.width, r.y + 0.5 * r.height, r.width, r.height]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retime_keeps_live_state_and_snap_respects_the_current_direction() {
        let from = HeroRect::new(5.0, 15.0, 30.0, 60.0, 8.0);
        let to = HeroRect::new(280.0, 400.0, 90.0, 120.0, 24.0);
        let mut f = FlipFlight4D::new(from, to, SpringSpec::gentle());
        f.step(0.045);
        let before = f;
        for invalid in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            f.retime_to_duration(invalid);
            assert_eq!(f, before);
        }
        f.retime_to_duration(0.2);
        assert_eq!(f.sample(), before.sample());
        assert_eq!(f.velocity(), before.velocity());
        assert_ne!(f.spec(), before.spec());
        assert!(f.settle_duration_s() < 0.21);
        f.scrub(0.6, (5.0, -2.0));
        let paused = f;
        f.retime_to_duration(0.4);
        assert_eq!(f, paused);
        f.release(110.0, -85.0, false);
        f.retime_to_duration(0.1);
        assert_eq!(f.velocity()[..2], [110.0, -85.0]);
        f.snap_to_target();
        assert_eq!(f.sample().current_rect, from);
        assert!(f.is_settled() && !f.is_forward());
        f.reverse();
        assert!(!f.is_settled());
        f.snap_to_target();
        assert_eq!(f.sample().current_rect, to);
        assert_eq!(f.velocity(), [0.0; 4]);
        f.scrub(0.5, (1.0, -1.0));
        f.retarget_to(from);
        f.snap_to_target();
        assert_eq!(f.sample().current_rect, from);
    }
}
