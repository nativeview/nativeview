//! Consolidated integration test binary for `nativeview-ui`.
//!
//! `spatial_focus.rs` (explicitly targeted by CI / `check-suites.sh`) and
//! `virtual_list_perf.rs` (process-wide `measure_process_allocs`) stay standalone.

nativeview_test_support::install_counting_allocator!();

#[path = "../common/mod.rs"]
mod common;

mod collections;
mod controls;
#[cfg(all(feature = "overlays", feature = "motion", feature = "web-html"))]
mod m4a_review_fixes;
mod native;
mod overlays;
#[cfg(feature = "overlays")]
mod positioning_form_history;
#[cfg(all(feature = "overlays", feature = "motion", feature = "virtual-list"))]
mod slice2c_regression;
mod theme;
mod tier1_foundations;
#[cfg(all(feature = "overlays", feature = "web-html"))]
mod wave3_primitives;
mod wave4_editorial;
