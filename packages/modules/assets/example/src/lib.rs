//! Standalone Skia desktop and Web/WASM showcase for `nativeview-assets`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;
