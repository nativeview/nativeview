//! Standalone runnable showcase app for `nativeview-web-auth` (Skia desktop, iOS, and Web/WASM).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod actions;
pub mod app;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_app::{ReactiveAppSpec, ReactiveSurfaceApp};
use nativeview_view::ReactiveSurface;

use crate::app::WebAuthShowcaseApp;

/// `ReactiveAppSpec` wiring [`WebAuthShowcaseApp`] into [`ReactiveSurfaceApp`] and `nv_get_interface`.
pub struct WebAuthShowcaseSpec;

impl ReactiveAppSpec for WebAuthShowcaseSpec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, WebAuthShowcaseApp::new)
    }
}

/// Host-agnostic `NvApp` exported by `libnativeview_web_auth_showcase.{dylib,so,dll,a}`.
pub type WebAuthShowcaseNvApp = ReactiveSurfaceApp<WebAuthShowcaseSpec>;

/// Creates the shared reactive surface hosting [`WebAuthShowcaseApp`].
#[must_use]
pub fn create_web_auth_surface() -> ReactiveSurface {
    WebAuthShowcaseSpec::create_surface(SurfaceId::ROOT)
}

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(WebAuthShowcaseNvApp);
