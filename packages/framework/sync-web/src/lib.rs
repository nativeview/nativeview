//! Browser WebTransport / WebSocket sync driver and `wasm32` bindings for
//! [`nativeview-sync`](https://docs.rs/nativeview-sync).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Overview
//!
//! `nativeview-sync-web` drives the `NvWireFrame` v2 binary protocol between a
//! browser client and a `nativeview-sync-server` room. Its protocol core —
//! [`WebSyncDriver`], [`RoomDriverAdapter`], [`WireStreamDeframer`], and
//! [`ReconnectBackoff`] — is completely sans-I/O so it compiles, benchmarks,
//! and tests deterministically on native hosts with zero `tokio` or `hyper` dependencies.
//!
//! On `wasm32-unknown-unknown`, [`BrowserSyncClient`] connects a
//! [`nativeview_sync::RoomHandle`] directly to `WebTransport` (with automatic
//! RFC 9221 presence datagrams and `WebSocket` fallback), wires `visibilitychange`
//! and `pagehide` lifecycle teardown, and drives 20–30 Hz presence ticks with
//! zero steady-state allocations.
//!
//! Most web applications consume this crate indirectly through `nativeview` or
//! pair [`BrowserSyncClient`] with `nativeview-sync-view`'s `RoomProvider`.
//!
//! **Rust-only crate:** `nativeview-sync-web` is a Rust `wasm32` WebTransport/WebSocket driver
//! binding `nativeview_sync::RoomHandle` to browser sockets and does not ship Swift, Kotlin, Dart,
//! C++, or TypeScript client bindings. Multi-language apps (including TypeScript) should use the
//! [`nativeview-sync`](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync)
//! SDK (`SyncClient`) and its frame ingestion/polling methods; see
//! [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_sync_web::{
//!     ActiveTransportKind, BrowserCapabilities, DriverPhase, WebSyncConfig, WebSyncDriver,
//! };
//!
//! let config = WebSyncConfig::new("wss://example.com/nativeview-wire")
//!     .with_webtransport_url("https://example.com:4433/nativeview-wire")
//!     .with_bearer_token("session-token");
//!
//! let mut driver = WebSyncDriver::new(config, BrowserCapabilities::webtransport_and_websocket());
//! let transport = driver.begin_connect().unwrap();
//! assert_eq!(transport, ActiveTransportKind::WebTransport);
//!
//! let hello_bytes = driver.on_transport_open(transport, 1_000).unwrap();
//! assert!(!hello_bytes.is_empty());
//! assert_eq!(driver.phase(), DriverPhase::Handshaking { transport });
//! ```
//!
//! ## Key Types & Architecture
//!
//! - **Configuration & Selection**: [`WebSyncConfig`], [`BrowserCapabilities`],
//!   [`ActiveTransportKind`], [`ReconnectBackoff`], and [`WebSyncError`].
//! - **Sans-I/O Protocol Core**: [`WebSyncDriver`] manages handshaking,
//!   heartbeats, reconnect backoff, reliable `SyncFrame` flushing, and presence
//!   datagrams; [`RoomDriverAdapter`] binds it to a [`nativeview_sync::RoomHandle`].
//! - **Stream Deframing**: [`WireStreamDeframer`] incrementally deframes
//!   self-delimiting `NvWireFrame` v2 packets from byte-oriented WebTransport
//!   streams with header-first size validation and a zero-copy fast path.
//! - **Browser Bindings**: [`BrowserSyncClient`], [`BrowserSyncClock`], and
//!   [`detect_browser_capabilities`] adapt the driver to browser APIs on
//!   `wasm32-unknown-unknown`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod browser;
pub mod config;
pub mod deframer;
pub mod driver;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod js_transport;

pub use browser::{detect_browser_capabilities, BrowserSyncClock, BrowserSyncRandom};
pub use browser::BrowserSyncClient;
pub use config::{
    ActiveTransportKind, BrowserCapabilities, ReconnectBackoff, WebSyncConfig, WebSyncError,
    WsAuthMode, DEFAULT_HANDSHAKE_TIMEOUT_MS, DEFAULT_HEARTBEAT_INTERVAL_MS,
    DEFAULT_HEARTBEAT_TIMEOUT_MS, DEFAULT_PRESENCE_SWEEP_INTERVAL_MS, DEFAULT_RECONNECT_BASE_MS,
    DEFAULT_RECONNECT_MAX_MS,
};
pub use deframer::WireStreamDeframer;
pub use driver::{
    DriverAction, DriverIngestResult, DriverPhase, RoomDriverAdapter, WebSyncDriver,
    PRESENCE_WIRE_BUF_LEN,
};
