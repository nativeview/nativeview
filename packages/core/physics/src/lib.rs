//! Zero-dependency, zero-allocation closed-form physics and timing-curve solvers shared across
//! Native View Engine's layout, scroll, motion, and UI layers.
//!
//! ![NativeView Analytical Spring and Decay Physics](https://nativeview.org/assets/docs/module-physics.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (which re-exports this crate as `nativeview::physics`). Depend on `nativeview-physics`
//! directly when building custom animations, inertial scroll controllers, or gesture recognizers
//! that need unconditionally stable analytical solvers with zero heap allocations.
//!
//! All value types are small `Copy` structs evaluated internally in `f64` for step-size-invariant
//! numerical stability across arbitrary frame deltas (`1ms`, `8.3ms`, `16.6ms`, or `250ms` hitches)
//! while exposing ergonomic `f32` APIs.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_physics::{
//!     CubicBezier, DecaySpec, DecayState, RubberBandSpec, SpringSpec, SpringState,
//! };
//!
//! // Closed-form interruptible spring:
//! let spec = SpringSpec::snappy();
//! let mut spring = SpringState::new(0.0, 100.0);
//! spring.step(&spec, 1.0 / 60.0);
//! assert!(spring.value > 0.0);
//!
//! // Inertial scroll momentum with exact stopping projection:
//! let decay = DecaySpec::apple();
//! let projected = decay.projected_distance(1200.0);
//! let mut momentum = DecayState::new(0.0, 1200.0);
//! momentum.step(&decay, 0.1);
//! assert!(momentum.value > 0.0 && momentum.value < projected);
//!
//! // Apple-style rubber-band overscroll and CSS cubic-bezier easing:
//! let damped = RubberBandSpec::APPLE.forward(80.0, 400.0);
//! assert!(damped > 0.0 && damped < 80.0);
//! assert!(CubicBezier::EASE_OUT.evaluate(0.5) > 0.5);
//! ```
//!
//! ## Architecture & Key Types
//!
//! - [`SpringSpec`] & [`SpringState`] — Analytical damped harmonic oscillator covering
//!   under-damped, critically-damped, and over-damped regimes with velocity-preserving retargeting,
//!   random-access evaluation ([`SpringState::eval_at`]), and exact settle time
//!   ([`SpringState::settle_duration_s`]).
//! - [`DecaySpec`] & [`DecayState`] — Exponential scroll deceleration with exact boundary
//!   intersection ([`DecaySpec::time_to_reach`]), snap-target launch velocity inversion, and
//!   random-access evaluation ([`DecayState::eval_at`], [`DecayState::eval_at_clamped`]).
//! - [`WaapiStop`], [`sample_spring_waapi_stops`] & [`sample_decay_waapi_stops`] — Allocation-free
//!   Web Animations keyframe sampling of spring and decay trajectories.
//! - [`FlipFlight4D`], [`HeroRect`] & [`FlipTransform`] — 4-axis spring-driven shared-element /
//!   FLIP flights with mid-flight retargeting, scroll shifting, and gesture scrubbing, plus
//!   [`inverse_child_scale`], [`compensated_border_radius`], and [`alpha_compensated_crossfade`].
//! - [`RubberBandSpec`] & [`StretchResistance`] — Resistance against a pull, with and without a
//!   limit, with exact forward/inverse mapping.
//! - [`Tether`] — A rigid body on an elastic strap that can be dragged, thrown and turned around.
//! - [`SmoothWheelSpec`] — Step-size-invariant exponential smoothing for discrete wheel detents.
//! - [`VelocityTracker`] & [`VelocityTrackerConfig`] — Zero-allocation EMA gesture velocity
//!   estimator.
//! - [`EasingCurve`], [`CubicBezier`], & [`StepPosition`] — CSS timing functions and normalized
//!   spring curves.
//! - [`StylusStrokePredictor`] & [`PalmRejectionFilter`] — Zero-allocation 240 Hz stylus ink
//!   prediction, W3C tilt/azimuth geometry, pressure shaping, and palm rejection.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod decay;
mod easing;
mod flip_4d;
mod hero_flip;
mod linear;
mod rubber_band;
mod scroll_timeline;
mod smooth_wheel;
mod spring;
mod stylus;
mod tether;
mod velocity;
mod vrr;
mod waapi;

pub use decay::{
    DecaySpec, DecayState, DecelerationPerMs, DEFAULT_DECELERATION_PER_MS, DEFAULT_MAX_VELOCITY,
    DEFAULT_STOP_VELOCITY_EPS,
};
pub use easing::{CubicBezier, EasingCurve, StepPosition};
pub use linear::{
    parse_css_linear_easing, LinearCurve, LinearEasingParseError, LinearStop, MAX_LINEAR_STOPS,
    MAX_POOL_ENTRIES, MAX_POOL_STOPS,
};
pub use flip_4d::{
    alpha_compensated_crossfade, compensated_border_radius, inverse_child_scale, FlipFlight4D,
};
pub use hero_flip::{FlipTransform, HeroRect};
pub use rubber_band::{RubberBandSpec, StretchResistance, DEFAULT_MIN_RUBBER_VIEWPORT, DEFAULT_RUBBER_BAND_C};
pub use scroll_timeline::{
    evaluate_keyframes, KeyframeStop, ScrollTimeline, ViewTimeline, ViewTimelineRange,
};
pub use smooth_wheel::{SmoothWheelSpec, DEFAULT_SMOOTH_WHEEL_EPS};
pub use spring::{
    SpringPreset, SpringSpec, SpringState, DEFAULT_REST_DISPLACEMENT, DEFAULT_REST_VELOCITY,
};
pub use stylus::{
    pressure_to_stroke_width, tilt_to_azimuth_altitude, PalmRejectionConfig, PalmRejectionFilter,
    PredictedStylusSample, StylusPredictorConfig, StylusSample, StylusStrokePredictor,
};
pub use tether::{Tether, TetherPose, TetherSpec};
pub use velocity::{VelocityMs, VelocityTracker, VelocityTrackerConfig};
pub use vrr::{
    PredictedTouchSample, TouchInputPredictor, TouchInputPredictorConfig, VrrFramePacer,
    VrrFramePacerConfig, VrrFrameRateRange, VrrTier,
};
pub use waapi::{sample_decay_waapi_stops, sample_spring_waapi_stops, WaapiStop};

/// Zero-cost `#[repr(transparent)]` microsecond timestamp or duration used by stylus/VRR solvers.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Micros(pub u64);

impl Micros {
    /// Zero microseconds (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the underlying `u64` microsecond value.
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Saturating difference `self - rhs` in microseconds.
    #[inline(always)]
    pub const fn saturating_sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }
}

impl From<u64> for Micros {
    #[inline(always)]
    fn from(v: u64) -> Self {
        Self(v)
    }
}

impl From<Micros> for u64 {
    #[inline(always)]
    fn from(v: Micros) -> Self {
        v.0
    }
}

impl core::fmt::Display for Micros {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[inline]
pub(crate) fn positive_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

#[inline]
pub(crate) fn non_negative_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        fallback
    }
}

#[inline]
pub(crate) fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}
