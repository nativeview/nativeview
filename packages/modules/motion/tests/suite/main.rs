//! Consolidated integration test binary for `nativeview-motion`.

nativeview_test_support::install_counting_allocator!();

mod common;

mod c_abi_declarative_runtime;
mod declarative_edge_cases;
mod declarative_runtime;
mod runtime_waker;
mod zero_alloc;
