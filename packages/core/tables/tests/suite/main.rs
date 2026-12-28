//! Consolidated integration test suite for `nativeview-tables`.

nativeview_test_support::install_counting_allocator!();

mod filter;
mod interaction;
mod layout_ext_transform;
mod mask_and_dash;
mod media;
mod zero_alloc;
mod list_marker;
