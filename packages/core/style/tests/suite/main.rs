//! Consolidated integration test suite for `nativeview-style`.

nativeview_test_support::install_counting_allocator!();

mod border_shape_merge;
mod calc_and_grid_tw;
mod concentric_dash_cutout;
mod const_packed;
mod fading_edge;
mod filters;
mod motion_spec;
mod multi_extension;
mod outline;
mod padding_insets;
mod tokens;
mod tokens_edge_cases;
mod unit;
mod zero_alloc;
