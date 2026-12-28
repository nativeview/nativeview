//! Typed HTTP errors and Direct-FFI [`NvModStatus`] mapping.

use core::fmt;

use nativeview_abi::NvModStatus;

/// Error returned by the HTTP client, URL parser, SSRF validator, or streaming decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// Request URL is empty, malformed, too long, contains control characters, or carries userinfo.
    InvalidUrl(String),
    /// Request header name or value contains illegal characters (e.g. CR/LF/NUL injection).
    InvalidHeader(String),
    /// Request method, body source, multipart boundary, or policy parameter is invalid.
    InvalidRequest(String),
    /// Target resolved to an IP address blocked by the active [`crate::SsrfPolicy`].
    SsrfBlocked {
        /// Target hostname.
        host: String,
        /// Blocked IP address string.
        addr: String,
    },
    /// Target URL or redirect used a disallowed scheme (e.g. `file://`, `data:`, or `http://` under `HttpsOnly`).
    SchemeBlocked(String),
    /// Target requires `https://` but the `https` crate feature is disabled.
    UnsupportedHttps,
    /// Redirect chain exceeded the configured maximum hop limit.
    TooManyRedirects {
        /// Configured hop ceiling.
        limit: u32,
    },
    /// Response body (raw or decompressed) exceeded the configured maximum byte ceiling.
    ResponseTooLarge {
        /// Observed or declared size in bytes.
        size: usize,
        /// Active ceiling in bytes.
        limit: usize,
    },
    /// Response compression stream (`gzip`, `deflate`, `br`) was invalid or truncated.
    Decompression(String),
    /// Connect, read, write, or overall request deadline expired.
    Timeout(String),
    /// Request was cancelled cooperatively before completion.
    Cancelled,
    /// Underlying socket, DNS, or TLS I/O error.
    Io(String),
    /// TLS peer certificate chain did not match any configured SPKI SHA-256 pin for the host.
    CertificatePinMismatch {
        /// Target hostname whose configured SPKI pins did not match.
        host: String,
    },
    /// Server returned an unexpected HTTP status code (e.g. `401`, `403`, `503` on an SSE stream).
    HttpStatus(u16),
    /// Server returned an invalid or truncated HTTP/1.1 response.
    MalformedResponse(String),
    /// Backend is unavailable in the current environment or saturated.
    Unavailable(String),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(msg) => write!(f, "invalid HTTP URL: {msg}"),
            Self::InvalidHeader(msg) => write!(f, "invalid HTTP header: {msg}"),
            Self::InvalidRequest(msg) => write!(f, "invalid HTTP request: {msg}"),
            Self::SsrfBlocked { host, addr } => {
                write!(
                    f,
                    "SSRF policy blocked request to '{host}' (resolved to {addr})"
                )
            }
            Self::SchemeBlocked(msg) => write!(f, "blocked URL scheme: {msg}"),
            Self::UnsupportedHttps => f.write_str(
                "HTTPS support requires enabling the `https` feature on `nativeview-http`",
            ),
            Self::TooManyRedirects { limit } => {
                write!(f, "HTTP redirect limit ({limit}) exceeded")
            }
            Self::ResponseTooLarge { size, limit } => {
                write!(
                    f,
                    "HTTP response size ({size} bytes) exceeded limit ({limit} bytes)"
                )
            }
            Self::Decompression(msg) => write!(f, "HTTP response decompression failed: {msg}"),
            Self::Timeout(msg) => write!(f, "HTTP request timed out: {msg}"),
            Self::Cancelled => f.write_str("HTTP request cancelled"),
            Self::Io(msg) => write!(f, "HTTP I/O error: {msg}"),
            Self::CertificatePinMismatch { host } => {
                write!(f, "TLS certificate pin mismatch for '{host}'")
            }
            Self::HttpStatus(status) => write!(f, "unexpected HTTP status {status}"),
            Self::MalformedResponse(msg) => write!(f, "malformed HTTP response: {msg}"),
            Self::Unavailable(msg) => write!(f, "HTTP backend unavailable: {msg}"),
        }
    }
}

impl std::error::Error for HttpError {}

/// Maps an [`HttpError`] onto the Direct-FFI [`NvModStatus`] wire status code.
#[must_use]
#[inline]
pub fn http_error_to_status(err: &HttpError) -> NvModStatus {
    match err {
        HttpError::InvalidUrl(_) | HttpError::InvalidHeader(_) | HttpError::InvalidRequest(_) => {
            NvModStatus::InvalidArg
        }
        HttpError::SsrfBlocked { .. }
        | HttpError::SchemeBlocked(_)
        | HttpError::HttpStatus(401 | 403) => NvModStatus::PermissionDenied,
        HttpError::UnsupportedHttps | HttpError::Unavailable(_) => NvModStatus::Unsupported,
        HttpError::Cancelled => NvModStatus::Cancelled,
        HttpError::Decompression(_) | HttpError::MalformedResponse(_) => NvModStatus::Codec,
        HttpError::TooManyRedirects { .. }
        | HttpError::ResponseTooLarge { .. }
        | HttpError::Timeout(_)
        | HttpError::Io(_)
        | HttpError::CertificatePinMismatch { .. }
        | HttpError::HttpStatus(_) => NvModStatus::IoError,
    }
}
