//! Consolidated integration test suite for `nativeview-example-kitchen-sink-app`.
#![cfg(test)]

mod common;
mod design_system;
mod dogfood;
mod host;
mod markdown_section;
mod native_controls;
mod native_controls_render;
mod native_controls_time_stepper;
#[cfg(feature = "origins")]
mod origins;
#[cfg(not(target_arch = "wasm32"))]
mod parity_yoga;
#[cfg(not(target_arch = "wasm32"))]
mod scroll_snap;
mod showcase;
mod shell_v2;
mod slice2_sections;
mod vector_section;
