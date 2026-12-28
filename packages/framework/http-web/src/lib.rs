//! Minimal-WASM browser `fetch` transport, monotonic clock, and page lifecycle bridge for
//! [`nativeview_rpc`] and [`nativeview_query`].
//!
//! `nativeview-http-web` connects browser WASM applications to a `nativeview-server` endpoint
//! without pulling in `web-sys`, `reqwest`, `http`, or `wasm-bindgen-futures`. On
//! `wasm32`, it binds directly to `globalThis.fetch`, `AbortController`, `ReadableStream`, and
//! `performance.now()`, enforcing response byte limits before allocating into WASM linear memory
//! and aborting in-flight requests automatically when futures drop.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc-web` feature.
//!
//! **Rust-only crate:** `nativeview-http-web` is Rust `wasm32` browser transport, clock, storage,
//! and `BroadcastChannel` glue implementing `nativeview-rpc` and `nativeview-query` traits, with
//! no Swift, Kotlin, Dart, C++, or TypeScript client bindings. Multi-language apps (including
//! TypeScript) making HTTP requests or cached RPC queries should use
//! [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`) or
//! [`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
//! (`QueryClient`).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_http_web::{CredentialsMode, FetchConfig, FetchTransport};
//!
//! let config = FetchConfig::same_origin()
//!     .with_timeout_ms(15_000)
//!     .with_credentials(CredentialsMode::SameOrigin);
//!
//! assert_eq!(
//!     config.build_url("issues.v1.Issues/List"),
//!     "/rpc/issues.v1.Issues/List"
//! );
//! let _transport = FetchTransport::with_config(config);
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`FetchConfig`] & [`CredentialsMode`]: Portable URL, prefix, timeout, response byte-cap,
//!   cookie/CORS credential policy, and bearer-token configuration (compiles and tests on native
//!   hosts as well as `wasm32`).
//! - [`FetchTransport`]: Implements [`nativeview_rpc::Transport`] over browser `POST` requests with
//!   `application/cbor`, `redirect: "manual"`, streaming `ReadableStream` size capping, and
//!   `AbortController` cancellation.
//! - [`BrowserClock`] & [`BrowserWallClock`]: Implement [`nativeview_query::Clock`] backed by
//!   `performance.now()` (monotonic) and `Date.now()` (Unix epoch wall clock) on `wasm32`, falling
//!   back to `SystemClock` / `WallClock` on native hosts.
//! - [`attach_browser_lifecycle`] & [`LifecycleGuard`]: Subscribes to browser `visibilitychange`,
//!   `focus`, and `online` events to drive query cache revalidation, detaching listeners on drop.
//! - `WebStoragePersister` (`wasm32`): Implements [`nativeview_query::QueryPersister`] over
//!   `localStorage` / `sessionStorage` with base64-encoded `NVQP` binary envelopes (zero `web-sys`).
//! - `WebBroadcastTransport` & `attach_browser_sync` (`wasm32`): Implements
//!   [`nativeview_query::QuerySyncTransport`] over browser `BroadcastChannel` with binary
//!   `Uint8Array` / `ArrayBuffer` frames (zero `web-sys`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub mod broadcast;
pub mod config;
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
mod js_fetch;
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
mod js_sse;
pub mod outbox_lock;
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub mod persist;
pub mod realtime;
pub mod sse;
pub mod transport;

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub use broadcast::{attach_browser_sync, random_browser_sender_id, WebBroadcastTransport};
pub use config::{CredentialsMode, FetchCacheMode, FetchConfig, DEFAULT_FETCH_TIMEOUT_MS};
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub use outbox_lock::WebStorageOutboxLock;
pub use outbox_lock::{StorageBackend, StorageOutboxLock, DEFAULT_OUTBOX_LOCK_PREFIX};
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub use persist::WebStoragePersister;
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub use realtime::WebSseRealtimeSource;
pub use realtime::{
    attach_browser_data_lifecycle, sse_error_to_realtime, sse_event_to_realtime,
    sse_state_to_realtime, BrowserDataLifecycleDriver,
};
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub use sse::{connect_sse, SseHandle, WebSseClient};
pub use sse::{
    is_event_stream_content_type, is_retryable_sse_status, SseCallbacks, SseConfig,
    SseConnectionState, SseEvent, SseParser, SseReconnectConfig, SseStreamError,
    DEFAULT_MAX_SSE_EVENT_BYTES, MAX_SSE_RETRY_DELAY_MS,
};
pub use transport::{
    attach_browser_lifecycle, BrowserClock, BrowserWallClock, FetchTransport, LifecycleGuard,
};
