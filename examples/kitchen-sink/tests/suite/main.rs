//! Consolidated integration test suite for `nativeview-example-kitchen-sink-app`.

mod common;
mod dogfood;
mod host;
#[cfg(not(target_arch = "wasm32"))]
mod parity_yoga;
mod showcase;
mod vector_section;
