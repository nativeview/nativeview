//! Standalone Web/WASM and SSR showcase for `nativeview-web-html` and `nativeview-web-html-web`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
pub mod ssr;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;
