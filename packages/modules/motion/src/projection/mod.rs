//! FLIP layout projection and shared-element transitions.
//!
//! A node opts in through the `projection` field of [`crate::Motion`] ([`LayoutProjection`]):
//!
//! - [`LayoutAnimMode::Bounds`] (`.layout()`) — when the node's laid-out box moves or resizes
//!   (list insert/remove/reorder, accordion, sidebar toggle), it keeps painting at its previous
//!   rectangle and springs to the new one with a compositor `translate + scale` and a corner
//!   radius compensated for the scale.
//! - [`LayoutAnimMode::Position`] (`.layout_position()`) — the same, position only.
//! - [`LayoutAnimMode::PreserveAspect`] (`.layout_preserve_aspect()`) — counter-scales the node
//!   by the inverse of its animating ancestors' scale, so text, icons, and avatars keep their
//!   aspect ratio during the parent's flight.
//! - `layout_id` (`.layout_id("hero")`) — when a node with the same id mounts (or an owner is
//!   revealed by an unmount), it flies in the top layer from the previous owner's last visual
//!   rectangle ([`SharedElementConfig`]: `ScaleCorrect` / `ClipMorph` / `LiveTransfer`, `Morph` /
//!   `CrossFade`, reduced-motion `Instant` / `CrossFade`, departed TTL).
//!
//! [`ProjectionEngine`] is the shared state machine: `DeclarativeMotionTickHook` drives it on
//! native hosts (publish overrides) and the `compositor` `MotionDriver` on Skia/TUI; `nativeview-motion-web`
//! plays the same flights as WAAPI animations.

mod engine;
mod flight;
mod morph;
pub use morph::SharedSurfaceMorph;
mod observe;
mod resolve;
pub(crate) mod scale_correct;
mod scroll;
mod shared;
mod table;
mod text;
mod timing;
#[cfg(test)]
mod tests;
#[cfg(feature = "view")]
mod view;

pub use engine::{ProjectionEngine, ProjectionLayout, ProjectionSource};
pub use flight::{ProjectionCommand, ProjectionHandle};
pub use resolve::ProjectedPose;
pub use shared::MAX_DEPARTED;
pub use table::{
    authored_transform,
    read_layout_projection, write_layout_projection, LayoutAnimMode, LayoutProjection,
    LayoutProjectionView, ReducedMotionSharedMode, SharedContentMode, SharedElementConfig, SharedLayer,
    SharedTransitionMode, DEFAULT_DEPARTED_TTL_MS, DEFAULT_PROJECTION_SPRING, REDUCED_MOTION_FADE_MS,
};
#[cfg(feature = "view")]
pub use view::{
    layout_id_modifier, layout_modifier, layout_spring_modifier, LayoutGroup,
    LayoutProjectionModifier,
};
