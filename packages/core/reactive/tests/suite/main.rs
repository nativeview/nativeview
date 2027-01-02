//! Consolidated integration test suite for `nativeview-reactive`.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

mod boundaries;
mod executor;
mod loops;
mod panic_payload;
mod reactivity;
mod recycling;
mod runtime_isolation;
mod soundness;
mod state_slab;
mod zero_alloc;
