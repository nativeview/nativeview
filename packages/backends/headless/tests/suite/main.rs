//! Consolidated integration test suite for `nativeview-backend-headless`.

nativeview_test_support::install_counting_allocator!();

mod container_query_paint;
#[cfg(not(target_arch = "wasm32"))]
mod frame0_boot;
mod hit_test_zero_alloc;
mod interaction;
mod layout_grid_rtl_sticky;
mod semantics;
mod taffy_zero_alloc;
