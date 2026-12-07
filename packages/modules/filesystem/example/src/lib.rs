//! Standalone pure-spec Desktop Skia showcase for `nativeview-filesystem`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

use crate::app::FilesystemShowcaseApp;

/// Creates the shared reactive surface hosting [`FilesystemShowcaseApp`].
#[must_use]
pub fn create_filesystem_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, FilesystemShowcaseApp::new)
}
