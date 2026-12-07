//! Standalone pure-spec runnable showcase app for `nativeview-system-env`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod actions;
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_system_env::MemorySystemEnv;
use nativeview_view::ReactiveSurface;

use crate::app::{system_env_showcase_with_memory, SystemEnvShowcaseApp};

/// Creates the reactive surface hosting [`SystemEnvShowcaseApp`] (resolving optional
/// [`state::MemorySystemEnvHandle`] from reactive context when running on desktop preview).
#[must_use]
pub fn create_system_env_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, SystemEnvShowcaseApp::new)
}

/// Creates a reactive surface wired to an explicit [`MemorySystemEnv`] handle for desktop
/// preview live mutation buttons while still reading all values through `DirectSystemEnvClient`.
#[must_use]
pub fn create_system_env_surface_with_memory(memory: Arc<MemorySystemEnv>) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        system_env_showcase_with_memory(Some(memory))
    })
}
