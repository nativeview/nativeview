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
mod boundary_inherit_zero_alloc;
mod cascade_consumers;
mod changed_rects_parity;
mod container;
mod flex1d_zero_alloc;
mod font_features_scripts;
mod focus_traversal;
mod gesture;
mod inline_overlay_mount;
mod inspector_zero_alloc;
mod layering;
mod leaf_measure_hook;
mod list_markers;
mod paragraph_invariants;
mod pointer_resolve;
mod scroll;
mod slot_registry_seams;
mod state_rules_zero_alloc;
mod taffy_hoisted_zero_alloc;
mod text_metrics;
mod text_overflow;
