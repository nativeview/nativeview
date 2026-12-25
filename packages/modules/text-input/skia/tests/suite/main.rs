//! Consolidated integration test binary for `nativeview-text-input-skia`.

nativeview_test_support::install_counting_allocator!();

mod common;

mod desktop;
mod desktop_key_order;
mod desktop_selection;
mod desktop_selection_gen;
mod desktop_text_maturity;
mod measure;
mod multiline;
mod paint;
mod paint_invalidation;
mod region;
mod spans;
