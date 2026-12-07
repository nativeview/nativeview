//! Consolidated integration test suite for `nativeview-runtime`.

nativeview_test_support::install_counting_allocator!();

mod common;

mod app_async_wake;
mod app_files;
mod box_kinds_publish;
mod c_abi_contracts;
mod close_request;
mod direct_alloc_guards;
mod direct_hot_reload_trampoline;
mod direct_surface_teardown;
mod dirty_contract;
mod dirty_resources;
mod focus_traverse;
mod focusable_fact;
mod gesture_arena_dispatch;
mod host_hooks;
mod inherited_typography;
mod input_pipeline;
mod layout_direction_publish;
mod memory_pressure;
mod multi_surface_module;
mod overlay_publish;
mod overlay_publish_zero_alloc;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
mod pair_integration;
mod paragraph_zero_alloc;
mod partial_vtables;
mod pointer_norm_dispatch;
mod raw_pointer_dispatch;
mod scene_epoch;
mod scene_facts_published;
mod scroll_publish;
mod scrollbar_c_api;
mod slot_registry_seams;
mod style_cascade_publish;
mod style_cascade_zero_alloc;
mod text_measurer;
mod tick_ex_and_waker;
mod v6_host_router;
mod v6_measure_frame0;
mod wake_follow_up;
mod wm_c_api;
mod zero_alloc;
