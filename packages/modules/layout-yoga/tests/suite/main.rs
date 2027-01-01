//! Consolidated integration test suite for `nativeview-layout-yoga`.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

mod rect_parity;
mod require;

mod box_kinds_parity;
mod chrome_trees;
mod clipped_parity;
mod containing_block;
mod leaf_measure_hooks;
mod measure_root;
mod overlay_fit;
mod paragraph;
mod parity;
mod parity_units;
mod responsive_parity;
mod stack_parity;
mod top_layer_portal_parity;
mod typography;
mod zero_alloc;
