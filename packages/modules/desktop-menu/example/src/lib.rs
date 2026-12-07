//! Standalone pure-spec runnable showcase app for `nativeview-desktop-menu`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod actions;
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

use crate::app::DesktopMenuShowcaseApp;

/// Creates the reactive surface hosting [`DesktopMenuShowcaseApp`].
#[must_use]
pub fn create_desktop_menu_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, DesktopMenuShowcaseApp::new)
}
