//! What slots show and measure while a scroll is faster than their rows.

#![cfg(not(target_arch = "wasm32"))]

nativeview_test_support::install_counting_allocator!();

mod announced;
mod columns;
mod frozen;
mod grid;
mod hold;
mod kept;
mod pinned;
mod placeholder;
mod replaced;
mod rows;
mod scrollport;
mod stale;
mod support;
