//! Standalone pure-spec runnable showcase app for `nativeview-video`.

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

use crate::app::VideoShowcaseApp;

/// Creates the reactive surface hosting [`VideoShowcaseApp`].
#[must_use]
pub fn create_video_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, VideoShowcaseApp::new)
}
