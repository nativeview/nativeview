//! Standalone Skia desktop layout parity comparator for `nativeview-layout-yoga`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
mod scenes;
pub mod state;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;

/// Creates the reactive surface hosting [`ShowcaseApp`].
#[must_use]
pub fn create_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new)
}
