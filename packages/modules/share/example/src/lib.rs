//! Standalone interactive `nativeview-share` showcase crate (Skia desktop + Web/WASM).

pub mod actions;
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

/// Creates the root reactive surface mounting [`app::ShareShowcaseApp`].
#[must_use]
pub fn create_share_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, app::ShareShowcaseApp::new)
}
