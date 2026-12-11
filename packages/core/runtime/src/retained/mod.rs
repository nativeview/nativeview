//! Shared retained-host session primitives (`CoreHostServices`, `HotReloadClient`,
//! `RetainedSession`) reused across desktop Skia and terminal TUI hosts.

pub mod core_services;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub mod hot_reload_client;
pub mod session;

pub use core_services::{CoreHostServices, SlotHostBinding};
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
pub use hot_reload_client::{resolve_dylib_path, HotReloadClient};
pub use session::{
    classify_unconsumed_key, dispatch_with_close_request, RetainedFrameClock, RetainedKeyDirective,
    RetainedSession,
};
