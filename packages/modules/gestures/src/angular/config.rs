//! Zero-allocation single-pointer angular drag recognizer and physics state machine
//! ([`AngularDrag`], [`AngularDragConfig`]).
//!
//! Computes center-relative polar geometry (`atan2`), unwraps angles continuously across the
//! `±π` seam without jumps, filters center dead-zone noise (`min_radius`), supports both bounded
//! rotary dials (with asymptotic [`RubberBandSpec`] overscroll resistance and spring-back) and
//! unbounded inertial spinners, tracks filtered angular velocity (`rad/s`), runs closed-form
//! inertial [`DecayState`] coasting and [`SpringState`] detent settling, emits detent-crossing
//! events for tactile feedback, and respects `prefers-reduced-motion`.

use core::f32::consts::{PI, TAU};

use nativeview_physics::{
    DecaySpec, RubberBandSpec, SpringSpec, VelocityMs, VelocityTrackerConfig,
};

/// Typed signed detent index reported by [`super::AngularDrag`] / [`super::AngularDragSample`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AngularDetentIndex(pub i32);

impl AngularDetentIndex {
    /// Returns the raw signed `i32` detent index.
    #[inline(always)]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Returns the raw signed `i32` detent index.
    #[inline(always)]
    pub const fn get(self) -> i32 {
        self.0
    }
}

impl From<i32> for AngularDetentIndex {
    #[inline(always)]
    fn from(v: i32) -> Self {
        Self(v)
    }
}

/// Default center dead-zone radius in logical dp.
pub const DEFAULT_ANGULAR_MIN_RADIUS: f32 = 12.0;

/// Default angular rubber-band asymptote past a hard bound (~26°).
pub const DEFAULT_ANGULAR_RUBBER_BAND_RANGE_RAD: f32 = 0.45;

/// Default maximum angular velocity (rad/s, 40 turns/s).
pub const DEFAULT_MAX_ANGULAR_VELOCITY_RAD_S: f32 = 40.0 * TAU;

/// Default angular decay stop threshold (rad/s, ~4.6°/s).
pub const DEFAULT_ANGULAR_STOP_VELOCITY_RAD_S: f32 = 0.08;

/// Shortest signed angular delta in `(-π, π]`, unwrapping smoothly across the `±π` seam.
///
/// Non-finite inputs return `0.0`.
#[inline]
pub fn wrap_angle_delta(delta_rad: f32) -> f32 {
    if !delta_rad.is_finite() {
        return 0.0;
    }
    let wrapped = (delta_rad + PI).rem_euclid(TAU) - PI;
    if wrapped == -PI { PI } else { wrapped }
}

/// Normalizes an angle into `[0, 2π)`. Non-finite inputs return `0.0`.
#[inline]
pub fn wrap_angle_0_tau(angle_rad: f32) -> f32 {
    if !angle_rad.is_finite() {
        return 0.0;
    }
    let w = angle_rad.rem_euclid(TAU);
    if w >= TAU || w == 0.0 { 0.0 } else { w }
}

/// Signed whole rotations completed (`trunc(angle_rad / 2π)`).
#[inline]
pub fn signed_turns(angle_rad: f32) -> i32 {
    if !angle_rad.is_finite() {
        return 0;
    }
    let t = (f64::from(angle_rad) / core::f64::consts::TAU).trunc();
    t.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// Maps `target_polar` (from `atan2`) to the equivalent angle (`target_polar + k * 2π`) nearest to
/// `reference_rad`. Useful for click-to-jump dials whose sweep crosses `±π`.
#[inline]
pub fn nearest_equivalent_angle(target_polar: f32, reference_rad: f32) -> f32 {
    if !target_polar.is_finite() || !reference_rad.is_finite() {
        return 0.0;
    }
    reference_rad + wrap_angle_delta(target_polar - reference_rad)
}

/// Configurable pivot around which [`AngularDrag`] measures polar angle and radius.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum AngularPivot {
    /// Geometric center of the node (`(width * 0.5, height * 0.5)`).
    #[default]
    Center,
    /// Explicit local offset `(x, y)` in logical dp from the node's top-left corner.
    Offset {
        /// Horizontal pivot coordinate (dp).
        x: f32,
        /// Vertical pivot coordinate (dp).
        y: f32,
    },
    /// Fractional coordinates `(x * width, y * height)` relative to the node's box.
    Normalized {
        /// Horizontal fraction (`0.5` = center).
        x: f32,
        /// Vertical fraction (`0.5` = center).
        y: f32,
    },
}

impl AngularPivot {
    /// Resolves this pivot in node-local logical coordinates for a box of `(width, height)`.
    #[inline]
    pub fn resolve(self, width: f32, height: f32) -> (f32, f32) {
        let w = if width.is_finite() && width > 0.0 { width } else { 0.0 };
        let h = if height.is_finite() && height > 0.0 { height } else { 0.0 };
        match self {
            Self::Center => (w * 0.5, h * 0.5),
            Self::Offset { x, y } => (
                if x.is_finite() { x } else { w * 0.5 },
                if y.is_finite() { y } else { h * 0.5 },
            ),
            Self::Normalized { x, y } => (
                w * if x.is_finite() { x } else { 0.5 },
                h * if y.is_finite() { y } else { 0.5 },
            ),
        }
    }
}

/// Rotation range policy for [`AngularDrag`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum AngularBounds {
    /// Infinite multi-turn rotation (jog wheel / inertial spinner).
    #[default]
    Unbounded,
    /// Clamped range `[min_rad, max_rad]` with optional asymptotic rubber-band overscroll.
    Bounded {
        /// Lower angular bound (radians).
        min_rad: f32,
        /// Upper angular bound (radians).
        max_rad: f32,
        /// Optional rubber-band resistance past the bounds (`None` = hard clamp).
        rubber_band: Option<RubberBandSpec>,
        /// Asymptotic visual overscroll ceiling in radians (default
        /// [`DEFAULT_ANGULAR_RUBBER_BAND_RANGE_RAD`]).
        rubber_band_range_rad: f32,
    },
}

impl AngularBounds {
    /// Infinite multi-turn rotation.
    #[inline]
    pub const fn unbounded() -> Self {
        Self::Unbounded
    }

    /// Hard-clamped angular bounds `[min_rad, max_rad]` without rubber-banding.
    #[inline]
    pub const fn bounded(min_rad: f32, max_rad: f32) -> Self {
        Self::Bounded {
            min_rad,
            max_rad,
            rubber_band: None,
            rubber_band_range_rad: DEFAULT_ANGULAR_RUBBER_BAND_RANGE_RAD,
        }
    }

    /// Bounded angular range with Apple-style asymptotic rubber-band resistance past ends.
    #[inline]
    pub const fn bounded_apple(min_rad: f32, max_rad: f32) -> Self {
        Self::Bounded {
            min_rad,
            max_rad,
            rubber_band: Some(RubberBandSpec::APPLE),
            rubber_band_range_rad: DEFAULT_ANGULAR_RUBBER_BAND_RANGE_RAD,
        }
    }

    /// Bounded angular range with a custom [`RubberBandSpec`] and angular asymptote `range_rad`.
    #[inline]
    pub const fn bounded_with_rubber_band(
        min_rad: f32,
        max_rad: f32,
        rubber_band: RubberBandSpec,
        range_rad: f32,
    ) -> Self {
        Self::Bounded {
            min_rad,
            max_rad,
            rubber_band: Some(rubber_band),
            rubber_band_range_rad: range_rad,
        }
    }

    /// Normalized `(lo, hi)` when bounded and finite, else `None`.
    #[inline]
    pub fn range(self) -> Option<(f32, f32)> {
        match self {
            Self::Unbounded => None,
            Self::Bounded {
                min_rad, max_rad, ..
            } if min_rad.is_finite() && max_rad.is_finite() => {
                Some((min_rad.min(max_rad), min_rad.max(max_rad)))
            }
            Self::Bounded { .. } => None,
        }
    }

    /// Clamps `angle_rad` into bounds when bounded.
    #[inline]
    pub fn clamp(self, angle_rad: f32) -> f32 {
        let a = if angle_rad.is_finite() { angle_rad } else { 0.0 };
        match self.range() {
            Some((lo, hi)) => a.clamp(lo, hi),
            None => a,
        }
    }

    #[inline]
    pub(super) fn rubber_band_params(self) -> Option<(RubberBandSpec, f32)> {
        match self {
            Self::Bounded {
                rubber_band: Some(spec),
                rubber_band_range_rad,
                ..
            } => {
                let range = if rubber_band_range_rad.is_finite() && rubber_band_range_rad > 1e-4 {
                    rubber_band_range_rad
                } else {
                    DEFAULT_ANGULAR_RUBBER_BAND_RANGE_RAD
                };
                Some((spec, range))
            }
            _ => None,
        }
    }
}

/// Applies [`RubberBandSpec::forward`] in radian space with asymptote `range_rad`.
#[inline]
pub(super) fn angular_rubber_forward(spec: RubberBandSpec, raw_overscroll: f32, range_rad: f32) -> f32 {
    if !raw_overscroll.is_finite() || raw_overscroll == 0.0 {
        return 0.0;
    }
    let d_ref = if spec.min_viewport.is_finite() && spec.min_viewport > 1.0 {
        spec.min_viewport
    } else {
        200.0
    };
    let scale = d_ref / range_rad;
    spec.forward(raw_overscroll * scale, d_ref) / scale
}

/// Exact inverse of [`angular_rubber_forward`] for smooth drag pickup mid-spring.
#[inline]
pub(super) fn angular_rubber_inverse(spec: RubberBandSpec, visual_overscroll: f32, range_rad: f32) -> f32 {
    if !visual_overscroll.is_finite() || visual_overscroll == 0.0 {
        return 0.0;
    }
    let d_ref = if spec.min_viewport.is_finite() && spec.min_viewport > 1.0 {
        spec.min_viewport
    } else {
        200.0
    };
    let scale = d_ref / range_rad;
    spec.inverse(visual_overscroll * scale, d_ref) / scale
}

/// Uniform angular detent grid for tactile ticks and release snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AngularDetents {
    /// Angle (radians) of detent index `0`.
    pub origin_rad: f32,
    /// Angular spacing between adjacent detents (radians, `> 0`).
    pub spacing_rad: f32,
    /// Whether releasing a drag/coast springs onto the nearest detent (`true` by default).
    pub snap_on_release: bool,
}

impl AngularDetents {
    /// Detents spaced every `spacing_rad` radians starting from `0.0`.
    #[inline]
    pub const fn every_rad(spacing_rad: f32) -> Self {
        Self {
            origin_rad: 0.0,
            spacing_rad,
            snap_on_release: true,
        }
    }

    /// Detents spaced every `degrees` degrees starting from `0.0`.
    #[inline]
    pub fn every_deg(degrees: f32) -> Self {
        Self::every_rad(degrees.to_radians())
    }

    /// `divisions` equal intervals across `[origin_rad, origin_rad + span_rad]` (yielding
    /// `divisions + 1` stops including both ends for bounded dials, or `divisions` stops per turn
    /// when `span_rad == TAU`).
    #[inline]
    pub fn divisions(divisions: u32, origin_rad: f32, span_rad: f32) -> Self {
        let count = divisions.max(1) as f32;
        Self {
            origin_rad,
            spacing_rad: (span_rad.abs() / count).max(1e-4),
            snap_on_release: true,
        }
    }

    /// Sets the anchor angle of detent index `0`.
    #[must_use]
    #[inline]
    pub const fn origin(mut self, origin_rad: f32) -> Self {
        self.origin_rad = origin_rad;
        self
    }

    /// Sets whether releasing springs onto the nearest detent.
    #[must_use]
    #[inline]
    pub const fn snap_on_release(mut self, snap: bool) -> Self {
        self.snap_on_release = snap;
        self
    }

    #[inline]
    fn valid_spacing(self) -> Option<f32> {
        (self.spacing_rad.is_finite() && self.spacing_rad > 1e-6).then_some(self.spacing_rad)
    }

    /// Signed index of the nearest detent to `angle_rad`.
    #[inline]
    pub fn index_for(self, angle_rad: f32) -> i32 {
        let Some(step) = self.valid_spacing() else {
            return 0;
        };
        let origin = if self.origin_rad.is_finite() {
            self.origin_rad
        } else {
            0.0
        };
        let a = if angle_rad.is_finite() { angle_rad } else { origin };
        let k = ((f64::from(a) - f64::from(origin)) / f64::from(step)).round();
        k.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    }

    /// Angle (radians) of detent `index`.
    #[inline]
    pub fn angle_for(self, index: i32) -> f32 {
        let origin = if self.origin_rad.is_finite() {
            self.origin_rad
        } else {
            0.0
        };
        let step = self.valid_spacing().unwrap_or(0.0);
        (f64::from(origin) + f64::from(index) * f64::from(step)) as f32
    }

    /// Nearest `(index, angle_rad)` to `angle_rad`, clamped inside `bounds` when bounded.
    #[inline]
    pub fn nearest_in_bounds(self, angle_rad: f32, bounds: AngularBounds) -> (i32, f32) {
        let Some(step) = self.valid_spacing() else {
            let clamped = bounds.clamp(angle_rad);
            return (0, clamped);
        };
        let origin = if self.origin_rad.is_finite() {
            self.origin_rad
        } else {
            0.0
        };
        let clamped = bounds.clamp(angle_rad);
        let idx = self.index_for(clamped);
        let mut target = self.angle_for(idx);
        if let Some((lo, hi)) = bounds.range() {
            if target < lo - 1e-5 {
                let lo_idx = ((f64::from(lo) - f64::from(origin)) / f64::from(step)).ceil() as i32;
                let candidate = self.angle_for(lo_idx);
                if candidate <= hi + 1e-5 {
                    return (lo_idx, candidate.clamp(lo, hi));
                }
                return (idx, lo);
            }
            if target > hi + 1e-5 {
                let hi_idx = ((f64::from(hi) - f64::from(origin)) / f64::from(step)).floor() as i32;
                let candidate = self.angle_for(hi_idx);
                if candidate >= lo - 1e-5 {
                    return (hi_idx, candidate.clamp(lo, hi));
                }
                return (idx, hi);
            }
            target = target.clamp(lo, hi);
        }
        (idx, target)
    }
}

/// Configuration for [`AngularDrag`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AngularDragConfig {
    /// Center pivot for polar angle/radius computation.
    pub pivot: AngularPivot,
    /// Center dead-zone radius (dp) inside which angular samples are ignored to prevent `±180°`
    /// flips near the origin.
    pub min_radius: f32,
    /// Bounded or unbounded rotation mode (with optional rubber-band overscroll).
    pub bounds: AngularBounds,
    /// Optional angular detent grid for ticks and spring-settle stops.
    pub detents: Option<AngularDetents>,
    /// Inertial deceleration curve (rad/s units).
    pub decay: DecaySpec,
    /// Closed-form spring used for rubber-band rebound and detent settling.
    pub spring: SpringSpec,
    /// EMA velocity tracker parameters (rad/s units).
    pub velocity: VelocityTrackerConfig,
    /// Whether release velocity launches inertial coasting (`true` by default).
    pub inertia: bool,
    /// Respect `prefers-reduced-motion` (snaps cleanly to bounds/nearest detent without inertial
    /// spin or spring oscillation).
    pub reduced_motion: bool,
}

impl AngularDragConfig {
    /// Default radian-scaled inertial decay (`0.997 / ms`, stops below `0.08 rad/s`).
    pub const DEFAULT_DECAY: DecaySpec = DecaySpec {
        deceleration_per_ms: nativeview_physics::DecelerationPerMs(0.997),
        stop_velocity_eps: DEFAULT_ANGULAR_STOP_VELOCITY_RAD_S,
        max_velocity: DEFAULT_MAX_ANGULAR_VELOCITY_RAD_S,
    };

    /// Default angular settle spring (responsive, low overshoot, tuned for radian displacements).
    pub const DEFAULT_SPRING: SpringSpec = SpringSpec {
        stiffness: 340.0,
        damping: 28.0,
        mass: 1.0,
        rest_displacement: 1e-3,
        rest_velocity: 1e-2,
    };

    /// Default EMA velocity tracker tuned for angular drag (`rad/s`).
    pub const DEFAULT_VELOCITY: VelocityTrackerConfig = VelocityTrackerConfig {
        alpha: 0.65,
        pause_reset_ms: VelocityMs(100),
        min_dt_ms: VelocityMs(8),
        max_velocity: DEFAULT_MAX_ANGULAR_VELOCITY_RAD_S,
    };

    /// Unbounded inertial angular drag with center pivot and `12 dp` dead-zone.
    #[inline]
    pub const fn new() -> Self {
        Self {
            pivot: AngularPivot::Center,
            min_radius: DEFAULT_ANGULAR_MIN_RADIUS,
            bounds: AngularBounds::Unbounded,
            detents: None,
            decay: Self::DEFAULT_DECAY,
            spring: Self::DEFAULT_SPRING,
            velocity: Self::DEFAULT_VELOCITY,
            inertia: true,
            reduced_motion: false,
        }
    }

    /// Sets the pivot point.
    #[must_use]
    #[inline]
    pub const fn pivot(mut self, pivot: AngularPivot) -> Self {
        self.pivot = pivot;
        self
    }

    /// Sets the center dead-zone radius in logical dp.
    #[must_use]
    #[inline]
    pub const fn min_radius(mut self, min_radius: f32) -> Self {
        self.min_radius = min_radius;
        self
    }

    /// Sets bounded or unbounded rotation mode.
    #[must_use]
    #[inline]
    pub const fn bounds(mut self, bounds: AngularBounds) -> Self {
        self.bounds = bounds;
        self
    }

    /// Configures optional angular detents.
    #[must_use]
    #[inline]
    pub const fn detents(mut self, detents: Option<AngularDetents>) -> Self {
        self.detents = detents;
        self
    }

    /// Sets the inertial decay specification (rad/s units).
    #[must_use]
    #[inline]
    pub const fn decay(mut self, decay: DecaySpec) -> Self {
        self.decay = decay;
        self
    }

    /// Sets the spring specification for rubber-band rebound and detent settling.
    #[must_use]
    #[inline]
    pub const fn spring(mut self, spring: SpringSpec) -> Self {
        self.spring = spring;
        self
    }

    /// Sets the velocity tracker configuration.
    #[must_use]
    #[inline]
    pub const fn velocity(mut self, velocity: VelocityTrackerConfig) -> Self {
        self.velocity = velocity;
        self
    }

    /// Enables or disables inertial coasting after release.
    #[must_use]
    #[inline]
    pub const fn inertia(mut self, inertia: bool) -> Self {
        self.inertia = inertia;
        self
    }

    /// Enables or disables reduced-motion mode (instant settle without inertial spin).
    #[must_use]
    #[inline]
    pub const fn reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }
}

impl Default for AngularDragConfig {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
