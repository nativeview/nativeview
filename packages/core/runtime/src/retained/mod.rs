//! Shared retained-host session primitives (`CoreHostServices`, `HotReloadClient`,
//! `RetainedSession`) reused across desktop Skia and terminal TUI hosts.

pub mod bindings;
#[cfg(not(target_arch = "wasm32"))]
pub mod hot_app;
pub mod in_process_app;
pub mod services;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub mod hot_reload_client;
pub mod session;

pub use bindings::{new_direct_surface_binding, with_mount_prop_entries, HostBindingState};
#[cfg(not(target_arch = "wasm32"))]
pub use hot_app::ManagedHotApp;
pub use in_process_app::InProcessApp;
pub use services::{CoreHostServices, SlotHostBinding};
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub use hot_reload_client::{resolve_dylib_path, HotReloadClient};
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub use nativeview_wire::PendingReloadAckTracker;
pub use session::{
    classify_unconsumed_key, dispatch_with_close_request, RetainedFrameClock, RetainedKeyDirective,
    RetainedSession,
};
