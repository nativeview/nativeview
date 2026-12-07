//! Dedicated `tokio::task::LocalSet` streaming Server-Side Rendering (SSR) orchestrator for
//! `native-view-engine` web applications.
//!
//! `nativeview-ssr` executes `!Send` [`nativeview_view::ReactiveSurface`] trees on a fixed pool of
//! single-threaded Tokio `LocalSet` workers ([`SsrLocalPool`]), uniting:
//! - **Adaptive Light-DOM fast path**: Returns buffered `Response<HttpBody::Full>` HTML when zero
//!   suspense boundaries suspend.
//! - **Out-of-order Declarative Shadow DOM streaming**: Returns `Response<HttpBody::Stream>`
//!   immediately with `<slot name="nv-slot-...">` placeholders and streams CSS-deduplicated
//!   `<div slot="nv-slot-...">` deltas as async boundaries resolve.
//! - **Atomic per-slot `NV0Q` v2 query dehydration**: Emits query hydration payloads strictly
//!   before each matching slot DOM delta so mid-stream WASM hydration stays consistent.
//! - **Immediate client-disconnect cancellation**: Dropping the HTTP response body aborts the
//!   `LocalSet` task and cancels in-flight RPC futures promptly.
//! - **Strict zero-inline-JS CSP defaults**: Generates 128-bit CSPRNG per-request nonces
//!   ([`generate_csp_nonce`]) and keeps pre-hydration inline replay disabled by default.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `ssr` or
//! `fullstack` feature.
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust,no_run
//! use nativeview_backend_web::WebBackend;
//! use nativeview_ssr::{generate_csp_nonce, SsrLocalPool, SsrPageOptions, StreamPlan};
//!
//! fn web_backend() -> WebBackend {
//!     let mut backend = WebBackend::new();
//!     nativeview_web_html_web::register_web_html_systems(backend.table_registry_mut());
//!     backend
//! }
//!
//! let pool = SsrLocalPool::new().expect("spawn SSR pool");
//! let nonce = generate_csp_nonce().expect("CSPRNG nonce");
//! let page = SsrPageOptions::new("Issues", web_backend)
//!     .with_style_nonce(nonce)
//!     .with_modulepreload_src("/assets/app.js")
//!     .with_async_boot_src("/assets/app.js");
//! let plan = StreamPlan::default();
//! # let _ = (pool, page, plan);
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`SsrLocalPool`] & [`SsrLocalPoolConfig`]: Round-robin pool of dedicated single-threaded
//!   Tokio `LocalSet` worker threads with bounded queue backpressure (`SsrError::PoolOverloaded`).
//! - [`ReactiveSsr`] & [`StreamingSuspense`]: Synchronous (`render_reactive_to_string`) and
//!   streaming (`render_reactive_stream`, `render_reactive_query_stream`) rendering helpers plus
//!   `StateSlab` snapshot helpers ([`push_state_snapshot_tag`], [`extract_state_snapshot`]).
//! - [`SsrPageOptions`] & [`StreamPlan`]: Per-request HTML document metadata, plugin-configured
//!   `WebBackend` factory, CSP nonces, deadlines, keepalive cadence, and channel capacity.
//! - [`generate_csp_nonce`] & [`SsrError`]: Cryptographic nonce generation and pre-headers error
//!   reporting.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod options;
mod pool;
pub mod reactive;
mod render;

use core::fmt;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use nativeview_backend_web::StreamingError;
use nativeview_query::DehydrateError;

pub use options::{
    SsrLocalPoolConfig, SsrPageOptions, StreamPlan, DEFAULT_CHANNEL_CAPACITY,
    DEFAULT_KEEPALIVE_INTERVAL, DEFAULT_QUEUE_CAPACITY_PER_WORKER, DEFAULT_TOTAL_DEADLINE,
    FAST_PATH_HTTP_HEADERS,
};
pub use pool::SsrLocalPool;
pub use reactive::{
    extract_state_snapshot, push_state_snapshot_tag, render_reactive_query_stream,
    render_reactive_stream, render_reactive_to_string, ReactiveSsr, ReactiveSsrOutput,
    StreamingSuspense, STATE_SNAPSHOT_SCRIPT_TYPE,
};

/// Errors produced by [`SsrLocalPool`], [`SsrLocalPool::render_reactive_streaming`], and
/// [`generate_csp_nonce`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SsrError {
    /// Operating-system CSPRNG failure when generating a per-request CSP nonce.
    Entropy(String),
    /// Failed to initialize an SSR worker thread or its single-threaded Tokio runtime.
    PoolInit(String),
    /// All SSR worker queues are currently saturated (non-panicking backpressure).
    PoolOverloaded,
    /// The SSR worker pool has shut down or dropped the request before headers were emitted.
    PoolClosed,
    /// Failed to commit the reactive surface into `WebBackend` during pre-headers rendering.
    Render(String),
    /// Declarative Shadow DOM placement hygiene or streaming session error (raised before headers).
    Streaming(StreamingError),
    /// Failed to dehydrate query cache state into `NV0Q` v2 binary format.
    Dehydrate(DehydrateError),
    /// Failed to assemble the HTTP response status/headers.
    Http(String),
}

impl fmt::Display for SsrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Entropy(msg) => write!(f, "CSPRNG entropy error: {msg}"),
            Self::PoolInit(msg) => write!(f, "SSR worker pool initialization failed: {msg}"),
            Self::PoolOverloaded => f.write_str("SSR worker pool queue is overloaded"),
            Self::PoolClosed => f.write_str("SSR worker pool is closed"),
            Self::Render(msg) => write!(f, "SSR pre-headers render failed: {msg}"),
            Self::Streaming(err) => write!(f, "SSR streaming error: {err}"),
            Self::Dehydrate(err) => write!(f, "SSR query dehydration error: {err}"),
            Self::Http(msg) => write!(f, "SSR HTTP response build error: {msg}"),
        }
    }
}

impl std::error::Error for SsrError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Streaming(err) => Some(err),
            Self::Dehydrate(err) => Some(err),
            _ => None,
        }
    }
}

impl From<StreamingError> for SsrError {
    #[inline]
    fn from(err: StreamingError) -> Self {
        Self::Streaming(err)
    }
}

impl From<DehydrateError> for SsrError {
    #[inline]
    fn from(err: DehydrateError) -> Self {
        Self::Dehydrate(err)
    }
}

/// Generates a fresh 128-bit cryptographic per-request CSP nonce encoded with Standard Base64
/// (24 ASCII characters), suitable for `Content-Security-Policy: style-src 'nonce-...'` and
/// [`SsrPageOptions::with_style_nonce`].
pub fn generate_csp_nonce() -> Result<String, SsrError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|err| SsrError::Entropy(err.to_string()))?;
    Ok(BASE64_STANDARD.encode(bytes))
}
