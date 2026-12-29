//! Consolidated integration test binary for `nativeview-router`.
//!
//! `tests/wasm_browser.rs` stays standalone because it uses `wasm_bindgen_test`.

nativeview_test_support::install_counting_allocator!();

mod cfg_and_fallback;
mod channel;
#[cfg(feature = "devtools")]
mod devtools;
mod hero;
mod hero_release;
mod location;
mod mobile_back;
mod notification_drain;
mod parity;
mod retention;
mod routes_and_state;
mod title_sync;
mod url_state;
mod view_ui;
mod view_ui_regression;
mod walk;
mod navigation;
mod web_history;
mod zero_alloc;
