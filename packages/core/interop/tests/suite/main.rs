//! Consolidated integration test binary for `nativeview-interop`.

nativeview_test_support::install_counting_allocator!();

#[cfg(feature = "crdt")]
mod crdt_property;
#[cfg(feature = "window")]
mod flyout_geometry;
#[cfg(feature = "window")]
mod flyout_zero_alloc;
#[cfg(feature = "reactive")]
mod reactive_traits;
#[cfg(feature = "reconcile")]
mod reconcile;
#[cfg(feature = "traits")]
mod traits;
#[cfg(feature = "window")]
mod window_manager;
mod zero_alloc;
