//! Zero-cost monomorphized `WasiHttpExchange` abstraction and move-once `ResponseOutparamGuard`.
//!
//! Implemented directly by `wasip2` on `wasm32-wasip2` and by [`crate::testing::MockWasiExchange`]
//! on native targets so the exact same request/body/response state machine is exercised in both
//! environments without dynamic dispatch or WASI linker stubs.

use core::fmt;

use crate::executor::Pollable;

/// HTTP method lifted from `wasi:http/types.method`.
///
/// Standard HTTP methods map straight to `http::Method` with zero heap allocation; custom
/// `Other(String)` tokens are validated via `http::Method::from_bytes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasiMethod {
    Standard(http::Method),
    Other(String),
}

/// URI scheme lifted from `wasi:http/types.scheme`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasiScheme {
    Http,
    Https,
    Other(String),
}

/// Stream error mirroring `wasi:io/streams.stream-error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasiStreamError {
    Closed,
    LastOperationFailed(String),
}

impl fmt::Display for WasiStreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("stream closed"),
            Self::LastOperationFailed(msg) => write!(f, "stream operation failed: {msg}"),
        }
    }
}

impl std::error::Error for WasiStreamError {}

/// Typed error marker replacing bare `()` for fallible WASI host resource calls
/// (`consume`, `stream`, `write`, `set_status_code`, `body`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasiCallFailed;

impl fmt::Display for WasiCallFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WASI host resource call returned an error")
    }
}

impl std::error::Error for WasiCallFailed {}

/// Abstraction over `wasi:io/streams.input-stream`.
pub trait WasiInputStream {
    fn read(&self, max_bytes: u64) -> Result<Vec<u8>, WasiStreamError>;
    fn subscribe(&self) -> Pollable;
}

/// Abstraction over `wasi:http/types.incoming-body`.
pub trait WasiIncomingBody: Sized {
    type Stream: WasiInputStream;

    fn stream(&self) -> Result<Self::Stream, WasiCallFailed>;

    /// Finalizes `incoming-body` after its child `input-stream` has been dropped.
    fn finish(self);
}

/// Abstraction over `wasi:io/streams.output-stream`.
pub trait WasiOutputStream {
    fn check_write(&self) -> Result<u64, WasiStreamError>;
    fn write(&self, bytes: &[u8]) -> Result<(), WasiStreamError>;
    fn flush(&self) -> Result<(), WasiStreamError>;
    fn subscribe(&self) -> Pollable;
}

/// Abstraction over `wasi:http/types.outgoing-body`.
pub trait WasiOutgoingBody: Sized {
    type Stream: WasiOutputStream;

    fn write(&self) -> Result<Self::Stream, WasiCallFailed>;

    /// Finalizes `outgoing-body` after its child `output-stream` has been dropped.
    fn finish(self) -> Result<(), String>;
}

/// Abstraction over `wasi:http/types.fields`.
pub trait WasiFields {
    fn append(&self, name: &str, value: &[u8]) -> Result<(), String>;
}

/// Abstraction over `wasi:http/types.outgoing-response`.
pub trait WasiOutgoingResponse {
    type Body: WasiOutgoingBody;

    fn set_status_code(&self, status: u16) -> Result<(), WasiCallFailed>;
    fn body(&self) -> Result<Self::Body, WasiCallFailed>;
}

/// Abstraction over `wasi:http/types.response-outparam`.
pub trait WasiResponseOutparam: Sized {
    type Response: WasiOutgoingResponse;

    fn set_ok(self, response: Self::Response);
    fn set_internal_error(self, message: &str);
}

/// Abstraction over `wasi:clocks/monotonic-clock`.
pub trait WasiClock {
    fn now_ns(&self) -> u64;
    fn subscribe_instant(&self, instant_ns: u64) -> Pollable;
}

/// Monomorphized WASI Preview 2 HTTP exchange abstraction covering incoming request metadata,
/// deferred body consumption, outgoing response construction, and monotonic clock deadlines.
pub trait WasiHttpExchange {
    type IncomingBody: WasiIncomingBody;
    type Fields: WasiFields;
    type OutgoingResponse: WasiOutgoingResponse;
    type ResponseOutparam: WasiResponseOutparam<Response = Self::OutgoingResponse>;
    type Clock: WasiClock;

    fn method(&self) -> WasiMethod;
    fn path_with_query(&self) -> Option<String>;
    fn scheme(&self) -> Option<WasiScheme>;
    fn authority(&self) -> Option<String>;

    /// Visits every incoming `(name, value)` header pair in wire order, preserving duplicates.
    /// Returning `Err(e)` stops iteration immediately.
    fn visit_headers<E>(&self, f: impl FnMut(&str, &[u8]) -> Result<(), E>) -> Result<(), E>;

    /// Consumes the incoming request body (`IncomingRequest::consume`).
    /// MUST ONLY be called after `Server::preflight_request` succeeds with `needs_body() == true`.
    fn consume_body(&mut self) -> Result<Self::IncomingBody, WasiCallFailed>;

    fn new_fields(&self) -> Self::Fields;
    fn new_outgoing_response(&self, fields: Self::Fields) -> Self::OutgoingResponse;
    fn take_response_outparam(&mut self) -> Option<Self::ResponseOutparam>;
    fn clock(&self) -> &Self::Clock;
}

/// Typed move-once guard around `ResponseOutparam` guaranteeing every control-flow path sets the
/// outparam strictly once and never drops it unset.
pub struct ResponseOutparamGuard<O: WasiResponseOutparam> {
    outparam: Option<O>,
}

impl<O: WasiResponseOutparam> ResponseOutparamGuard<O> {
    #[inline]
    pub const fn new(outparam: O) -> Self {
        Self {
            outparam: Some(outparam),
        }
    }

    /// Consumes the guard and delivers an `Ok(OutgoingResponse)` to the WASI host.
    #[inline]
    pub fn set_ok(mut self, response: O::Response) {
        if let Some(out) = self.outparam.take() {
            out.set_ok(response);
        }
    }

    /// Consumes the guard and delivers a WASI `ErrorCode::InternalError` to the host.
    #[inline]
    pub fn set_internal_error(mut self, message: &str) {
        if let Some(out) = self.outparam.take() {
            out.set_internal_error(message);
        }
    }
}

impl<O: WasiResponseOutparam> Drop for ResponseOutparamGuard<O> {
    fn drop(&mut self) {
        if let Some(out) = self.outparam.take() {
            out.set_internal_error("handler terminated before sending an HTTP response");
        }
    }
}
