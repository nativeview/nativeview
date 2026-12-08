//! Consolidated integration test binary for `nativeview-mdx`.

nativeview_test_support::install_counting_allocator!();

mod compiler;
mod edge_cases;
mod gfm_conformance;
mod math;
mod zero_alloc;
