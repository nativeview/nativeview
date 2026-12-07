//! Standalone interactive vector SVG showcase built on `nativeview-view` and `nativeview-svg`
//! (`Svg`, `SvgPicture`, `VectorShape`, `FillRule`, `Paint::CurrentColor`, `StrokeCap`/`StrokeJoin`,
//! `parse_svg_path_data`, and RTL `mirror_directional`).

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod scenes;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

pub use app::ShowcaseApp;
pub use scenes::{build_showcase_picture, SceneMetrics, SVG_HEIGHT, SVG_WIDTH};
pub use state::{SceneParams, ShowcaseScene, ShowcaseTint, ZOOM_LEVELS};

/// Constructs a standalone [`ReactiveSurface`] hosting [`ShowcaseApp`].
#[must_use]
pub fn create_showcase_surface(surface_id: SurfaceId) -> ReactiveSurface {
    ReactiveSurface::new(surface_id, ShowcaseApp::new)
}
