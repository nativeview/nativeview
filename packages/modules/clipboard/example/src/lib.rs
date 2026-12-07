//! Standalone runnable showcase app for `nativeview-clipboard`.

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

use crate::app::ClipboardShowcaseApp;

/// Creates the shared reactive surface hosting [`ClipboardShowcaseApp`].
#[must_use]
pub fn create_clipboard_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, ClipboardShowcaseApp::new)
}
