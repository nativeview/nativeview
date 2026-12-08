//! Standalone interactive `nativeview-adaptive-paint` showcase exercising `SystemColor`,
//! `SemanticTone`, `AdaptiveColor`, `TypedStyleAdaptiveExt`, `AdaptiveNodeExt`, and sparse
//! `nv.adaptive_paint` `NodeStore` rows across Skia desktop and Web/WASM.

pub mod app;
pub mod state;

#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;

#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::ShowcaseApp;
