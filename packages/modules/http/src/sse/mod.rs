//! Target-independent sans-I/O WHATWG EventSource (`text/event-stream` / SSE) parser,
//! reconnection policy, connection state machine types, and error taxonomy.
//!
//! Compiles on both native targets and `wasm32` with zero socket, TLS, or browser DOM
//! dependencies so native `ReconnectingSseStream` and browser `nativeview-http-web`
//! clients share identical parsing, backoff, and error-classification semantics.

mod parser;

use core::fmt;

use crate::error::HttpError;

pub use parser::SseParser;

/// Default maximum buffered bytes for a single SSE event/line (`1 MiB`).
pub const DEFAULT_MAX_SSE_EVENT_BYTES: usize = 1024 * 1024;

/// Upper safety bound for any SSE reconnect delay (`24 hours`), preventing timer overflows when a
/// peer sends an extreme `retry:` directive (such as `u64::MAX`).
pub const MAX_SSE_RETRY_DELAY_MS: u64 = 24 * 60 * 60 * 1_000;

/// One dispatched Server-Sent Event per the WHATWG EventSource specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// Event type (`"message"` by default when no `event:` field was sent).
    pub event: String,
    /// Event payload joined by `\n` across multiple `data:` lines.
    pub data: String,
    /// Last event ID in effect when this event was dispatched.
    pub id: String,
    /// Optional server-suggested reconnection delay in milliseconds (`retry:`).
    pub retry_ms: Option<u64>,
}

/// Lifecycle state of a reconnecting Server-Sent Events client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SseConnectionState {
    /// Establishing an initial SSE connection.
    Connecting,
    /// Connected and receiving events from the stream.
    Connected,
    /// Waiting to reconnect after a disconnect or transient error.
    Reconnecting {
        /// 1-based consecutive reconnect attempt number since the last healthy connection.
        attempt: u32,
        /// Scheduled backoff delay before the next attempt, in milliseconds.
        delay_ms: u64,
    },
    /// Stream is paused and will not read or reconnect until resumed.
    Paused,
    /// Stream is permanently closed and will not reconnect.
    Closed,
}

/// Typed error reported by cross-platform SSE clients (`nativeview-http` and `nativeview-http-web`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseStreamError {
    /// Server rejected authentication (HTTP 401); non-retryable.
    Unauthorized(u16),
    /// Server denied access (HTTP 403); non-retryable.
    Forbidden(u16),
    /// Server returned another unexpected non-200 HTTP status code.
    HttpStatus(u16),
    /// Underlying transport, network, I/O, MIME, or configuration error.
    Transport(String),
    /// Single buffered SSE event or line exceeded `max_event_bytes`.
    FrameTooLarge,
}

impl SseStreamError {
    /// Classifies a non-200 HTTP status code into [`SseStreamError`].
    #[must_use]
    #[inline]
    pub const fn from_http_status(status: u16) -> Self {
        match status {
            401 => Self::Unauthorized(status),
            403 => Self::Forbidden(status),
            other => Self::HttpStatus(other),
        }
    }

    /// Maps an [`HttpError`] onto [`SseStreamError`].
    #[must_use]
    pub fn from_http_error(err: &HttpError) -> Self {
        match err {
            HttpError::HttpStatus(code) => Self::from_http_status(*code),
            HttpError::ResponseTooLarge { .. } => Self::FrameTooLarge,
            other => Self::Transport(other.to_string()),
        }
    }

    /// Returns `true` for non-retryable authentication/authorization errors (`401` / `403`).
    #[must_use]
    #[inline]
    pub const fn is_auth_error(&self) -> bool {
        matches!(self, Self::Unauthorized(_) | Self::Forbidden(_))
    }

    /// Returns `true` when this error is transient and eligible for automatic reconnection.
    ///
    /// `401 Unauthorized`, `403 Forbidden`, non-transient `4xx` statuses, and
    /// [`Self::FrameTooLarge`] are never retried.
    #[must_use]
    #[inline]
    pub const fn is_retryable(&self) -> bool {
        match self {
            Self::Unauthorized(_) | Self::Forbidden(_) | Self::FrameTooLarge => false,
            Self::HttpStatus(status) => is_retryable_sse_status(*status),
            Self::Transport(_) => true,
        }
    }

    /// Returns the HTTP status code if this error originated from an HTTP status response.
    #[must_use]
    #[inline]
    pub const fn http_status(&self) -> Option<u16> {
        match self {
            Self::Unauthorized(code) | Self::Forbidden(code) | Self::HttpStatus(code) => {
                Some(*code)
            }
            Self::Transport(_) | Self::FrameTooLarge => None,
        }
    }
}

impl fmt::Display for SseStreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized(status) => write!(f, "SSE unauthorized (HTTP {status})"),
            Self::Forbidden(status) => write!(f, "SSE forbidden (HTTP {status})"),
            Self::HttpStatus(status) => write!(f, "SSE endpoint returned HTTP {status}"),
            Self::Transport(msg) => write!(f, "SSE transport error: {msg}"),
            Self::FrameTooLarge => f.write_str("SSE event frame exceeded max_event_bytes"),
        }
    }
}

impl std::error::Error for SseStreamError {}

/// Returns `true` if a non-200 HTTP status code is transient and safe to retry with backoff
/// (`408 Request Timeout`, `429 Too Many Requests`, and `5xx` server errors such as `503`).
#[must_use]
#[inline]
pub const fn is_retryable_sse_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

/// Returns `true` when an HTTP `Content-Type` header value has the `text/event-stream` media type
/// (ignoring optional parameters such as `; charset=utf-8`).
#[must_use]
#[inline]
pub fn is_event_stream_content_type(content_type: &str) -> bool {
    content_type
        .split(';')
        .next()
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/event-stream"))
}

/// Configuration for automatic SSE `Last-Event-ID` reconnection with exponential backoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseReconnectConfig {
    /// Whether to reconnect automatically when the underlying stream ends cleanly or errors.
    pub enabled: bool,
    /// Maximum number of reconnect attempts (`0` = never reconnect).
    pub max_reconnects: u32,
    /// Base delay between reconnects in milliseconds when the server has not sent a `retry:`
    /// field (default: `1_000` ms).
    pub default_retry_ms: u64,
    /// Upper bound in milliseconds for exponential backoff delays (default: `30_000` ms).
    pub max_retry_ms: u64,
}

impl Default for SseReconnectConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_reconnects: 5,
            default_retry_ms: 1_000,
            max_retry_ms: 30_000,
        }
    }
}

impl SseReconnectConfig {
    /// Returns a configuration with automatic reconnection disabled.
    #[must_use]
    #[inline]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            max_reconnects: 0,
            default_retry_ms: 1_000,
            max_retry_ms: 30_000,
        }
    }

    /// Enables or disables automatic reconnection.
    #[must_use]
    #[inline]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Sets the maximum number of reconnect attempts (`0` disables retries).
    #[must_use]
    #[inline]
    pub const fn with_max_reconnects(mut self, max_reconnects: u32) -> Self {
        self.max_reconnects = max_reconnects;
        self
    }

    /// Sets the base reconnect delay used when the server has not sent a `retry:` directive.
    #[must_use]
    #[inline]
    pub const fn with_default_retry_ms(mut self, default_retry_ms: u64) -> Self {
        self.default_retry_ms = default_retry_ms;
        self
    }

    /// Sets the exponential backoff ceiling in milliseconds.
    #[must_use]
    #[inline]
    pub const fn with_max_retry_ms(mut self, max_retry_ms: u64) -> Self {
        self.max_retry_ms = max_retry_ms;
        self
    }

    /// Computes the reconnect delay in milliseconds for 1-based `attempt`, honoring any
    /// server-supplied `server_retry_ms` (`retry:` field) as the base delay and doubling on
    /// consecutive failed attempts up to `max(self.max_retry_ms, base)` (clamped to
    /// [`MAX_SSE_RETRY_DELAY_MS`]).
    #[must_use]
    #[inline]
    pub const fn delay_ms_for_attempt(&self, attempt: u32, server_retry_ms: Option<u64>) -> u64 {
        let base = match server_retry_ms {
            Some(ms) => ms,
            None => self.default_retry_ms,
        };
        let shift = attempt.saturating_sub(1);
        let clamped_shift = if shift > 30 { 30 } else { shift };
        let factor = 1u64 << clamped_shift;
        let raw = base.saturating_mul(factor);
        let upper = if self.max_retry_ms > base {
            self.max_retry_ms
        } else {
            base
        };
        let capped = if raw < upper { raw } else { upper };
        if capped < MAX_SSE_RETRY_DELAY_MS {
            capped
        } else {
            MAX_SSE_RETRY_DELAY_MS
        }
    }
}
