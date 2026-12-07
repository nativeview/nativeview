//! Consolidated integration test binary for `nativeview-tv`.

nativeview_test_support::install_counting_allocator!();

mod alloc_guard;
mod behavior;
mod focus_engine;
mod focus_engine_edge;
#[cfg(feature = "runtime")]
mod runtime_input;
mod spatial_policy;
mod web_keys;
