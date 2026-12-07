#![cfg_attr(doctest, doc = include_str!("../README.md"))]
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

pub use app::ShowcaseApp;
pub use scenes::{build_showcase_picture, SceneMetrics, SVG_HEIGHT, SVG_WIDTH};
pub use state::{SceneParams, ShowcaseTint, SvgScene, ZOOM_LEVELS};
