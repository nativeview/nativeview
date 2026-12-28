//! Consolidated integration test suite for `nativeview-scroll-physics`.

nativeview_test_support::install_counting_allocator!();

mod arena_fling;
mod composable_behaviors;
#[cfg(not(target_arch = "wasm32"))]
mod desktop_scroll_e2e;
mod edge_cases;
mod gesture_and_chaining;
mod isolation_and_reconcile;
mod item_snap;
mod overrides_and_custom_engine;
mod platform_presets;
mod rtl_and_modal;
mod snap_events;
mod zero_alloc;
