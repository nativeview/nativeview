//! Consolidated integration test binary for `nativeview-motion`.

nativeview_test_support::install_counting_allocator!();

mod common;

mod anchor_glide;
mod c_abi_declarative_runtime;
mod declarative_edge_cases;
mod declarative_runtime;
mod hit_test_motion;
mod runtime_waker;
mod zero_alloc;
