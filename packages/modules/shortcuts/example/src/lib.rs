//! Standalone interactive `nativeview-shortcuts` showcase across Skia desktop/headless and Web.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::{SHORTCUTS_SURFACE, ShowcaseApp};
pub use state::{
    ITEMS, ShowcaseAction, format_hint, spec_close_palette, spec_next_item, spec_prev_item,
    spec_run_command, spec_save, spec_toggle_help, spec_toggle_palette,
};
