//! Integration, zero-alloc, headless UI, theme, RTL, and Web SSR tests for
//! `VersionTimeline`, `DocumentReader`, `Pagination`, and `FacetRail`.

nativeview_test_support::install_counting_allocator!();

#[path = "../common/mod.rs"]
mod common;

mod document_reader;
mod pagination_facet_rail;
mod reading_primitives;
mod version_timeline;
