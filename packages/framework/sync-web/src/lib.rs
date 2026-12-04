//! Browser WebSocket / WebTransport sync driver and `wasm32` bindings for `nativeview-sync`.
//!
//! Zero `tokio`, `hyper`, `axum`, or `serde_json` dependencies across all targets. The sans-I/O
//! [`WebSyncDriver`] and [`WireStreamDeframer`] compile, benchmark, and test deterministically
//! on native hosts as well as `wasm32-unknown-unknown`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod browser;
pub mod config;
pub mod deframer;
pub mod driver;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod js_transport;

pub use browser::{detect_browser_capabilities, BrowserSyncClock};
#[cfg(feature = "dioxus")]
pub use browser::BrowserSyncClient;
#[cfg(feature = "view")]
pub use browser::ViewBrowserSyncClient;
pub use config::{
    ActiveTransportKind, BrowserCapabilities, ReconnectBackoff, WebSyncConfig, WebSyncError,
    DEFAULT_HANDSHAKE_TIMEOUT_MS, DEFAULT_HEARTBEAT_INTERVAL_MS, DEFAULT_HEARTBEAT_TIMEOUT_MS,
    DEFAULT_PRESENCE_SWEEP_INTERVAL_MS, DEFAULT_RECONNECT_BASE_MS, DEFAULT_RECONNECT_MAX_MS,
};
pub use deframer::WireStreamDeframer;
pub use driver::{
    DriverAction, DriverIngestResult, DriverPhase, WebSyncDriver, PRESENCE_WIRE_BUF_LEN,
};
#[cfg(feature = "dioxus")]
pub use driver::RoomDriverAdapter;
#[cfg(feature = "view")]
pub use driver::ViewRoomDriverAdapter;

/// Ergonomic `nativeview-sync-view` adapter namespace (`feature = "view"`).
#[cfg(feature = "view")]
pub mod view {
    pub use crate::browser::{
        detect_browser_capabilities, BrowserSyncClock, ViewBrowserSyncClient as BrowserSyncClient,
    };
    pub use crate::driver::ViewRoomDriverAdapter as RoomDriverAdapter;
}
