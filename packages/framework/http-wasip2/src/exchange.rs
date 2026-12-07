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
    /// Well-known standard HTTP method (`GET`, `POST`, `OPTIONS`, etc.).
    Standard(http::Method),
    /// Custom extension HTTP method token validated via `http::Method::from_bytes`.
    Other(String),
}

/// URI scheme lifted from `wasi:http/types.scheme`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasiScheme {
    /// Plaintext `http` scheme.
    Http,
    /// TLS `https` scheme.
    Https,
    /// Custom non-HTTP URI scheme string.
    Other(String),
}

/// Stream error mirroring `wasi:io/streams.stream-error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasiStreamError {
    /// Peer or host closed the stream normally (EOF for reads).
    Closed,
    /// Underlying stream operation failed with a diagnostic error description.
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
    /// Performs a non-blocking read of up to `max_bytes` from the stream.
    fn read(&self, max_bytes: u64) -> Result<Vec<u8>, WasiStreamError>;
    /// Returns a child [`Pollable`] that resolves when the stream is readable or closed.
    fn subscribe(&self) -> Pollable;
}

/// Abstraction over `wasi:http/types.incoming-body`.
pub trait WasiIncomingBody: Sized {
    /// Child input-stream type returned by [`Self::stream`].
    type Stream: WasiInputStream;

    /// Takes the single-use `input-stream` handle for reading body bytes.
    fn stream(&self) -> Result<Self::Stream, WasiCallFailed>;

    /// Finalizes `incoming-body` after its child `input-stream` has been dropped.
    fn finish(self);
}

/// Abstraction over `wasi:io/streams.output-stream`.
pub trait WasiOutputStream {
    /// Queries how many bytes may be written immediately without blocking.
    fn check_write(&self) -> Result<u64, WasiStreamError>;
    /// Writes `bytes` (length `<= check_write()`) into the stream buffer.
    fn write(&self, bytes: &[u8]) -> Result<(), WasiStreamError>;
    /// Initiates an asynchronous flush of buffered bytes.
    fn flush(&self) -> Result<(), WasiStreamError>;
    /// Returns a child [`Pollable`] resolving when write budget or flush completes.
    fn subscribe(&self) -> Pollable;
}

/// Abstraction over `wasi:http/types.outgoing-body`.
pub trait WasiOutgoingBody: Sized {
    /// Child output-stream type returned by [`Self::write`].
    type Stream: WasiOutputStream;

    /// Takes the single-use `output-stream` handle for writing response bytes.
    fn write(&self) -> Result<Self::Stream, WasiCallFailed>;

    /// Finalizes `outgoing-body` after its child `output-stream` has been dropped.
    fn finish(self) -> Result<(), String>;
}

/// Abstraction over `wasi:http/types.fields`.
pub trait WasiFields {
    /// Appends one `(name, value)` header pair, preserving duplicates.
    fn append(&self, name: &str, value: &[u8]) -> Result<(), String>;
}

/// Abstraction over `wasi:http/types.outgoing-response`.
pub trait WasiOutgoingResponse {
    /// Outgoing body handle type returned by [`Self::body`].
    type Body: WasiOutgoingBody;

    /// Sets the HTTP status code on the outgoing response.
    fn set_status_code(&self, status: u16) -> Result<(), WasiCallFailed>;
    /// Takes the single-use outgoing body handle.
    fn body(&self) -> Result<Self::Body, WasiCallFailed>;
}

/// Abstraction over `wasi:http/types.response-outparam`.
pub trait WasiResponseOutparam: Sized {
    /// Outgoing response type accepted by [`Self::set_ok`].
    type Response: WasiOutgoingResponse;

    /// Delivers a successful `OutgoingResponse` to the host.
    fn set_ok(self, response: Self::Response);
    /// Delivers a host-level internal error before any response headers were sent.
    fn set_internal_error(self, message: &str);
}

/// Abstraction over `wasi:clocks/monotonic-clock`.
pub trait WasiClock {
    /// Returns the current monotonic timestamp in nanoseconds.
    fn now_ns(&self) -> u64;
    /// Returns a [`Pollable`] resolving once the monotonic clock reaches `instant_ns`.
    fn subscribe_instant(&self, instant_ns: u64) -> Pollable;
}

/// Monomorphized WASI Preview 2 HTTP exchange abstraction covering incoming request metadata,
/// deferred body consumption, outgoing response construction, and monotonic clock deadlines.
pub trait WasiHttpExchange {
    /// Incoming request body resource type.
    type IncomingBody: WasiIncomingBody;
    /// Outgoing response header table type.
    type Fields: WasiFields;
    /// Outgoing response handle type.
    type OutgoingResponse: WasiOutgoingResponse;
    /// Single-use response outparam handle type.
    type ResponseOutparam: WasiResponseOutparam<Response = Self::OutgoingResponse>;
    /// Monotonic clock implementation used for body deadlines.
    type Clock: WasiClock;

    /// Returns the incoming HTTP request method.
    fn method(&self) -> WasiMethod;
    /// Returns the incoming path-and-query component, if present.
    fn path_with_query(&self) -> Option<String>;
    /// Returns the incoming URI scheme, if present.
    fn scheme(&self) -> Option<WasiScheme>;
    /// Returns the incoming URI authority (`host[:port]`), if present.
    fn authority(&self) -> Option<String>;

    /// Visits every incoming `(name, value)` header pair in wire order, preserving duplicates.
    /// Returning `Err(e)` stops iteration immediately.
    fn visit_headers<E>(&self, f: impl FnMut(&str, &[u8]) -> Result<(), E>) -> Result<(), E>;

    /// Consumes the incoming request body (`IncomingRequest::consume`).
    /// MUST ONLY be called after `Server::preflight_request` succeeds with `needs_body() == true`.
    fn consume_body(&mut self) -> Result<Self::IncomingBody, WasiCallFailed>;

    /// Allocates a new empty outgoing HTTP header table.
    fn new_fields(&self) -> Self::Fields;
    /// Creates a new outgoing response wrapping `fields`.
    fn new_outgoing_response(&self, fields: Self::Fields) -> Self::OutgoingResponse;
    /// Takes the single-use response outparam for this exchange.
    fn take_response_outparam(&mut self) -> Option<Self::ResponseOutparam>;
    /// Returns the monotonic clock handle for enforcing read deadlines.
    fn clock(&self) -> &Self::Clock;
}

/// Typed move-once guard around `ResponseOutparam` guaranteeing every control-flow path sets the
/// outparam strictly once and never drops it unset.
pub struct ResponseOutparamGuard<O: WasiResponseOutparam> {
    outparam: Option<O>,
}

impl<O: WasiResponseOutparam> ResponseOutparamGuard<O> {
    /// Wraps a raw `ResponseOutparam` so dropping the guard without setting it emits an internal error.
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
