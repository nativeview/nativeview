#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Web [`nativeview_backend_web::DomOverlayLayer`] leaf for the Native View Engine visual layout inspector.

pub mod state;
#[cfg(target_arch = "wasm32")]
pub mod dom;
#[cfg(target_arch = "wasm32")]
pub mod dom_view;
#[cfg(target_arch = "wasm32")]
pub mod shortcut;

pub use nativeview_inspector::{
    InspectorFlags, InspectorHeatTracker, NodeHeat, DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};
#[cfg(target_arch = "wasm32")]
pub use shortcut::{InspectorShortcutGuard, install_inspector_shortcut};
pub use state::{SceneDirtyKind, WebBackendInspectorExt, WebInspectorState};
