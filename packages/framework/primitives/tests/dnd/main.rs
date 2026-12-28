//! Integration test entry for `nativeview_primitives::dnd` (`engine_cases` + `surface_cases` + `edge_cases`).

nativeview_test_support::install_counting_allocator!();

mod edge_cases;
mod engine_cases;
mod surface_cases;
