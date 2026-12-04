#![cfg_attr(doctest, doc = include_str!("../README.md"))]

//! Thin `wasi:http/incoming-handler` edge/serverless adapter and compact `wasi:io/poll` reactor
//! for sans-I/O `nativeview-server`.

pub mod adapter;
pub mod config;
pub mod error;
pub mod exchange;
pub mod executor;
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

#[doc(hidden)]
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
