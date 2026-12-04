//! Typed error enums for the WASI P2 executor, request translation, and streaming I/O layers.

use core::fmt;

use bytes::Bytes;
use http::{Response, StatusCode};
use nativeview_rpc::RpcStatus;
use nativeview_server::protocol_error_response;

use crate::exchange::WasiStreamError;

/// Failure returned by [`crate::block_on`] or [`crate::wait_pollable`] /
/// [`crate::wait_either_pollable`] when a future cannot make progress on this crate's
/// single-threaded `wasi:io/poll` reactor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutorError {
    /// A future returned `Poll::Pending` without registering any WASI `Pollable` (or exceeded
    /// the self-wake guard), so polling again would deadlock or spin indefinitely.
    StalledFuture,
    /// `block_on` was invoked re-entrantly while another `block_on` already owns the thread-local
    /// `wasi:io/poll` reactor.
    ReentrantBlockOn,
    /// A WASI `Pollable` future was polled outside an active `nativeview_http_wasip2::block_on` reactor.
    /// Futures never block inside `Future::poll`; drive them with [`crate::block_on`].
    NoActiveReactor,
}

impl ExecutorError {
    /// Stable human-readable message suitable for a `500 Internal Server Error` protocol response.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StalledFuture => "async handler stalled without registering a WASI pollable",
            Self::ReentrantBlockOn => "re-entrant WASI poll executor invocation is not supported",
            Self::NoActiveReactor => {
                "WASI pollable future polled outside an active nativeview_http_wasip2::block_on reactor"
            }
        }
    }
}

impl fmt::Display for ExecutorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for ExecutorError {}

/// Failure encountered while translating incoming WASI HTTP metadata into `http::request::Parts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestTranslationError {
    InvalidMethod,
    InvalidScheme,
    InvalidAuthority,
    InvalidUri,
    UriTooLong,
    InvalidHeaderName,
    InvalidHeaderValue,
    TooManyHeaders,
    HeadersTooLarge,
}

impl RequestTranslationError {
    /// Single source of truth for HTTP status code and protocol error message.
    #[inline]
    pub const fn status_and_message(self) -> (StatusCode, &'static str) {
        match self {
            Self::InvalidMethod => (StatusCode::BAD_REQUEST, "invalid HTTP request method"),
            Self::InvalidScheme => (StatusCode::BAD_REQUEST, "invalid HTTP request scheme"),
            Self::InvalidAuthority => (StatusCode::BAD_REQUEST, "invalid HTTP request authority"),
            Self::InvalidUri => (StatusCode::BAD_REQUEST, "invalid HTTP request URI"),
            Self::UriTooLong => (StatusCode::BAD_REQUEST, "HTTP request URI exceeds limit"),
            Self::InvalidHeaderName => (StatusCode::BAD_REQUEST, "invalid HTTP header name"),
            Self::InvalidHeaderValue => (StatusCode::BAD_REQUEST, "invalid HTTP header value"),
            Self::TooManyHeaders => (
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "request header count exceeds configured max_header_count",
            ),
            Self::HeadersTooLarge => (
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "request header bytes exceed configured max_header_bytes",
            ),
        }
    }

    /// Converts this request translation rejection into a Connect-compatible protocol error
    /// HTTP response (`400 Bad Request` or `431 Request Header Fields Too Large`).
    pub fn to_http_response(self) -> Response<Bytes> {
        let (http_status, message) = self.status_and_message();
        let mut resp = protocol_error_response(RpcStatus::InvalidArgument, message);
        *resp.status_mut() = http_status;
        resp
    }
}

impl fmt::Display for RequestTranslationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.status_and_message().1)
    }
}

impl std::error::Error for RequestTranslationError {}

/// Failure encountered while streaming an incoming WASI HTTP body within configured byte and
/// time budgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyReadError {
    StreamUnavailable,
    TooLarge { limit: usize },
    Timeout,
    Stream(WasiStreamError),
    Executor(ExecutorError),
}

impl fmt::Display for BodyReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StreamUnavailable => {
                f.write_str("incoming WASI request body stream is unavailable")
            }
            Self::TooLarge { limit } => {
                write!(f, "request body exceeds configured limit ({limit} bytes)")
            }
            Self::Timeout => f.write_str("request body read timed out"),
            Self::Stream(err) => write!(f, "incoming body stream error: {err}"),
            Self::Executor(err) => write!(f, "WASI poll executor error during read: {err}"),
        }
    }
}

impl std::error::Error for BodyReadError {}

/// Failure encountered while emitting an `http::Response<Bytes>` onto WASI `ResponseOutparam` /
/// `OutgoingBody`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResponseWriteError {
    OutparamMissing,
    HeaderError(String),
    InvalidStatus(u16),
    BodyUnavailable,
    StreamUnavailable,
    Stream(WasiStreamError),
    Finish(String),
    Executor(ExecutorError),
}

impl fmt::Display for ResponseWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutparamMissing => f.write_str("WASI response outparam was already consumed"),
            Self::HeaderError(msg) => write!(f, "failed to encode WASI response header: {msg}"),
            Self::InvalidStatus(code) => write!(f, "WASI rejected HTTP status code {code}"),
            Self::BodyUnavailable => f.write_str("outgoing WASI response body is unavailable"),
            Self::StreamUnavailable => {
                f.write_str("outgoing WASI response body stream is unavailable")
            }
            Self::Stream(err) => write!(f, "outgoing body stream write error: {err}"),
            Self::Finish(msg) => write!(f, "outgoing WASI body finish failed: {msg}"),
            Self::Executor(err) => write!(f, "WASI poll executor error during write: {err}"),
        }
    }
}

impl std::error::Error for ResponseWriteError {}
