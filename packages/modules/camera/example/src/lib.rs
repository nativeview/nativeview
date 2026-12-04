//! Standalone multi-platform Camera reference app (`nativeview-camera`, `0x0019`, `nv.camera.preview`).
//!
//! Runs unchanged across macOS AppKit (`nv_macos_shell`), macOS/Linux/Windows Skia
//! (`nativeview-skia-shell`), iOS Simulator & device (`hosts/ios-shell`), Web (`getUserMedia` +
//! `CameraWebSystem`), Windows (`nv_windows_shell`), and Linux (`nv_gtk_shell`, `nv_qt_shell`).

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

use nativeview_abi::SurfaceId;
use nativeview_dioxus::{DioxusAppSpec, DioxusSurface, DioxusSurfaceApp};
use nativeview_engine::NvApp;

pub use app::CameraDemoApp;

/// `DioxusAppSpec` wiring `CameraDemoApp` into [`DioxusSurfaceApp`] and `nv_get_interface`.
pub struct CameraDemoSpec;

impl DioxusAppSpec for CameraDemoSpec {
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface {
        DioxusSurface::new(surface_id, CameraDemoApp)
    }
}

/// Host-agnostic `NvApp` implementation exported by `libnativeview_camera_demo.{dylib,so,dll,a}`.
pub type CameraDemoNvApp = DioxusSurfaceApp<CameraDemoSpec>;

/// Constructs a standalone [`DioxusSurface`] rendering [`CameraDemoApp`].
#[must_use]
pub fn create_camera_demo_surface(surface_id: SurfaceId) -> DioxusSurface {
    CameraDemoSpec::create_surface(surface_id)
}

/// Constructs a standalone [`CameraDemoNvApp`] for static hosts and integration tests.
#[must_use]
pub fn create_camera_demo_app(surface_id: SurfaceId) -> CameraDemoNvApp {
    CameraDemoNvApp::create(surface_id)
}

#[cfg(all(feature = "cdylib-export", not(target_arch = "wasm32")))]
mod cdylib_export {
    nativeview_engine::export_nv_app!(super::CameraDemoNvApp);
}
