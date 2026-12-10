#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone runnable showcase app for `nativeview-motion`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
pub mod keyframes_card;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
pub mod values_card;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_motion::value::provide_motion_values;
use nativeview_motion::MotionValues;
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
