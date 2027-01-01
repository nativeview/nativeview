//! Thin Tokio + Hyper HTTP/1.1 & HTTP/2 server adapter and native HTTP/1.1 & HTTP/2 (`h2c`)
//! client transport for `nativeview-server` and [`nativeview_rpc`].
//!
//! `nativeview-http-hyper` bridges the sans-I/O `nativeview-server` core onto Tokio TCP listeners
//! or any `tower_service::Service`-compatible router (such as Axum) while enforcing route, CSRF,
//! `Content-Type`, and auth preflight **before** polling request body bytes. On the client side,
//! `HyperTransport` implements [`nativeview_rpc::Transport`] over plain HTTP/1.1 or multiplexed
//! prior-knowledge HTTP/2 (`h2c`) with `TCP_NODELAY`, bounded connection pooling, adaptive flow
//! control, HTTP/2 keep-alive pings, timeouts, and response byte caps.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc` or `ssr`
//! feature.
//!
//! **Rust-only crate:** `nativeview-http-hyper` is a Rust Tokio + Hyper server adapter and
//! `nativeview_rpc::Transport` implementation with no Swift, Kotlin, Dart, C++, or TypeScript
//! client bindings. Multi-language apps making HTTP requests or cached RPC queries should use
//! [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`) or
//! [`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
//! (`QueryClient`).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust,no_run
//! # #[cfg(feature = "server")]
//! # fn main() {
//! use nativeview_http_hyper::NvHyperService;
//! use nativeview_server::{AnonymousAuth, CsrfPolicy, RpcRegistry, Server, ServerConfig};
//!
//! let server = Server::new(
//!     (),
//!     RpcRegistry::<(), ()>::builder().build(),
//!     AnonymousAuth,
//!     CsrfPolicy::allow_origins(["http://127.0.0.1:8080"]),
//!     ServerConfig::default(),
//! );
//! let _svc = NvHyperService::new(server);
//! # }
//! # #[cfg(not(feature = "server"))]
//! # fn main() {}
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | `server` | yes | `NvHyperService`, `ServeConfig`, `serve_service_with_config`, `serve_connections_with_config`, `serve_rpc_with_shutdown`, and `tower_service::Service` support |
//! | `client` | yes | `HyperTransport` & `HttpProtocol` implementing [`nativeview_rpc::Transport`] over HTTP/1.1 or prior-knowledge HTTP/2 (`h2c`) |
//! | `client-tls` | no | Enables `https://` TLS client support in `HyperTransport` via `rustls` + `tokio-rustls` + OS native root certificates |
//!
//! ## Key Types & Architecture
//!
//! - [`HttpBody`] & [`ChannelBody`]: Unified response body supporting direct buffered
//!   [`HttpBody::Full`] replies and backpressured streaming [`HttpBody::Stream`] channels (used by
//!   `nativeview-ssr` and `nativeview-sync-server`).
//! - [`collect_body_limited`] & [`collect_body_limited_timeout`]: Per-frame bounded body readers
//!   with zero extra allocation on single-frame payloads.
//! - `NvHyperService` (`server` feature): Implements both `hyper::service::Service` and
//!   `tower_service::Service` with preflight-before-body-read enforcement.
//! - `HyperTransport` (`client` feature): Native HTTP/1.1 & HTTP/2 (`h2c`)
//!   [`nativeview_rpc::Transport`] usable both inside Tokio tasks and from non-Tokio UI threads
//!   via `with_runtime` / `with_background_runtime`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use core::time::Duration;

/// Default interval between HTTP/2 keep-alive `PING` frames on both server and client connections.
pub const DEFAULT_HTTP2_KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(30);

/// Default deadline to receive an HTTP/2 keep-alive `PING` ACK before closing a stale connection.
pub const DEFAULT_HTTP2_KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(10);

pub mod body;
#[cfg(feature = "client")]
pub mod client;
#[cfg(feature = "server")]
mod linger;
pub mod local_pool;
#[cfg(feature = "server")]
pub mod server;
#[cfg(feature = "client-tls")]
mod tls;

pub use body::{
    collect_body_limited, collect_body_limited_timeout, BodyReadError, ChannelBody, HttpBody,
};
pub use local_pool::{LocalBoxFuture, LocalPoolError, LocalPoolJob, LocalSetPool, LocalWorkerHandle};
#[cfg(feature = "client")]
pub use client::{
    validate_base_url_scheme, HttpProtocol, HyperTransport, DEFAULT_CONNECT_TIMEOUT,
    DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_POOL_IDLE_TIMEOUT, DEFAULT_POOL_MAX_IDLE_PER_HOST,
    DEFAULT_REQUEST_TIMEOUT,
};
#[cfg(feature = "server")]
pub use server::{
    websocket_upgrade,
    body_read_error_response, is_transient_connection_accept_error, serve_connections_with_config,
    serve_rpc_with_shutdown, serve_service_with_config, serve_service_with_shutdown,
    NvHyperService, ServeConfig,
    DEFAULT_ACCEPT_ERROR_BACKOFF, DEFAULT_BODY_READ_TIMEOUT, DEFAULT_GRACEFUL_SHUTDOWN_TIMEOUT,
    DEFAULT_HEADER_READ_TIMEOUT, DEFAULT_HTTP2_MAX_CONCURRENT_STREAMS, DEFAULT_MAX_CONNECTIONS,
};
