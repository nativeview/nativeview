//! [`SseStream`] and [`ReconnectingSseStream`] adapters over [`super::SseParser`].

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::framing::downcast_http_io_err;
use crate::spec::{HttpHeader, HttpRequest};

use super::{DEFAULT_MAX_SSE_EVENT_BYTES, SseEvent, SseParser};

/// Maximum retry delay clamped during `sleep_cancellable` (`24 hours`).
const MAX_SSE_RETRY_DELAY_MS: u64 = 24 * 60 * 60 * 1_000;

/// Configuration for [`ReconnectingSseStream`] automatic `Last-Event-ID` reconnection.
#[derive(Debug, Clone)]
pub struct SseReconnectConfig {
    /// Whether to reconnect automatically when the underlying stream ends cleanly or errors.
    pub enabled: bool,
    /// Maximum number of reconnect attempts (`0` = never reconnect).
    pub max_reconnects: u32,
    /// Default delay between reconnects when the server has not sent a `retry:` field.
    pub default_retry_ms: u64,
}

impl Default for SseReconnectConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_reconnects: 5,
            default_retry_ms: 1_000,
        }
    }
}

/// Streaming Server-Sent Events (`EventSource`) reader over any [`Read`] source.
pub struct SseStream<R: Read> {
    reader: R,
    parser: SseParser,
    eof: bool,
    scratch: [u8; 4096],
}

impl<R: Read> SseStream<R> {
    /// Wraps any `Read` byte stream in an [`SseStream`] using [`DEFAULT_MAX_SSE_EVENT_BYTES`].
    #[must_use]
    pub fn new(reader: R) -> Self {
        Self::with_max_event_bytes(reader, DEFAULT_MAX_SSE_EVENT_BYTES)
    }

    /// Wraps any `Read` byte stream in an [`SseStream`] with an explicit `max_event_bytes` cap.
    #[must_use]
    pub fn with_max_event_bytes(reader: R, max_event_bytes: usize) -> Self {
        Self {
            reader,
            parser: SseParser::with_max_event_bytes(max_event_bytes),
            eof: false,
            scratch: [0u8; 4096],
        }
    }

    /// Returns the latest observed `Last-Event-ID`.
    #[must_use]
    pub fn last_event_id(&self) -> &str {
        self.parser.last_event_id()
    }

    /// Returns the latest server-provided `retry:` delay in milliseconds.
    #[must_use]
    pub const fn retry_ms(&self) -> Option<u64> {
        self.parser.retry_ms()
    }

    /// Reads and parses the next [`SseEvent`], returning `Ok(None)` cleanly on EOF.
    pub fn next_event(&mut self) -> Result<Option<SseEvent>, HttpError> {
        loop {
            if let Some(ev) = self.parser.next_event() {
                return Ok(Some(ev));
            }
            if self.eof {
                return Ok(None);
            }
            let n = self.reader.read(&mut self.scratch).map_err(|e| {
                downcast_http_io_err(&e).unwrap_or_else(|| HttpError::Io(e.to_string()))
            })?;
            if n == 0 {
                self.eof = true;
                self.parser.finish();
            } else {
                self.parser.try_push_bytes(&self.scratch[..n])?;
            }
        }
    }
}

/// Reconnecting EventSource client built over [`crate::HttpClient::open_response_stream_cancellable`]
/// that automatically sends `Accept: text/event-stream`, `Cache-Control: no-cache`, and
/// `Last-Event-ID` on reconnect, honoring WHATWG EventSource §9.2 termination rules.
pub struct ReconnectingSseStream<'a> {
    client: &'a crate::HttpClient,
    base_request: HttpRequest,
    reconnect: SseReconnectConfig,
    cancel: Arc<AtomicBool>,
    parser: SseParser,
    current: Option<crate::streaming::HttpResponseStream>,
    closed: bool,
    reconnect_count: u32,
    scratch: [u8; 4096],
}

impl<'a> ReconnectingSseStream<'a> {
    /// Connects a new [`ReconnectingSseStream`] against `client` with a shared `cancel` flag.
    pub fn connect(
        client: &'a crate::HttpClient,
        base_request: HttpRequest,
        reconnect: SseReconnectConfig,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self, HttpError> {
        Self::connect_with_max_event_bytes(
            client,
            base_request,
            reconnect,
            cancel,
            DEFAULT_MAX_SSE_EVENT_BYTES,
        )
    }

    /// Connects a new [`ReconnectingSseStream`] with an explicit `max_event_bytes` cap.
    pub fn connect_with_max_event_bytes(
        client: &'a crate::HttpClient,
        base_request: HttpRequest,
        reconnect: SseReconnectConfig,
        cancel: Arc<AtomicBool>,
        max_event_bytes: usize,
    ) -> Result<Self, HttpError> {
        let mut this = Self {
            client,
            base_request,
            reconnect,
            cancel,
            parser: SseParser::with_max_event_bytes(max_event_bytes),
            current: None,
            closed: false,
            reconnect_count: 0,
            scratch: [0u8; 4096],
        };
        this.open_next()?;
        Ok(this)
    }

    /// Returns the latest `Last-Event-ID` tracked across reconnects.
    #[must_use]
    pub fn last_event_id(&self) -> &str {
        self.parser.last_event_id()
    }

    /// Returns the latest server-provided `retry:` delay in milliseconds.
    #[must_use]
    pub const fn retry_ms(&self) -> Option<u64> {
        self.parser.retry_ms()
    }

    fn open_next(&mut self) -> Result<(), HttpError> {
        let mut req = self.base_request.clone();
        if !req
            .headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("accept"))
        {
            req.headers.push(HttpHeader {
                name: "Accept".to_owned(),
                value: "text/event-stream".to_owned(),
            });
        }
        if !req
            .headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("cache-control"))
        {
            req.headers.push(HttpHeader {
                name: "Cache-Control".to_owned(),
                value: "no-cache".to_owned(),
            });
        }
        req.headers
            .retain(|h| !h.name.eq_ignore_ascii_case("last-event-id"));
        if !self.parser.last_event_id().is_empty() {
            req.headers.push(HttpHeader {
                name: "Last-Event-ID".to_owned(),
                value: self.parser.last_event_id().to_owned(),
            });
        }
        let stream = self
            .client
            .open_response_stream_cancellable(&req, Arc::clone(&self.cancel))?;

        // WHATWG EventSource §9.2:
        // - HTTP 204 terminates cleanly without reconnecting.
        // - Any non-200 status or non-`text/event-stream` Content-Type fails permanently.
        let status = stream.head().status;
        if status == 204 {
            self.closed = true;
            self.current = None;
            return Ok(());
        }
        if status != 200 {
            self.closed = true;
            self.current = None;
            return Err(HttpError::MalformedResponse(format!(
                "SSE endpoint returned non-200 status {status}"
            )));
        }
        let is_event_stream = stream
            .head()
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("content-type"))
            .and_then(|h| h.value.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/event-stream"));
        if !is_event_stream {
            self.closed = true;
            self.current = None;
            return Err(HttpError::MalformedResponse(
                "SSE response missing Content-Type: text/event-stream".into(),
            ));
        }

        let saved_id = self.parser.last_event_id().to_owned();
        let saved_retry = self.parser.retry_ms();
        let cap = self.parser.max_event_bytes();
        self.parser = SseParser::with_last_event_id_and_cap(saved_id, cap);
        self.parser.set_retry_ms(saved_retry);
        self.current = Some(stream);
        Ok(())
    }

    /// Reads the next [`SseEvent`], reconnecting with `Last-Event-ID` if the server closes the
    /// stream and reconnect attempts remain.
    pub fn next_event(&mut self) -> Result<Option<SseEvent>, HttpError> {
        loop {
            if let Some(ev) = self.parser.next_event() {
                return Ok(Some(ev));
            }
            if self.cancel.load(Ordering::Acquire) {
                return Err(HttpError::Cancelled);
            }
            if self.closed {
                return Ok(None);
            }
            let Some(stream) = self.current.as_mut() else {
                return Ok(None);
            };
            match stream.read_chunk(&mut self.scratch) {
                Ok(0) => {
                    self.parser.finish();
                    if let Some(ev) = self.parser.next_event() {
                        return Ok(Some(ev));
                    }
                    self.current = None;
                    if !self.reconnect.enabled
                        || self.reconnect_count >= self.reconnect.max_reconnects
                    {
                        self.closed = true;
                        return Ok(None);
                    }
                    self.reconnect_count += 1;
                    let delay_ms = self
                        .parser
                        .retry_ms()
                        .unwrap_or(self.reconnect.default_retry_ms);
                    if !sleep_cancellable(delay_ms, &self.cancel) {
                        return Err(HttpError::Cancelled);
                    }
                    self.open_next()?;
                }
                Ok(n) => {
                    self.parser.try_push_bytes(&self.scratch[..n])?;
                }
                Err(HttpError::Cancelled) => return Err(HttpError::Cancelled),
                Err(err) => {
                    self.current = None;
                    if !self.reconnect.enabled
                        || self.reconnect_count >= self.reconnect.max_reconnects
                    {
                        self.closed = true;
                        return Err(err);
                    }
                    self.reconnect_count += 1;
                    let delay_ms = self
                        .parser
                        .retry_ms()
                        .unwrap_or(self.reconnect.default_retry_ms);
                    if !sleep_cancellable(delay_ms, &self.cancel) {
                        return Err(HttpError::Cancelled);
                    }
                    self.open_next()?;
                }
            }
        }
    }
}

fn sleep_cancellable(delay_ms: u64, cancel: &AtomicBool) -> bool {
    if delay_ms == 0 {
        return !cancel.load(Ordering::Acquire);
    }
    let clamped = Duration::from_millis(delay_ms.min(MAX_SSE_RETRY_DELAY_MS));
    let Some(end) = Instant::now().checked_add(clamped) else {
        return !cancel.load(Ordering::Acquire);
    };
    while Instant::now() < end {
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        let rem = end.saturating_duration_since(Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(10)));
    }
    !cancel.load(Ordering::Acquire)
}
