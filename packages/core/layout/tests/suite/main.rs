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

mod boundary_inherit_parity;
mod boundary_inherit_zero_alloc;
mod cascade_consumers;
mod changed_rects_parity;
mod clip_band_and_bounds_cache;
mod clip_band_review_regressions;
mod container_query;
mod container_query_named_units;
mod container_query_spec;
mod container_query_zero_alloc;
mod container_r4_remediation;
mod container_r4_review;
mod element_anchoring;
mod flex1d_zero_alloc;
mod focus_traversal;
mod gesture_arena;
mod inspector_zero_alloc;
mod leaf_measure_hook;
mod overflow_clip_and_clip_path;
mod overlay_zero_alloc;
mod paragraph_invariants;
mod pointer_resolve;
mod scroll;
mod scroll_and_overlay;
mod scroll_maintain_position;
mod scroll_zero_alloc;
mod scrollbar_drag;
mod slot_registry_seams;
mod taffy_hoisted_zero_alloc;
mod text_metrics;
mod top_layer_index;
mod top_layer_portal;
