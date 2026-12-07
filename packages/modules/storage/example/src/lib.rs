//! Standalone runnable showcase app for `nativeview-storage`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_storage::StorageBackend;
use nativeview_view::ReactiveSurface;

use crate::app::{storage_showcase_with_backend, StorageShowcaseApp};

/// Creates the shared reactive surface hosting [`StorageShowcaseApp`] (resolving
/// [`state::StorageBackendHandle`] from reactive context or defaulting to `MemoryStorage`).
#[must_use]
pub fn create_storage_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, StorageShowcaseApp::new)
}

/// Creates a reactive surface explicitly wired to `backend` (`NativeStorage`, `BrowserStorage`, or
/// `MemoryStorage`).
#[must_use]
pub fn create_storage_surface_with_backend(backend: Arc<dyn StorageBackend>) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        storage_showcase_with_backend(backend)
    })
}
