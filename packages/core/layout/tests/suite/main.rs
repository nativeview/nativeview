//! Consolidated integration test binary for `nativeview-layout`.

nativeview_test_support::install_counting_allocator!();

#[path = "../support/cq_harness.rs"]
mod cq_harness;
#[allow(dead_code)]
#[path = "../support/flex_tree.rs"]
mod flex_tree;
#[allow(dead_code)]
#[path = "../support/hoisted_tree.rs"]
mod hoisted_tree;

mod auto_boundary_parity;
mod boundary_inherit_parity;
mod calc_and_viewport;
mod cascade_consumers;
mod changed_rects_parity;
mod concentric_and_cutout;
mod container;
mod flexbox;
mod focus_moves;
mod focus_traversal;
mod gesture;
mod grid_dynamic;
mod inline_overlay_mount;
mod layering;
mod leaf_measure_hook;
mod pointer_resolve;
mod pointer_scrub;
mod scroll;
mod slot_registry_seams;
mod style_rules_s1;
mod subgrid;
mod subgrid_edge_cases;
mod text;
mod zero_alloc;
