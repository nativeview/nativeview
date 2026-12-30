//! DOM event mapping, delegation, key routing, pointer/drag listeners, and pre-hydration replay.

#[cfg(target_arch = "wasm32")] pub(crate) mod dom;
#[cfg(target_arch = "wasm32")] pub(crate) mod drag;
#[cfg(target_arch = "wasm32")] pub(crate) mod hooks;
mod arrow_owner;
pub mod keys;
pub use keys::IME_PROCESS_KEY_CODE;
#[cfg(test)] mod keys_tests;
#[cfg(any(target_arch = "wasm32", test))] pub(crate) mod layout_tracker;
#[cfg(target_arch = "wasm32")] pub mod native;
#[cfg(all(not(target_arch = "wasm32"), test))] pub(crate) mod native;
#[cfg(any(target_arch = "wasm32", test))] pub(crate) mod capture_slots;
#[cfg(target_arch = "wasm32")] pub(crate) mod paste;
#[cfg(target_arch = "wasm32")] pub(crate) mod pointer;
mod listened;
pub use listened::ListenedNodes;
pub mod replay;
mod scroll_snap;
mod sinks;
mod state;
#[cfg(target_arch = "wasm32")] pub(crate) mod wasm_helpers;
pub use scroll_snap::{
    compute_scroll_prepare_rect, normalize_dom_wheel_delta, resolve_wheel_dispatch,
    ProgrammaticScrollGuard, ScrollMetrics, ScrollSnapFallbackTracker,
};
pub use sinks::AppAnswer;
pub(crate) use sinks::EventSinks;
#[cfg(target_arch = "wasm32")] pub(crate) use sinks::notify_event;
pub use state::*;
mod menu_input;
pub use menu_input::MenuInput;
