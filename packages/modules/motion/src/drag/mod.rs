//! Gesture-driven physics: drags that move [`MotionValue`](crate::value::MotionValue)s with
//! rubber-band bounds, momentum, and snap points ([`DragConfig`], [`DragController`]), and
//! edge swipes that scrub a shared-element flight (`EdgeSwipeScrubController`, feature
//! `gestures`).
//!
//! The physics is single-sourced in `nativeview-physics` ([`RubberBandSpec`](crate::RubberBandSpec),
//! [`DecaySpec`](crate::DecaySpec), [`SpringSpec`](crate::SpringSpec)) and every release plays
//! through the value's composable animations, so a drag looks the same on every host that plays
//! `MotionValue`s (native publish overrides, Skia, Web Animations).
//!
//! With features `view` + `gestures`, `NodeMotionExt::drag` attaches the pan and the bindings
//! to a node:
//!
//! ```rust
//! # #[cfg(all(feature = "view", feature = "gestures"))] {
//! use nativeview_motion::{DragAxis, DragConfig, MotionValues, NodeMotionExt};
//! use nativeview_view::Node;
//!
//! let values = MotionValues::new();
//! let (x, y) = (values.create(0.0), values.create(0.0));
//! // A card that swipes left/right and settles in one of three slots.
//! let _card = Node::new().drag(
//!     DragConfig::new().axis(DragAxis::X).bounds_x(-320.0, 320.0).snap_points_x([-320.0, 0.0, 320.0]),
//!     x,
//!     y,
//! );
//! # }
//! ```

mod config;
mod controller;
mod controls;
#[cfg(feature = "gestures")]
mod edge_swipe;
mod pinch;
#[cfg(all(feature = "view", feature = "gestures"))]
mod view;

pub(crate) use config::DragRange;
pub use config::{DragAxis, DragBounds, DragConfig, DEFAULT_ELASTIC_VIEWPORT};
pub use controller::{DragCallback, DragController, DragState};
pub use controls::{use_drag_controls, DragControls};
#[cfg(feature = "gestures")]
pub use edge_swipe::{
    EdgeSwipeScrubConfig, EdgeSwipeScrubController, DEFAULT_COMMIT_PROGRESS, DEFAULT_COMMIT_VELOCITY,
    DEFAULT_SCRUB_TRAVEL_DP,
};
pub use pinch::{
    PinchZoomCallback, PinchZoomConfig, PinchZoomController, PinchZoomState,
    DEFAULT_ELASTIC_LOG_RANGE, DEFAULT_MAX_SCALE, DEFAULT_MIN_SCALE,
};
#[cfg(all(feature = "view", feature = "gestures"))]
pub use view::{
    drag_handle_modifier, drag_modifier, drag_with_controls_modifier, edge_swipe_scrub_modifier,
    pinch_zoom_modifier, DragHandleModifier, DragModifier, EdgeSwipeScrubModifier,
    PinchZoomModifier,
};
