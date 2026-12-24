//! Standalone interactive `nativeview-gpu-canvas` showcase across Skia desktop/headless
//! (`GpuCanvasRenderer` + `GpuSurfaceSkiaSystem`) and Web/WASM (`CanvasWebSystem`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod presets;
#[cfg(not(target_arch = "wasm32"))]
pub mod raster;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::ShowcaseApp;
pub use state::{
    PickedInfo, SceneController, ScenePreset, SceneTelemetry, VIEWPORT_HEIGHT, VIEWPORT_WIDTH,
};
