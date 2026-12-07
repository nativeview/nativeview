//! Standalone runnable showcase app for `nativeview-haptics`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

use crate::app::HapticsShowcaseApp;

/// Creates the shared reactive surface hosting [`HapticsShowcaseApp`].
#[must_use]
pub fn create_haptics_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, HapticsShowcaseApp::new)
}
