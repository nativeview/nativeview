//! Consolidated integration test binary for `nativeview-query-view`.

#![cfg(not(target_arch = "wasm32"))]

nativeview_test_support::install_counting_allocator!();

mod common;

mod action;
mod clear_and_dependent;
mod dependent_edge;
mod form_and_lifecycle;
mod infinite;
mod suspense;
mod zero_alloc;
