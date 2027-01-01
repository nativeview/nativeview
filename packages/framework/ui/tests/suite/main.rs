//! Consolidated integration test binary for `nativeview-ui`.
//!
//! `spatial_focus.rs` (explicitly targeted by CI / `check-suites.sh`) stays standalone.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

#[path = "../common/mod.rs"]
mod common;

mod collections;
mod controls;
#[cfg(all(feature = "overlays", feature = "motion", feature = "web-html"))]
mod m4a_review_fixes;
mod native;
mod overlays;
mod scroll_area_and_dynamic_measure;
#[cfg(feature = "overlays")]
mod positioning_form_history;
#[cfg(feature = "overlays")]
mod presentation;
#[cfg(all(feature = "overlays", feature = "motion", feature = "virtual-list"))]
mod slice2c_regression;
#[cfg(feature = "text-input")]
mod text_editing;
mod theme;
mod tier1_foundations;
#[cfg(all(feature = "overlays", feature = "web-html"))]
mod wave3_primitives;
mod wave4_editorial;
