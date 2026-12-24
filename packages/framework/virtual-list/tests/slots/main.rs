//! What slots show and measure while a scroll is faster than their rows.

#![cfg(not(target_arch = "wasm32"))]

nativeview_test_support::install_counting_allocator!();

mod hold;
mod placeholder;
mod stale;
mod support;
