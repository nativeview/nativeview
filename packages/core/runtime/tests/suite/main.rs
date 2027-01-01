//! Consolidated integration test suite for `nativeview-runtime`.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

mod common;

mod box_shape_c_api;
mod c_abi_contracts;
mod concentric_publish;
mod dispatch;
mod lifecycle;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
mod pair_integration;
mod paragraph_zero_alloc;
mod publish;
mod scroll_physics_zero_alloc;
mod scrollbar_c_api;
mod slot_registry_seams;
mod sticky_publish;
mod text_measurer;
mod wm_c_api;
mod zero_alloc;
