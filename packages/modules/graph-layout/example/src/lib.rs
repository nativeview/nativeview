//! Standalone interactive `nativeview-graph-layout` showcase across Skia desktop/headless and
//! Web/WASM inline SVG.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod render;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::ShowcaseApp;
pub use render::{RenderedGraph, VIEWPORT_HEIGHT, VIEWPORT_WIDTH, build_rendered_graph};
pub use state::{GraphPreset, GraphSnapshot, ViewMode, compute_snapshot};
