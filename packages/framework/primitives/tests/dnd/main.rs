//! Integration test entry for `nativeview_primitives::dnd` (`engine_cases` + `surface_cases` + `edge_cases` +
//! `attach_cases` + `scrolled_cases` + `pointer_cases`).

nativeview_test_support::install_counting_allocator!();

mod attach_cases;
mod edge_cases;
mod engine_cases;
mod gap_cases;
mod pointer_cases;
mod scrolled_cases;
mod surface_cases;
