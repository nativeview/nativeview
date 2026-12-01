#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Web [`nve_backend_web::DomOverlayLayer`] leaf for the Native View Engine visual layout inspector.

pub mod state;
#[cfg(target_arch = "wasm32")]
pub mod dom;
#[cfg(target_arch = "wasm32")]
pub mod dom_view;

pub use nve_inspector::{
    InspectorFlags, InspectorHeatTracker, NodeHeat, DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};
pub use state::{SceneDirtyKind, WebBackendInspectorExt, WebInspectorState};
