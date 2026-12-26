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

// Both allocation suites share the allocator installed in this binary.
mod zero_alloc {
    #[test]
    fn counting_alloc_probe_fires_on_this_thread_only() {
        nativeview_test_support::assert_counts_only_this_thread();
    }
}
