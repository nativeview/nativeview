//! Configuration, observer callbacks, and cooperative close handle for
//! [`super::ReconnectingSseStream`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::spec::HttpHeader;
use crate::sse::{
    DEFAULT_MAX_SSE_EVENT_BYTES, SseConnectionState, SseReconnectConfig, SseStreamError,
};

/// Cooperative, thread-safe close/abort handle for a [`super::ReconnectingSseStream`].
///
/// Calling [`Self::close`] interrupts any blocking socket read or reconnect backoff sleep
/// promptly. Cloning the handle shares the same underlying cancellation signal.
#[derive(Debug, Clone)]
pub struct SseCloseHandle {
    cancel: Arc<AtomicBool>,
}

impl Default for SseCloseHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl SseCloseHandle {
    /// Creates a fresh open close handle.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Wraps an existing shared `Arc<AtomicBool>` cancellation flag.
    #[must_use]
    pub fn from_cancel_flag(cancel: Arc<AtomicBool>) -> Self {
        Self { cancel }
    }

    /// Signals the associated SSE stream to close and abort any in-flight I/O or retry sleep.
    #[inline]
    pub fn close(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    /// Returns `true` once [`Self::close`] has been called.
    #[must_use]
    #[inline]
    pub fn is_closed(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// Returns a clone of the underlying `Arc<AtomicBool>` cancellation flag.
    #[must_use]
    #[inline]
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }
}

/// Callback invoked whenever an [`SseStreamError`] is observed by [`super::ReconnectingSseStream`].
pub type SseErrorHandler = Box<dyn FnMut(&SseStreamError) + Send>;

/// Configuration and observer callbacks for [`super::ReconnectingSseStream`].
pub struct SseStreamOptions {
    /// Automatic reconnection and exponential backoff policy.
    pub reconnect: SseReconnectConfig,
    /// Maximum buffered bytes for a single SSE event/line (default: [`DEFAULT_MAX_SSE_EVENT_BYTES`]).
    pub max_event_bytes: usize,
    /// Optional initial `Last-Event-ID` sent on the first request.
    pub last_event_id: Option<String>,
    /// Additional custom request headers (e.g. `Cookie`, `Authorization`) merged onto each request.
    pub headers: Vec<HttpHeader>,
    /// Optional callback invoked on every [`SseConnectionState`] transition.
    pub on_state_change: Option<Box<dyn FnMut(SseConnectionState) + Send>>,
    /// Optional callback invoked whenever an [`SseStreamError`] is observed (both transient errors
    /// prior to backoff and terminal errors).
    pub on_error: Option<SseErrorHandler>,
}

impl Default for SseStreamOptions {
    fn default() -> Self {
        Self {
            reconnect: SseReconnectConfig::default(),
            max_event_bytes: DEFAULT_MAX_SSE_EVENT_BYTES,
            last_event_id: None,
            headers: Vec::new(),
            on_state_change: None,
            on_error: None,
        }
    }
}

impl SseStreamOptions {
    /// Creates default [`SseStreamOptions`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the [`SseReconnectConfig`] policy.
    #[must_use]
    pub fn with_reconnect(mut self, reconnect: SseReconnectConfig) -> Self {
        self.reconnect = reconnect;
        self
    }

    /// Sets the maximum buffered bytes per SSE event/line.
    #[must_use]
    pub fn with_max_event_bytes(mut self, max_event_bytes: usize) -> Self {
        self.max_event_bytes = max_event_bytes.max(1);
        self
    }

    /// Pre-seeds an initial `Last-Event-ID` header value for the first connection attempt.
    #[must_use]
    pub fn with_last_event_id(mut self, last_event_id: impl Into<String>) -> Self {
        self.last_event_id = Some(last_event_id.into());
        self
    }

    /// Appends a custom request header (e.g. `Authorization`, `Cookie`, `X-Client`).
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push(HttpHeader::new(name, value));
        self
    }

    /// Appends multiple custom request headers.
    #[must_use]
    pub fn with_headers(mut self, headers: impl IntoIterator<Item = HttpHeader>) -> Self {
        self.headers.extend(headers);
        self
    }

    /// Convenience helper attaching an `Authorization` header (e.g. `"Bearer <token>"`).
    #[must_use]
    pub fn with_authorization(self, value: impl Into<String>) -> Self {
        self.with_header("Authorization", value)
    }

    /// Convenience helper attaching a `Cookie` header.
    #[must_use]
    pub fn with_cookie(self, value: impl Into<String>) -> Self {
        self.with_header("Cookie", value)
    }

    /// Installs a state-change observer callback invoked on every [`SseConnectionState`] change.
    #[must_use]
    pub fn on_state_change(
        mut self,
        cb: impl FnMut(SseConnectionState) + Send + 'static,
    ) -> Self {
        self.on_state_change = Some(Box::new(cb));
        self
    }

    /// Installs an error observer callback invoked on transient and terminal [`SseStreamError`]s.
    #[must_use]
    pub fn on_error(mut self, cb: impl FnMut(&SseStreamError) + Send + 'static) -> Self {
        self.on_error = Some(Box::new(cb));
        self
    }
}
