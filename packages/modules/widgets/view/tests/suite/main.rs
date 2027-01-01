//! Consolidated integration test binary for `nativeview-widgets-view`.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

mod common;

mod behavior;
mod ui_controls;
#[cfg(not(target_arch = "wasm32"))]
mod worker;
mod zero_alloc;
