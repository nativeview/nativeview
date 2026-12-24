//! Consolidated integration test binary for `nativeview-abi`.

nativeview_test_support::install_counting_allocator!();

mod codec_property;
mod compile_fail_ui;
mod direct_primitives;
mod direct_registry;
mod drag_event_alloc_guard;
mod drag_payload;
mod dispatch_result;
mod event_flags;
mod guest_abi;
mod host_batch;
#[cfg(feature = "wire")]
mod hybrid_alloc_guard;
mod schema_derive;
mod schema_layouts;
mod sink_alloc_guard;
mod surface_teardown_registry;
