//! Streaming Server-Side Rendering (SSR) orchestrator for `native-view-engine` web applications
//! across both dedicated Tokio `LocalSet` server pools (`feature = "hyper"`, default) and
//! single-threaded WASI Preview 2 edge runtimes (`feature = "wasip2"`).
//!
//! `nativeview-ssr` executes `!Send` [`nativeview_view::ReactiveSurface`] trees without a Virtual
//! DOM, uniting:
//! - **Adaptive Light-DOM fast path**: Returns buffered `200 OK` Light-DOM HTML when zero suspense
//!   boundaries suspend.
//! - **Out-of-order Declarative Shadow DOM streaming**: Flushes the HTML shell immediately with
//!   `<slot name="nv-slot-...">` placeholders and streams CSS-deduplicated `<div slot="nv-slot-...">`
//!   deltas as async boundaries resolve.
//! - **Atomic per-slot `NV0Q` v2 query dehydration**: Emits query hydration payloads strictly
//!   before each matching slot DOM delta so mid-stream WASM hydration stays consistent.
//! - **Immediate client-disconnect cancellation**: Dropping the HTTP response body (Hyper) or
//!   closing the outgoing stream (WASI Preview 2) drops the `ReactiveSurface` and cancels in-flight
//!   futures promptly.
//! - **Strict zero-inline-JS CSP defaults**: Generates 128-bit CSPRNG per-request nonces
//!   ([`generate_csp_nonce`]) and keeps pre-hydration inline replay disabled by default.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `ssr` or
//! `fullstack` feature.
//!
//! **Rust-only crate:** `nativeview-ssr` is a Rust server-side rendering orchestrator over
//! `!Send` `nativeview_view::ReactiveSurface` trees and does not ship Swift, Kotlin, Dart, C++,
//! or TypeScript client bindings. See
//! [Web WASM & SSR Host](https://nativeview.org/docs/hosts/web-wasm-ssr) and
//! [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_backend_web::WebBackend;
//! use nativeview_ssr::{generate_csp_nonce, ReactiveSsr, SsrPageOptions, StreamPlan};
//! use nativeview_view::Text;
//!
//! let nonce = generate_csp_nonce().expect("CSPRNG nonce");
//! let page = SsrPageOptions::new("Issues", WebBackend::new)
//!     .with_style_nonce(nonce)
//!     .with_modulepreload_src("/assets/app.js")
//!     .with_async_boot_src("/assets/app.js");
//! let plan = StreamPlan::default();
//! let html = ReactiveSsr::render_to_string(&page, || Text("Hello SSR")).unwrap();
//! assert!(html.contains("Hello SSR"));
//! # let _ = plan;
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`ReactiveSsr`] & [`StreamingSuspense`]: Synchronous (`render_reactive_to_string`) and
//!   streaming rendering helpers plus `StateSlab` snapshot helpers ([`push_state_snapshot_tag`],
//!   [`extract_state_snapshot`]).
//! - `SsrLocalPool` & [`SsrLocalPoolConfig`] (`feature = "hyper"`): Round-robin pool of dedicated
//!   single-threaded Tokio `LocalSet` worker threads with bounded queue backpressure.
//! - `wasip2` (`feature = "wasip2"`): Zero-Tokio WASI Preview 2 streaming SSR adapter
//!   (`handle_ssr_exchange`, `handle_ssr_query_exchange`, `export_nv_wasip2_ssr_handler!`) driven
//!   on `nativeview-http-wasip2`'s `wasi:io/poll` reactor.
//! - [`SsrPageOptions`] & [`StreamPlan`]: Per-request HTML document metadata, plugin-configured
//!   `WebBackend` factory, CSP nonces, deadlines, keepalive cadence, and channel capacity.
//! - [`generate_csp_nonce`] & [`SsrError`]: Cryptographic nonce generation and pre-headers error
//!   reporting.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod crawlers;
mod head;
mod links;
pub use crawlers::{
    ChangeFreq, RobotsRule, SitemapEntry, render_robots_txt, render_sitemap_xml, robots_txt,
    sitemap_xml,
};
pub use head::HeadMeta;
mod options;
mod response;
pub use nativeview_backend_web::{
    StreamingDocumentOptions,
    ssr::{DocumentHead, THEME_SCRIPT_CSP},
};
pub use nativeview_server::ResponseControl;
pub use response::try_use_response_control;
mod route;
pub use route::{
    replay_page_script_csp, HydrationMode, HydrationStrategy, RenderMode, RouteDelivery,
    HYDRATE_SCRIPT_CSP,
};
mod soft_nav;
#[cfg(feature = "hyper")]
mod pool;
pub mod reactive;
#[cfg(feature = "hyper")]
mod render;
#[cfg(feature = "wasip2")]
pub mod wasip2;

use core::fmt;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use nativeview_backend_web::StreamingError;
use nativeview_query::DehydrateError;

pub use nativeview_web_delivery::client_hints::ClientHintsSnapshot;
pub use nativeview_web_delivery::boot_plan::{
    AdaptiveBootPolicy, DeviceTier, EarlyCacheMode, EarlyCredentials, EarlyFetchMethod,
    EarlyFetchSpec, EarlySyncSpec, IslandAssetSpec, PreconnectOrigin, SoftNavigationPolicy,
    SpeculationPolicy, WebBootPlan, WebHydrationMode,
};
pub use options::{
    SsrLocalPoolConfig, SsrPageOptions, StreamPlan, DEFAULT_CHANNEL_CAPACITY,
    DEFAULT_KEEPALIVE_INTERVAL, DEFAULT_QUEUE_CAPACITY_PER_WORKER, DEFAULT_TOTAL_DEADLINE,
    FAST_PATH_HTTP_HEADERS,
};
#[cfg(feature = "hyper")]
pub use pool::SsrLocalPool;
#[cfg(feature = "hyper")]
pub use reactive::{render_reactive_query_stream, render_reactive_stream};
pub use reactive::{
    extract_state_snapshot, push_state_snapshot_tag, render_reactive_to_string, ReactiveSsr,
    ReactiveSsrOutput, StreamingSuspense, STATE_SNAPSHOT_SCRIPT_TYPE,
};
#[cfg(all(feature = "wasip2", target_arch = "wasm32", target_os = "wasi"))]
pub use wasip2::{handle_wasi_ssr_query_request, handle_wasi_ssr_request};
#[cfg(feature = "wasip2")]
pub use wasip2::{
    handle_ssr_exchange, handle_ssr_exchange_async, handle_ssr_query_exchange,
    handle_ssr_query_exchange_async, SsrWasiError,
};

#[cfg(feature = "wasip2")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod __private {
    pub use nativeview_http_wasip2 as http_wasip2;
    pub use nativeview_view::ReactiveSurface;
}

/// Errors produced by streaming SSR orchestration and [`generate_csp_nonce`].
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
