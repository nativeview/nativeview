//! Consolidated integration test suite for `nativeview-example-kitchen-sink-app`.

mod common;
mod dogfood;
mod host;
mod native_controls;
mod native_controls_render;
#[cfg(not(target_arch = "wasm32"))]
mod parity_yoga;
mod showcase;
mod vector_section;
