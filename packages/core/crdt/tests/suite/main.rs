//! Consolidated integration test binary for `nativeview-crdt`.

nativeview_test_support::install_counting_allocator!();

mod history;
mod property;
mod text;
mod zero_alloc;
