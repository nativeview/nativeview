//! Consolidated integration test binary for `nativeview-camera-skia`.

nativeview_test_support::install_counting_allocator!();

#[cfg(target_os = "macos")]
mod apple_core_e2e;
#[cfg(target_os = "macos")]
mod apple_core_lifecycle;
#[cfg(target_os = "macos")]
mod apple_core_snapshot;
mod metal_preview;
mod zero_alloc;
