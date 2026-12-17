//! Backend-agnostic declarative motion engine primitives shared by
//! [`DeclarativeMotionTickHook`](crate::DeclarativeMotionTickHook) (native hosts via
//! `SurfaceRuntime`) and the `compositor` `MotionDriver`, so every host runs the same
//! spring physics, eased transitions, delay handling, velocity-preserving mid-flight retargeting,
//! and `prefers-reduced-motion` snapping with zero steady-state allocations.
//!
//! - [`ChannelAnim`] ([`ScalarAnim`], [`ColorAnim`], [`TransformAnim`]) — one animated value.
//! - [`NodeChannels`] — a node's background, border color, corner radius, opacity, text color,
//!   transform, corner-shape ([`CornerAnim`]) and filter-list ([`FilterAnim`]) channels, retargeted by
//!   [`ChannelMask`] and stepped together.
//! - [`RectChannels`] — a node's anchored layout rect `(x, y, width, height)`.
//! - [`KeyframePlayer`] — a node's `@keyframes` clocks ([`crate::Animations`]), evaluated over
//!   the transition-animated values.

mod channel;
mod corners;
mod filters;
mod keyframes;
mod node;
mod rect;

pub use channel::{ChannelAnim, ChannelValue, ColorAnim, ScalarAnim, TransformAnim};
pub use corners::{CornerAnim, CornerValue};
pub use filters::FilterAnim;
pub(crate) use keyframes::KeyframeTrackView;
pub use keyframes::{KeyframeChange, KeyframePlayer};
pub use node::{
    filter_list_of, Channel, ChannelMask, ChannelStep, ChannelValues, NodeChannels, RetargetOutcome, SettledGroups,
};
pub use rect::{rect_axes_differ, rect_axis_specs, RectChannels};

#[cfg(test)]
mod tests;
