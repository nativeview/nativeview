//! Consolidated integration test suite for `nativeview-app`.

nativeview_test_support::install_counting_allocator!();

#[cfg(feature = "devtools")]
mod inspect;
mod integration;
mod review_regressions;
mod state_and_hooks;
mod zero_alloc;
