//! Integration test suite for `nativeview-math`.

nativeview_test_support::install_counting_allocator!();

mod layout_svg;
mod parser;
mod speech;
#[cfg(feature = "view")]
mod view;
mod zero_alloc;
