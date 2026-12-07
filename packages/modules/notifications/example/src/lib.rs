//! Standalone runnable showcase app for `nativeview-notifications`.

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

use crate::app::NotificationsShowcaseApp;

/// Creates the shared reactive surface hosting [`NotificationsShowcaseApp`].
#[must_use]
pub fn create_notifications_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, NotificationsShowcaseApp::new)
}
