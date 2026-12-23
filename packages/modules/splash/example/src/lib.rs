//! Standalone Cove-inspired `nativeview-splash` + `nativeview-motion` showcase crate
//! (Skia desktop, iOS, Android, macOS, and Web/WASM).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
pub mod cards;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub mod desktop;
pub mod home_view;
pub mod launch;
pub mod wallet_deck;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_app::{ReactiveAppSpec, ReactiveSurfaceApp};
use nativeview_view::ReactiveSurface;

/// `ReactiveAppSpec` wiring [`app::CoveSplashApp`] into [`ReactiveSurfaceApp`] and `nv_get_interface`.
pub struct CoveSplashSpec;

impl ReactiveAppSpec for CoveSplashSpec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, app::CoveSplashApp::new)
    }
}

/// Host-agnostic `NvApp` exported by `libnativeview_splash_showcase.{dylib,so,dll,a}`.
pub type CoveSplashNvApp = ReactiveSurfaceApp<CoveSplashSpec>;

/// Creates the root reactive surface mounting [`app::CoveSplashApp`].
#[must_use]
pub fn create_splash_surface() -> ReactiveSurface {
    CoveSplashSpec::create_surface(SurfaceId::ROOT)
}

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(CoveSplashNvApp);
