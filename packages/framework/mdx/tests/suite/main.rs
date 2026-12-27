//! Consolidated integration test binary for `nativeview-mdx`.

nativeview_test_support::install_counting_allocator!();

mod compiler;
mod compiler_ext;
mod edge_cases;
mod gfm_conformance;
mod gfm_conformance_ext;
mod highlight;
mod html_subset;
mod math;
mod zero_alloc;
