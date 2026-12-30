//! Standalone runnable showcase app for `nativeview-motion`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
pub mod content_card;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod drag_timeline_card;
// Share the three demo views without linking the catalog's other widgets into this app.
#[path = "../../../../../examples/demos/src/demos/motion_catalog/gestures/mod.rs"]
mod gestures;
pub mod keyframes_card;
pub mod presence_card;
pub mod shared_elements_card;
pub mod state;
pub mod values_card;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_motion::value::provide_motion_values;
use nativeview_motion::MotionValues;
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::ReactiveSurface;

use crate::app::MotionShowcaseApp;

/// Creates a reactive surface hosting [`MotionShowcaseApp`] whose motion values live in
/// `values` (drive the same arena with the surface's backend hook).
#[must_use]
pub fn create_showcase_surface(values: MotionValues) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        MotionShowcaseApp::new()
    })
}

/// Shared frame of the showcase cards: a full-width, padded, rounded sunken column.
#[must_use]
pub fn card_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::col()
        .width_px(688.0)
        .padding(12.0)
        .radius(10.0)
        .border(1.0, theme.border.default)
        .bg(theme.surface.sunken)
}
