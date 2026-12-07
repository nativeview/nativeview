//! Consolidated integration test suite for `nativeview-reactive`.

nativeview_test_support::install_counting_allocator!();

mod boundaries;
mod executor;
mod reactivity;
mod soundness;
mod state_slab;
mod zero_alloc;
