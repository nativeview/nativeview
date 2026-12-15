//! Floating UI-grade pure-Rust anchored overlay collision-flipping, viewport clamping,
//! auto-sizing, arrow center tracking, and submenu safe-polygon hover corridor solver.
//!
//! Canonical zero-allocation implementation lives in [`nativeview_layout::overlay`].

pub use nativeview_layout::overlay::{
    compute_overlay_position, point_in_buffered_safe_polygon, point_in_safe_polygon, Alignment,
    ComputedPosition, Placement, Point, PositionOptions, Rect, Side, Size, Viewport,
};
