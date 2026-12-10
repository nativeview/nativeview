//! Reactive-scope hooks (`feature = "view"`): create motion values owned by the current
//! component scope and disposed with it. Values come from the [`MotionValues`] arena provided
//! through context ([`provide_motion_values`]), or [`MotionValues::global`] otherwise. Provide one
//! arena per surface when a process hosts several (bindings are keyed by `NodeId`).

use nativeview_abi::ColorRgba;
use nativeview_reactive::{on_cleanup, provide_context, try_use_context};

use super::{ColorMapping, MotionValue, MotionValueType, MotionValues, ScalarMapping};
use crate::spring::SpringSpec;

/// Provides `values` to descendant components' motion value hooks.
#[inline]
pub fn provide_motion_values(values: MotionValues) {
    provide_context(values);
}

/// The arena motion value hooks use in the current scope.
#[inline]
pub fn use_motion_values() -> MotionValues {
    try_use_context::<MotionValues>().unwrap_or_else(MotionValues::global)
}

#[inline]
fn owned<T: MotionValueType>(value: MotionValue<T>) -> MotionValue<T> {
    on_cleanup(move || value.dispose());
    value
}

/// A source motion value starting at `initial`, disposed with the current scope.
#[inline]
pub fn use_motion_value(initial: f32) -> MotionValue<f32> {
    owned(use_motion_values().create(initial))
}

/// A value following `source` with spring physics.
#[inline]
pub fn use_spring(source: MotionValue<f32>, spec: SpringSpec) -> MotionValue<f32> {
    owned(source.values().spring(source, spec))
}

/// `map(source)`, e.g. [`ScalarMapping::interpolate`].
#[inline]
pub fn use_derived_scalar(source: MotionValue<f32>, map: ScalarMapping) -> MotionValue<f32> {
    owned(source.values().derived(source, map))
}

/// The color `map(source)`, e.g. [`ColorMapping::interpolate`].
#[inline]
pub fn use_derived_color(source: MotionValue<f32>, map: ColorMapping) -> MotionValue<ColorRgba> {
    owned(source.values().derived_color(source, map))
}

/// The velocity of `source` in units/s.
#[inline]
pub fn use_velocity(source: MotionValue<f32>) -> MotionValue<f32> {
    owned(source.values().velocity_of(source))
}
