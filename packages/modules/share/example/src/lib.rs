//! Standalone interactive `nativeview-share` showcase crate (Skia desktop, iOS, and Web/WASM).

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

/// `ReactiveAppSpec` wiring [`app::ShareShowcaseApp`] into [`ReactiveSurfaceApp`] and `nv_get_interface`.
pub struct ShareShowcaseSpec;

impl ReactiveAppSpec for ShareShowcaseSpec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, app::ShareShowcaseApp::new)
    }
}

/// Host-agnostic `NvApp` exported by `libnativeview_share_showcase.{dylib,so,dll,a}`.
pub type ShareShowcaseNvApp = ReactiveSurfaceApp<ShareShowcaseSpec>;

/// Creates the root reactive surface mounting [`app::ShareShowcaseApp`].
#[must_use]
pub fn create_share_surface() -> ReactiveSurface {
    ShareShowcaseSpec::create_surface(SurfaceId::ROOT)
}

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(ShareShowcaseNvApp);
