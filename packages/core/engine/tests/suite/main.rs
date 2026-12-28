//! Consolidated integration test binary for `nativeview-engine`.

nativeview_test_support::install_counting_allocator!();

mod drag_payload_contributor;
mod focus_recovery_alloc;
mod focus_recovery_path;
mod gesture_alloc;
mod input_chain_alloc;
mod interaction_tracker;
#[cfg(feature = "dynamic-loader")]
mod loader;
#[cfg(feature = "dynamic-loader")]
mod loader_host;
mod param_overrides;
mod persistence;
mod press_focus;
mod semantics;
mod shape;
mod snapshots;
mod tracker_alloc;
mod unit;
mod wasm_guest;
