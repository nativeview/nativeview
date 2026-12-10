//! Backend-agnostic declarative motion engine primitives shared by
//! [`DeclarativeMotionTickHook`](crate::DeclarativeMotionTickHook) (native hosts via
//! `SurfaceRuntime`) and `nativeview-motion-skia`'s `MotionDriver`, so every host runs the same
//! spring physics, eased transitions, delay handling, velocity-preserving mid-flight retargeting,
//! and `prefers-reduced-motion` snapping with zero steady-state allocations.
//!
//! - [`ChannelAnim`] ([`ScalarAnim`], [`ColorAnim`], [`TransformAnim`]) — one animated value.
//! - [`NodeChannels`] — a node's background, border color, corner radius, opacity, text color,
//!   and transform channels, retargeted by [`ChannelMask`] and stepped together.
//! - [`RectChannels`] — a node's anchored layout rect `(x, y, width, height)`.

mod channel;
mod node;
mod rect;

pub use channel::{
    transform_differs, ChannelAnim, ChannelValue, ColorAnim, ScalarAnim, TransformAnim,
};
pub use node::{
    Channel, ChannelMask, ChannelStep, ChannelValues, NodeChannels, RetargetOutcome, SettledGroups,
};
pub use rect::{rect_axis_specs, RectChannels, RECT_AXIS_PROPS};

#[cfg(test)]
mod tests;
