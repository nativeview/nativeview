//! Thin `wasi:http/incoming-handler` edge/serverless adapter and compact single-threaded
//! `wasi:io/poll` reactor for sans-I/O [`nativeview_server`].
//!
//! `nativeview-http-wasip2` runs any `nativeview-server` RPC service on WASI Preview 2 edge
//! runtimes (such as Wasmtime `wasi:http/proxy`) without `wstd`, `tokio`, `hyper`, `tower`,
//! `axum`, or `serde_json`. It enforces header and URI ceilings, executes zero-body-read
//! preflight (`Server::preflight_request`) before consuming `IncomingBody`, streams bounded
//! request bodies with `monotonic-clock` deadlines, chunks outgoing writes safely via
//! `check_write` + `subscribe`, and exports the component entrypoint declaratively with
//! [`export_nv_wasip2_handler!`].
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc-wasip2`
//! feature.
//!
//! **Rust-only crate:** `nativeview-http-wasip2` is a Rust WASI Preview 2 edge server adapter for
//! `nativeview-server` and does not ship Swift, Kotlin, Dart, C++, or TypeScript client bindings.
//! Multi-language client apps calling HTTP or RPC endpoints should use
//! [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`) or
//! [`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
//! (`QueryClient`).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use core::time::Duration;
//! use nativeview_http_wasip2::WasiHttpConfig;
//!
//! let cfg = WasiHttpConfig::new()
//!     .with_max_header_count(64)
//!     .with_max_header_bytes(32 * 1024)
//!     .with_body_read_timeout(Some(Duration::from_secs(15)));
//!
//! assert!(!cfg.nested_rpc);
//! assert_eq!(cfg.max_header_count, 64);
//! assert_eq!(cfg.max_header_bytes, 32 * 1024);
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`handle_exchange`] / [`handle_exchange_async`] (and `handle_wasi_request` on
//!   `wasm32-wasip2`): Translates request metadata, runs `Server::preflight_request` before reading
//!   body bytes, reads bounded bodies, executes the procedure, and streams the outgoing response.
//! - [`block_on`], [`wait_pollable`], & [`wait_either_pollable`]: Compact single-threaded
//!   `wasi:io/poll` reactor with zero heap allocation on ready-first-poll and `<= 4` pollables.
//! - [`WasiHttpExchange`] & [`ResponseOutparamGuard`]: Zero-cost monomorphized abstraction
//!   implemented by `wasip2` on `wasm32-wasip2` and by `testing::MockWasiExchange` on native hosts.
//! - [`WasiHttpConfig`] & [`export_nv_wasip2_handler!`]: Header/URI/body timeout configuration and
//!   macro-only WASI Component Model proxy export.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod adapter;
pub mod config;
pub mod error;
pub mod exchange;
pub mod executor;
pub mod stream_write;
#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
pub mod testing;
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub mod wasi_impl;

#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub use adapter::{handle_wasi_request, handle_wasi_request_async};
pub use adapter::{
    build_request_uri, emit_response_async, handle_exchange, handle_exchange_async,
    read_bounded_body, run_request_to_response, translate_headers_into, translate_request_parts,
    wasi_method_to_http,
};
pub use config::{
    WasiHttpConfig, DEFAULT_BODY_READ_TIMEOUT, DEFAULT_MAX_CONSECUTIVE_SELF_WAKES,
    DEFAULT_MAX_HEADER_BYTES, DEFAULT_MAX_HEADER_COUNT, DEFAULT_MAX_URI_BYTES,
    DEFAULT_READ_CHUNK_BYTES,
};
pub use error::{BodyReadError, ExecutorError, RequestTranslationError, ResponseWriteError};
pub use exchange::{
    ResponseOutparamGuard, WasiCallFailed, WasiClock, WasiFields, WasiHttpExchange,
    WasiIncomingBody, WasiInputStream, WasiMethod, WasiOutgoingBody, WasiOutgoingResponse,
    WasiOutputStream, WasiResponseOutparam, WasiScheme, WasiStreamError,
};
pub use executor::{
    block_on, block_on_with_self_wake_limit, wait_either_pollable, wait_pollable, PollRace,
    Pollable, WaitEitherPollable, WaitPollable,
};
pub use stream_write::{
    open_streaming_response, write_stream_chunk_and_flush, write_stream_chunk_until_deadline,
};

#[doc(hidden)]
#[allow(missing_docs)]
pub mod __private {
    use nativeview_server::Server;

    #[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
    pub use wasip2;

    /// Helper trait letting `export_nv_wasip2_handler!` accept factory functions returning either
    /// `&'a Server<...>` (e.g. via `OnceLock`) or `Server<...>` by value.
    pub trait ServerRef<S, U, A, C> {
        fn as_server(&self) -> &Server<S, U, A, C>;
    }

    impl<S, U, A, C> ServerRef<S, U, A, C> for Server<S, U, A, C> {
        #[inline]
        fn as_server(&self) -> &Server<S, U, A, C> {
            self
        }
    }

    impl<S, U, A, C> ServerRef<S, U, A, C> for &Server<S, U, A, C> {
        #[inline]
        fn as_server(&self) -> &Server<S, U, A, C> {
            self
        }
    }
}

/// Declaratively exports a `wasi:http/incoming-handler` Component Model entrypoint backed by
/// `handle_wasi_request` / [`handle_exchange`] without proc macros or a direct `wasip2`
/// dependency in the caller crate.
///
/// On non-WASI targets this expands a compile-time signature check so native `cargo check` and
/// `cargo clippy` validate the server factory and config without emitting WASI exports.
///
/// # Examples
///
/// ```rust
/// use nativeview_http_wasip2::{export_nv_wasip2_handler, WasiHttpConfig};
/// use nativeview_server::{AnonymousAuth, CsrfPolicy, RpcRegistry, Server, ServerConfig};
///
/// fn build_server() -> Server<(), (), AnonymousAuth> {
///     Server::new(
///         (),
///         RpcRegistry::<(), ()>::builder().build(),
///         AnonymousAuth,
///         CsrfPolicy::bearer_only(),
///         ServerConfig::default(),
///     )
/// }
///
/// export_nv_wasip2_handler!(build_server, config = WasiHttpConfig::new());
/// ```
#[macro_export]
macro_rules! export_nv_wasip2_handler {
    ($server_fn:path $(,)?) => {
        $crate::export_nv_wasip2_handler!(
            $server_fn,
            config = $crate::WasiHttpConfig::new()
        );
    };
    ($server_fn:path, config = $config_expr:expr $(,)?) => {
        #[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
        const _: () = {
            struct __NvWasiP2Component;

            impl $crate::__private::wasip2::exports::http::incoming_handler::Guest
                for __NvWasiP2Component
            {
                fn handle(
                    request: $crate::__private::wasip2::http::types::IncomingRequest,
                    response_out: $crate::__private::wasip2::http::types::ResponseOutparam,
                ) {
                    let server = $server_fn();
                    let config: $crate::WasiHttpConfig = $config_expr;
                    $crate::handle_wasi_request(
                        $crate::__private::ServerRef::as_server(&server),
                        request,
                        response_out,
                        config,
                    );
                }
            }

            $crate::__private::wasip2::http::proxy::export!(
                __NvWasiP2Component with_types_in $crate::__private::wasip2
            );
        };

        #[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
        #[allow(dead_code)]
        const _: fn() = || {
            let server = $server_fn();
            let _server_ref = $crate::__private::ServerRef::as_server(&server);
            let _config: $crate::WasiHttpConfig = $config_expr;
        };
    };
}
