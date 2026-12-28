//! Consolidated integration test binary for `nativeview-interop`.

nativeview_test_support::install_counting_allocator!();

#[cfg(feature = "window")]
mod flyout_geometry;
#[cfg(feature = "window")]
mod flyout_zero_alloc;
#[cfg(feature = "reactive")]
mod reactive_traits;
#[cfg(feature = "traits")]
mod traits;
#[cfg(feature = "traits")]
mod traits_browser_alignment;
#[cfg(feature = "traits")]
mod traits_display_corners;
#[cfg(feature = "window")]
mod window_manager;
mod zero_alloc;
