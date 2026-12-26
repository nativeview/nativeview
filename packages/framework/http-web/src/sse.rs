//! Portable Server-Sent Events (`text/event-stream`) configuration and callbacks for
//! `nativeview-http-web`, re-exporting the shared sans-I/O SSE core from [`nativeview_http::sse`].
//!
//! [`SseConfig`] and [`SseCallbacks`] compile and test on both native and `wasm32` targets
//! (including `--no-default-features` non-browser WASM guests). On browser `wasm32` targets with
//! the `web-dom` feature enabled, `WebSseClient`, `SseHandle`, and `connect_sse` provide a
//! zero-`web-sys` streaming SSE client backed by `globalThis.fetch`, `AbortController`, and
//! `ReadableStream`.

use nativeview_http::{validate_header_name, validate_header_value};
use nativeview_rpc::{validate_bearer_token, TransportError};

use crate::config::CredentialsMode;

pub use nativeview_http::sse::{
    is_event_stream_content_type, is_retryable_sse_status, SseConnectionState, SseEvent, SseParser,
    SseReconnectConfig, SseStreamError, DEFAULT_MAX_SSE_EVENT_BYTES, MAX_SSE_RETRY_DELAY_MS,
};

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub use crate::js_sse::{connect_sse, SseHandle, WebSseClient};

/// Portable configuration for browser `WebSseClient` / `connect_sse` streams.
///
/// Compiles and tests on both native hosts and `wasm32`.
///
/// # Examples
///
/// ```rust
/// use nativeview_http_web::{CredentialsMode, SseConfig, SseReconnectConfig};
///
/// let cfg = SseConfig::new("/api/events")
///     .with_credentials(CredentialsMode::Include)
///     .with_last_event_id("evt-42")
///     .with_reconnect(SseReconnectConfig::default().with_max_reconnects(10));
///
/// assert_eq!(cfg.url, "/api/events");
/// assert_eq!(cfg.credentials, CredentialsMode::Include);
/// assert_eq!(cfg.last_event_id.as_deref(), Some("evt-42"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseConfig {
    /// Target SSE endpoint URL (relative same-origin path or absolute `http(s)://` URL).
    pub url: String,
    /// Browser Fetch `credentials` policy (default: [`CredentialsMode::SameOrigin`]).
    pub credentials: CredentialsMode,
    /// Optional custom request headers (`(name, value)` pairs, e.g. `Authorization`).
    pub headers: Vec<(String, String)>,
    /// Automatic reconnection and exponential backoff policy.
    pub reconnect: SseReconnectConfig,
    /// Optional initial `Last-Event-ID` sent on the first request.
    pub last_event_id: Option<String>,
    /// Maximum buffered bytes for a single SSE event/line
    /// (default: [`DEFAULT_MAX_SSE_EVENT_BYTES`]).
    pub max_event_bytes: usize,
}

impl SseConfig {
    /// Creates a new [`SseConfig`] targeting `url` with `SameOrigin` credentials, default
    /// exponential backoff reconnects, and [`DEFAULT_MAX_SSE_EVENT_BYTES`].
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            credentials: CredentialsMode::SameOrigin,
            headers: Vec::new(),
            reconnect: SseReconnectConfig::default(),
            last_event_id: None,
            max_event_bytes: DEFAULT_MAX_SSE_EVENT_BYTES,
        }
    }

    /// Sets the browser Fetch `credentials` policy.
    #[must_use]
    #[inline]
    pub const fn with_credentials(mut self, credentials: CredentialsMode) -> Self {
        self.credentials = credentials;
        self
    }

    /// Appends a custom request header `(name, value)`.
    ///
    /// Headers are validated against CR/LF/NUL injection before opening the connection (see
    /// [`Self::validate`] or [`Self::try_with_header`]).
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Validates and appends a custom request header `(name, value)`.
    pub fn try_with_header(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Result<Self, SseStreamError> {
        let name = name.into();
        let value = value.into();
        validate_header_name(&name).map_err(|e| SseStreamError::Transport(e.to_string()))?;
        validate_header_value(&value).map_err(|e| SseStreamError::Transport(e.to_string()))?;
        self.headers.push((name, value));
        Ok(self)
    }

    /// Appends multiple custom request headers.
    #[must_use]
    pub fn with_headers(
        mut self,
        headers: impl IntoIterator<Item = (String, String)>,
    ) -> Self {
        self.headers.extend(headers);
        self
    }

    /// Attaches a validated `Authorization: Bearer <token>` header and sets `credentials` to
    /// [`CredentialsMode::Omit`] (matching [`crate::FetchConfig::with_bearer_token`]).
    pub fn with_bearer_token(mut self, token: &str) -> Result<Self, TransportError> {
        validate_bearer_token(token)?;
        let mut hdr = String::with_capacity(7 + token.len());
        hdr.push_str("Bearer ");
        hdr.push_str(token);
        self.headers
            .retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
        self.headers.push(("Authorization".to_owned(), hdr));
        self.credentials = CredentialsMode::Omit;
        Ok(self)
    }

    /// Sets the [`SseReconnectConfig`] automatic reconnection and exponential backoff policy.
    #[must_use]
    #[inline]
    pub const fn with_reconnect(mut self, reconnect: SseReconnectConfig) -> Self {
        self.reconnect = reconnect;
        self
    }

    /// Sets an initial `Last-Event-ID` to resume from on the first request.
    #[must_use]
    pub fn with_last_event_id(mut self, id: impl Into<String>) -> Self {
        self.last_event_id = Some(id.into());
        self
    }

    /// Sets the maximum buffered bytes for a single SSE event/line (clamped to `>= 1`).
    #[must_use]
    #[inline]
    pub fn with_max_event_bytes(mut self, max_event_bytes: usize) -> Self {
        self.max_event_bytes = max_event_bytes.max(1);
        self
    }

    /// Validates the URL, custom headers, and optional `last_event_id` against control-character
    /// injection before initiating a connection.
    pub fn validate(&self) -> Result<(), SseStreamError> {
        if self.url.trim().is_empty() {
            return Err(SseStreamError::Transport(
                "SSE URL must not be empty".to_owned(),
            ));
        }
        if self.url.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err(SseStreamError::Transport(
                "SSE URL contains illegal control characters".to_owned(),
            ));
        }
        for (name, value) in &self.headers {
            validate_header_name(name).map_err(|e| SseStreamError::Transport(e.to_string()))?;
            validate_header_value(value).map_err(|e| SseStreamError::Transport(e.to_string()))?;
        }
        if let Some(ref id) = self.last_event_id {
            validate_header_value(id).map_err(|e| SseStreamError::Transport(e.to_string()))?;
        }
        Ok(())
    }

    /// Builds the final HTTP request header list for an SSE connection attempt:
    /// merges custom headers, ensures `Accept: text/event-stream` and `Cache-Control: no-cache`,
    /// and sets `Last-Event-ID` when `active_last_event_id` is non-empty.
    #[must_use]
    pub fn build_request_headers(&self, active_last_event_id: Option<&str>) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::with_capacity(self.headers.len() + 3);
        for (name, value) in &self.headers {
            if let Some(existing) = out
                .iter_mut()
                .find(|(existing_name, _)| existing_name.eq_ignore_ascii_case(name))
            {
                existing.1.clone_from(value);
            } else {
                out.push((name.clone(), value.clone()));
            }
        }
        if !out
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("accept"))
        {
            out.push(("Accept".to_owned(), "text/event-stream".to_owned()));
        }
        if !out
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("cache-control"))
        {
            out.push(("Cache-Control".to_owned(), "no-cache".to_owned()));
        }
        out.retain(|(name, _)| !name.eq_ignore_ascii_case("last-event-id"));
        if let Some(id) = active_last_event_id
            && !id.is_empty()
        {
            out.push(("Last-Event-ID".to_owned(), id.to_owned()));
        }
        out
    }
}

/// Callback bundle driving a browser SSE stream opened via `WebSseClient` or `connect_sse`.
pub struct SseCallbacks {
    /// Invoked for each parsed [`SseEvent`].
    pub on_event: Box<dyn FnMut(SseEvent)>,
    /// Optional callback invoked on every [`SseConnectionState`] transition.
    pub on_state_change: Option<Box<dyn FnMut(SseConnectionState)>>,
    /// Optional callback invoked on transient or terminal [`SseStreamError`]s.
    pub on_error: Option<Box<dyn FnMut(SseStreamError)>>,
}

impl SseCallbacks {
    /// Creates a new [`SseCallbacks`] bundle with the required `on_event` handler.
    #[must_use]
    pub fn new(on_event: impl FnMut(SseEvent) + 'static) -> Self {
        Self {
            on_event: Box::new(on_event),
            on_state_change: None,
            on_error: None,
        }
    }

    /// Installs a state-change observer invoked on every [`SseConnectionState`] transition.
    #[must_use]
    pub fn on_state_change(mut self, cb: impl FnMut(SseConnectionState) + 'static) -> Self {
        self.on_state_change = Some(Box::new(cb));
        self
    }

    /// Installs an error observer invoked on transient and terminal [`SseStreamError`]s.
    #[must_use]
    pub fn on_error(mut self, cb: impl FnMut(SseStreamError) + 'static) -> Self {
        self.on_error = Some(Box::new(cb));
        self
    }
}
