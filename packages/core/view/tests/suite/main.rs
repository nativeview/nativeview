//! Consolidated integration test suite for `nativeview-view`.

nativeview_test_support::install_counting_allocator!();

mod api;
mod control_flow;
mod effect_batching;
mod events_and_surface;
mod for_lis_zero_alloc;
#[cfg(feature = "hot-reload")]
mod hot_reload;
mod lazy_split;
mod retain;
mod review_fixes_api;
mod review_fixes_reactive;
mod review_fixes_surface;
mod safe_area;
mod semantic_tokens;
mod styling;
mod styling_regressions;
mod zero_alloc;
