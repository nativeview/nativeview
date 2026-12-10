//! Standalone Gesture Lab for `nativeview-gestures`: a transform canvas, swipe-to-dismiss cards in
//! a scroll view, long-press-to-drag reorder, and manual / custom recognizers with a live log.
//!
//! The same app runs on Skia desktop (`desktop`), the Web (`web_mount`), and every host that loads
//! an app library through `nv_get_interface` (macOS AppKit, iOS, Android, Flutter).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub mod desktop;
pub mod panels;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_app::{ReactiveAppSpec, ReactiveSurfaceApp};
use nativeview_view::ReactiveSurface;

pub use app::GestureShowcaseApp;

/// `ReactiveAppSpec` wiring [`GestureShowcaseApp`] into [`ReactiveSurfaceApp`] and
/// `nv_get_interface`.
pub struct GestureShowcaseSpec;

impl ReactiveAppSpec for GestureShowcaseSpec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, GestureShowcaseApp::new)
    }
}

/// The `NvApp` exported by `libnativeview_gestures_showcase.{dylib,so,dll,a}`.
pub type GestureShowcaseNvApp = ReactiveSurfaceApp<GestureShowcaseSpec>;

/// A root [`ReactiveSurface`] rendering [`GestureShowcaseApp`].
#[must_use]
pub fn create_gestures_surface() -> ReactiveSurface {
    GestureShowcaseSpec::create_surface(SurfaceId::ROOT)
}

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(GestureShowcaseNvApp);
