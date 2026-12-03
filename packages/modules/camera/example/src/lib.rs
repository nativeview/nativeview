//! Standalone multi-platform Camera reference app (`nve-camera`, `0x0019`, `nve.camera.preview`).
//!
//! Runs unchanged across macOS AppKit (`nve_macos_shell`), macOS/Linux/Windows Skia
//! (`nve-skia-shell`), iOS Simulator & device (`hosts/ios-shell`), Web (`getUserMedia` +
//! `CameraWebSystem`), Windows (`nve_windows_shell`), and Linux (`nve_gtk_shell`, `nve_qt_shell`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod actions;
pub mod app;
pub mod capture_options;
pub mod controls;
pub mod devices;
pub mod optics_controls;
pub mod state;
pub mod video_effects;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nve_abi::SurfaceId;
use nve_dioxus::{DioxusAppSpec, DioxusSurface, DioxusSurfaceApp};
use nve_engine::NveApp;

pub use app::CameraDemoApp;

/// `DioxusAppSpec` wiring `CameraDemoApp` into [`DioxusSurfaceApp`] and `nve_get_interface`.
pub struct CameraDemoSpec;

impl DioxusAppSpec for CameraDemoSpec {
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface {
        DioxusSurface::new(surface_id, CameraDemoApp)
    }
}

/// Host-agnostic `NveApp` implementation exported by `libnve_camera_demo.{dylib,so,dll,a}`.
pub type CameraDemoNveApp = DioxusSurfaceApp<CameraDemoSpec>;

/// Constructs a standalone [`DioxusSurface`] rendering [`CameraDemoApp`].
#[must_use]
pub fn create_camera_demo_surface(surface_id: SurfaceId) -> DioxusSurface {
    CameraDemoSpec::create_surface(surface_id)
}

/// Constructs a standalone [`CameraDemoNveApp`] for static hosts and integration tests.
#[must_use]
pub fn create_camera_demo_app(surface_id: SurfaceId) -> CameraDemoNveApp {
    CameraDemoNveApp::create(surface_id)
}

#[cfg(all(feature = "cdylib-export", not(target_arch = "wasm32")))]
mod cdylib_export {
    nve_engine::export_nve_app!(super::CameraDemoNveApp);
}
