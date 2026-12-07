#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone interactive vector Canvas showcase built on `nativeview-view` and
//! `nativeview-canvas` (`DrawListRecorder`, `Canvas`, `CanvasPainter`, `paint_sparkline`, and
//! `parity::paint_canonical_parity_96x96`).

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod scenes;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

pub use app::ShowcaseApp;
pub use scenes::{
    build_showcase_draw_list, paint_showcase, SceneMetrics, CANVAS_HEIGHT, CANVAS_WIDTH,
};
pub use state::{CanvasScene, SceneParams, ShowcasePalette, ZOOM_LEVELS};
