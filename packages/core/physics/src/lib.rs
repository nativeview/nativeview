//! Zero-dependency, zero-allocation closed-form physics and timing-curve solvers shared across
//! `nativeview-layout`, `nativeview-motion`, `nativeview-ui`, and pluggable scroll/animation
//! engines.
//!
//! All value types are small `Copy` structs evaluated internally in `f64` for unconditional
//! numerical stability across arbitrary frame deltas while exposing ergonomic `f32` APIs.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod decay;
mod easing;
mod rubber_band;
mod smooth_wheel;
mod spring;
mod velocity;

pub use decay::{
    DecaySpec, DecayState, DecelerationPerMs, DEFAULT_DECELERATION_PER_MS, DEFAULT_MAX_VELOCITY,
    DEFAULT_STOP_VELOCITY_EPS,
};
pub use easing::{CubicBezier, EasingCurve, StepPosition};
pub use rubber_band::{RubberBandSpec, DEFAULT_MIN_RUBBER_VIEWPORT, DEFAULT_RUBBER_BAND_C};
pub use smooth_wheel::{SmoothWheelSpec, DEFAULT_SMOOTH_WHEEL_EPS};
pub use spring::{SpringSpec, SpringState, DEFAULT_REST_DISPLACEMENT, DEFAULT_REST_VELOCITY};
pub use velocity::{VelocityMs, VelocityTracker, VelocityTrackerConfig};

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
