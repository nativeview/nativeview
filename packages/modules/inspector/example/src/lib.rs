//! Standalone interactive `nativeview-inspector` showcase exercising `InspectorFlags`,
//! `InspectorNodeSnapshot`, `CompactEdges`, `LayoutWarningFlags`, `InspectorHeatTracker`,
//! `nativeview-inspector-skia` (`SkiaInspector` / `PaintLayer`), and `nativeview-inspector-web`
//! (`WebInspectorState` / `DomOverlayLayer`) across Skia desktop and Web/WASM.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
mod panels;
pub mod state;

#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;

#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::{ShowcaseApp, showcase_view};
