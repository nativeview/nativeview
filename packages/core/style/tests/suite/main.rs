//! Consolidated integration test suite for `nativeview-style`.

nativeview_test_support::install_counting_allocator!();

mod multi_extension;
mod outline;
mod padding_insets;
mod tokens;
mod unit;
mod zero_alloc;
