#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone runnable showcase app for `nativeview-motion`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
pub mod keyframes_card;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

use crate::app::MotionShowcaseApp;

/// Creates the shared reactive surface hosting [`MotionShowcaseApp`].
#[must_use]
pub fn create_showcase_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, MotionShowcaseApp::new)
}
