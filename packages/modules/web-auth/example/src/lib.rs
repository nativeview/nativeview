//! Standalone runnable showcase app for `nativeview-web-auth`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod actions;
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

use crate::app::WebAuthShowcaseApp;

/// Creates the shared reactive surface hosting [`WebAuthShowcaseApp`].
#[must_use]
pub fn create_web_auth_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, WebAuthShowcaseApp::new)
}
