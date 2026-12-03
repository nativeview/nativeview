//! DOM event mapping, delegation, key routing, pointer/drag listeners, and pre-hydration replay.

#[cfg(target_arch = "wasm32")] pub(crate) mod dom;
#[cfg(target_arch = "wasm32")] pub(crate) mod drag;
#[cfg(target_arch = "wasm32")] pub(crate) mod drag_targets;
pub mod keys;
#[cfg(test)] mod keys_tests;
#[cfg(target_arch = "wasm32")] pub mod native;
#[cfg(all(not(target_arch = "wasm32"), test))] pub(crate) mod native;
#[cfg(target_arch = "wasm32")] pub(crate) mod pointer;
pub mod replay;
mod state;
pub use state::*;
