//! Consolidated integration test suite for `nativeview-golden`.

nativeview_test_support::install_counting_allocator!();

mod capture;
mod diff;
mod files;
mod zero_alloc;
