//! Desktop swapchain presentation, HiDPI sizing, vsync, GPU context-loss recovery, and macOS observers.

#[cfg(target_os = "macos")]
pub(crate) mod iosurface_presenter;
#[cfg(target_os = "macos")]
pub mod macos_objc;
pub(crate) mod macos_observers;
pub mod physical_size;
pub mod recovery;
pub(crate) mod vsync;

#[cfg(test)]
mod recovery_tests;
