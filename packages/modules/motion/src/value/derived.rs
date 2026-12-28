//! Derived motion values: scalar and color mappings ([`ScalarMapping`], [`ColorMapping`]) and
//! the per-kind evaluation the [`MotionValueArena`](super::MotionValueArena) runs in
//! topological order every tick.

use nativeview_abi::ColorRgba;
use nativeview_physics::SpringSpec;

use super::interpolate::{ColorLut, Extrapolation, InterpolateLut};

/// Half-width of the central difference used for mapped velocities.
const MAP_DIFF_H: f32 = 1e-3;

/// Pure scalar mapping of a derived value (`use_derived_scalar`). Mappings are `Copy` and
/// side-effect free, so Web can apply them to every compiled WAAPI keyframe.
#[derive(Debug, Clone, Copy)]
pub enum ScalarMapping {
    /// [`interpolate`](super::interpolate) through a lookup table.
    Interpolate(InterpolateLut),
    /// `value * scale + offset`.
    Affine {
        /// Multiplier.
        scale: f32,
        /// Added after scaling.
        offset: f32,
    },
    /// Any pure function.
    Map(fn(f32) -> f32),
}

impl ScalarMapping {
    /// `interpolate(value, input, output, extrapolation)` as a mapping (up to 8 stops).
    #[inline]
    pub fn interpolate(input: &[f32], output: &[f32], extrapolation: Extrapolation) -> Self {
        Self::Interpolate(InterpolateLut::new(input, output, extrapolation))
    }

    /// Maps `value`.
    #[inline]
    pub fn eval(&self, value: f32) -> f32 {
        match self {
            Self::Interpolate(lut) => lut.eval(value),
            Self::Affine { scale, offset } => value * scale + offset,
            Self::Map(f) => f(value),
        }
    }

    /// Velocity of the mapped value when the source moves at `velocity` (chain rule, central
    /// difference of the mapping around `value`).
    #[inline]
    pub fn velocity(&self, value: f32, velocity: f32) -> f32 {
        if velocity == 0.0 {
            return 0.0;
        }
        let slope = match self {
            Self::Affine { scale, .. } => *scale,
            _ => (self.eval(value + MAP_DIFF_H) - self.eval(value - MAP_DIFF_H)) / (2.0 * MAP_DIFF_H),
        };
        let v = slope * velocity;
        if v.is_finite() { v } else { 0.0 }
    }
}

/// Pure color mapping of a derived color value (`use_derived_color`).
#[derive(Debug, Clone, Copy)]
pub enum ColorMapping {
    /// [`interpolate_color`](super::interpolate_color) through a lookup table.
    Interpolate(ColorLut),
    /// Any pure function.
    Map(fn(f32) -> ColorRgba),
}

impl ColorMapping {
    /// `interpolate_color(value, input, colors, extrapolation)` as a mapping (up to 8 stops).
    #[inline]
    pub fn interpolate(input: &[f32], colors: &[ColorRgba], extrapolation: Extrapolation) -> Self {
        Self::Interpolate(ColorLut::new(input, colors, extrapolation))
    }

    /// Maps `value`.
    #[inline]
    pub fn eval(&self, value: f32) -> ColorRgba {
        match self {
            Self::Interpolate(lut) => lut.eval(value),
            Self::Map(f) => f(value),
        }
    }
}

/// How a motion value obtains its value each tick.
#[derive(Debug, Clone, Copy)]
pub enum ValueKind {
    /// Written by `set` / driven by `animate`.
    Source,
    /// A directly animated color. The scalar clock runs from zero to one per segment.
    ColorSource {
        /// Tint presented at the start of this segment.
        from: ColorRgba,
        /// Tint to reach at the end of this segment.
        to: ColorRgba,
    },
    /// Spring follower of `source` (`use_spring`).
    Spring {
        /// Followed value.
        source: u32,
        /// Follower physics.
        spec: SpringSpec,
    },
    /// `map(source)` (`use_derived_scalar`).
    Scalar {
        /// Mapped value.
        source: u32,
        /// Mapping.
        map: ScalarMapping,
    },
    /// `map(source)` as a color (`use_derived_color`).
    Color {
        /// Mapped value.
        source: u32,
        /// Mapping.
        map: ColorMapping,
    },
    /// Velocity of `source` (`use_velocity`).
    Velocity {
        /// Observed value.
        source: u32,
    },
    /// A derived color whose source was disposed (or never valid), frozen at its last color.
    /// (Scalar values in that situation become settable [`Self::Source`]s.)
    FrozenColor,
}

impl ValueKind {
    pub(super) fn tint(&self, progress: f32, fallback: ColorRgba) -> ColorRgba {
        match *self {
            Self::ColorSource { from, to } => super::interpolate::premultiplied_lerp(from, to, progress.clamp(0.0, 1.0)),
            _ => fallback,
        }
    }

    /// The upstream slot of a derived kind.
    #[inline]
    pub const fn source(&self) -> Option<u32> {
        match *self {
            Self::Source | Self::ColorSource { .. } | Self::FrozenColor => None,
            Self::Spring { source, .. }
            | Self::Scalar { source, .. }
            | Self::Color { source, .. }
            | Self::Velocity { source } => Some(source),
        }
    }

    /// Whether the value owns an animation clock (sources and spring followers).
    #[inline]
    pub const fn is_animated_root(&self) -> bool {
        matches!(self, Self::Source | Self::ColorSource { .. } | Self::Spring { .. })
    }

    /// Whether the value is a color (`MotionValue<ColorRgba>`).
    #[inline]
    pub const fn is_color(&self) -> bool {
        matches!(self, Self::Color { .. } | Self::ColorSource { .. } | Self::FrozenColor)
    }

    /// The kind a value of this kind becomes once its source is gone: frozen at its current
    /// value (scalars stay settable).
    #[inline]
    pub(super) const fn frozen(&self) -> Self {
        if self.is_color() { Self::FrozenColor } else { Self::Source }
    }

    /// `(value, velocity, color)` this kind derives from a source at `(value, velocity)`.
    #[inline]
    pub(super) fn derive_from(&self, value: f32, velocity: f32) -> (f32, f32, ColorRgba) {
        match self {
            Self::Scalar { map, .. } => (map.eval(value), map.velocity(value, velocity), ColorRgba::TRANSPARENT),
            Self::Color { map, .. } => (value, velocity, map.eval(value)),
            Self::Velocity { .. } => (velocity, 0.0, ColorRgba::TRANSPARENT),
            Self::Source | Self::ColorSource { .. } | Self::Spring { .. } | Self::FrozenColor => (value, velocity, ColorRgba::TRANSPARENT),
        }
    }
}
