//! [`SseStream`] and [`ReconnectingSseStream`] adapters over [`crate::sse::SseParser`].

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::framing::downcast_http_io_err;
use crate::spec::{HttpHeader, HttpRequest};
use crate::sse::{
    DEFAULT_MAX_SSE_EVENT_BYTES, MAX_SSE_RETRY_DELAY_MS, SseConnectionState, SseEvent, SseParser,
    SseReconnectConfig, SseStreamError, is_event_stream_content_type,
};

use super::options::{SseCloseHandle, SseStreamOptions};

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

    /// Reads and parses the next [`SseEvent`], mapping errors into [`SseStreamError`].
    pub fn next_sse_event(&mut self) -> Result<Option<SseEvent>, SseStreamError> {
        self.next_event()
            .map_err(|err| SseStreamError::from_http_error(&err))
    }
}

/// Reconnecting EventSource client built over [`crate::HttpClient::open_response_stream_cancellable`]
/// that automatically sends `Accept: text/event-stream`, `Cache-Control: no-cache`, custom
/// headers (`Cookie`, `Authorization`, etc.), and `Last-Event-ID` on reconnect, honoring WHATWG
/// EventSource §9.2 termination rules, `401`/`403` non-retryable auth errors, exponential
/// backoff on transient failures (`503`/EOF/I/O), and [`SseConnectionState`] observation.
pub struct ReconnectingSseStream<'a> {
    client: &'a crate::HttpClient,
    base_request: HttpRequest,
    extra_headers: Vec<HttpHeader>,
    reconnect: SseReconnectConfig,
    cancel: Arc<AtomicBool>,
    parser: SseParser,
    current: Option<crate::streaming::HttpResponseStream>,
    state: SseConnectionState,
    last_error: Option<SseStreamError>,
    closed: bool,
    reconnect_count: u32,
    backoff_attempt: u32,
    on_state_change: Option<Box<dyn FnMut(SseConnectionState) + Send>>,
    on_error: Option<super::options::SseErrorHandler>,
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
        let options = SseStreamOptions {
            reconnect,
            max_event_bytes: max_event_bytes.max(1),
            ..SseStreamOptions::default()
        };
        Self::connect_with_options(client, base_request, options, cancel)
    }

    /// Connects a new [`ReconnectingSseStream`] with full [`SseStreamOptions`] (custom headers,
    /// initial `Last-Event-ID`, state/error observers, and reconnect policy).
    pub fn connect_with_options(
        client: &'a crate::HttpClient,
        base_request: HttpRequest,
        options: SseStreamOptions,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self, HttpError> {
        let parser = match options.last_event_id {
            Some(id) => SseParser::with_last_event_id_and_cap(id, options.max_event_bytes),
            None => SseParser::with_max_event_bytes(options.max_event_bytes),
        };
        let mut this = Self {
            client,
            base_request,
            extra_headers: options.headers,
            reconnect: options.reconnect,
            cancel,
            parser,
            current: None,
            state: SseConnectionState::Closed,
            last_error: None,
            closed: false,
            reconnect_count: 0,
            backoff_attempt: 0,
            on_state_change: options.on_state_change,
            on_error: options.on_error,
            scratch: [0u8; 4096],
        };
        this.transition_state(SseConnectionState::Connecting);
        this.open_with_retry()?;
        Ok(this)
    }

    /// Convenience constructor connecting to `url` with [`SseStreamOptions`], returning both the
    /// live [`ReconnectingSseStream`] and a cooperative [`SseCloseHandle`].
    pub fn connect_url(
        client: &'a crate::HttpClient,
        url: impl Into<String>,
        options: SseStreamOptions,
    ) -> Result<(Self, SseCloseHandle), HttpError> {
        let handle = SseCloseHandle::new();
        let stream = Self::connect_with_options(
            client,
            HttpRequest::get(url),
            options,
            handle.cancel_flag(),
        )?;
        Ok((stream, handle))
    }

    /// Returns the current [`SseConnectionState`].
    #[must_use]
    #[inline]
    pub const fn state(&self) -> SseConnectionState {
        self.state
    }

    /// Returns the most recent [`SseStreamError`] recorded by this stream, if any.
    #[must_use]
    #[inline]
    pub fn last_error(&self) -> Option<&SseStreamError> {
        self.last_error.as_ref()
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

    /// Returns a cloneable, thread-safe [`SseCloseHandle`] bound to this stream.
    #[must_use]
    pub fn close_handle(&self) -> SseCloseHandle {
        SseCloseHandle::from_cancel_flag(Arc::clone(&self.cancel))
    }

    /// Closes this stream cooperatively, aborting any active socket and marking state `Closed`.
    pub fn close(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.closed = true;
        self.current = None;
        self.transition_state(SseConnectionState::Closed);
    }

    fn transition_state(&mut self, next: SseConnectionState) {
        if self.state == next {
            return;
        }
        self.state = next;
        if let Some(cb) = self.on_state_change.as_mut() {
            cb(next);
        }
    }

    fn record_error(&mut self, err: SseStreamError) {
        if let Some(cb) = self.on_error.as_mut() {
            cb(&err);
        }
        self.last_error = Some(err);
    }

    fn build_request(&self) -> HttpRequest {
        let mut req = self.base_request.clone();
        for extra in &self.extra_headers {
            if let Some(existing) = req
                .headers
                .iter_mut()
                .find(|h| h.name.eq_ignore_ascii_case(&extra.name))
            {
                existing.value.clone_from(&extra.value);
            } else {
                req.headers.push(extra.clone());
            }
        }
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
        req
    }

    fn schedule_reconnect(&mut self) -> Result<bool, HttpError> {
        if self.cancel.load(Ordering::Acquire) {
            self.closed = true;
            self.transition_state(SseConnectionState::Closed);
            return Err(HttpError::Cancelled);
        }
        if !self.reconnect.enabled || self.reconnect_count >= self.reconnect.max_reconnects {
            self.closed = true;
            self.transition_state(SseConnectionState::Closed);
            return Ok(false);
        }
        self.reconnect_count += 1;
        self.backoff_attempt = self.backoff_attempt.saturating_add(1);
        let delay_ms = self
            .reconnect
            .delay_ms_for_attempt(self.backoff_attempt, self.parser.retry_ms());
        self.transition_state(SseConnectionState::Reconnecting {
            attempt: self.backoff_attempt,
            delay_ms,
        });
        if !sleep_cancellable(delay_ms, &self.cancel) {
            self.closed = true;
            self.transition_state(SseConnectionState::Closed);
            return Err(HttpError::Cancelled);
        }
        Ok(true)
    }

    fn open_with_retry(&mut self) -> Result<(), HttpError> {
        loop {
            match self.open_once() {
                Ok(()) => return Ok(()),
                Err((err, retryable)) => {
                    if !retryable {
                        self.closed = true;
                        self.current = None;
                        self.transition_state(SseConnectionState::Closed);
                        return Err(err);
                    }
                    if !self.schedule_reconnect()? {
                        return Err(err);
                    }
                }
            }
        }
    }

    /// Attempts a single HTTP SSE handshake. On failure, returns `(HttpError, is_retryable)`.
    fn open_once(&mut self) -> Result<(), (HttpError, bool)> {
        let req = self.build_request();
        let stream = match self
            .client
            .open_response_stream_cancellable(&req, Arc::clone(&self.cancel))
        {
            Ok(stream) => stream,
            Err(HttpError::Cancelled) => return Err((HttpError::Cancelled, false)),
            Err(err) => {
                let retryable = is_retryable_http_error(&err);
                self.record_error(SseStreamError::from_http_error(&err));
                return Err((err, retryable));
            }
        };

        let status = stream.head().status;
        if status == 204 {
            self.closed = true;
            self.current = None;
            self.transition_state(SseConnectionState::Closed);
            return Ok(());
        }
        if status != 200 {
            let sse_err = SseStreamError::from_http_status(status);
            let retryable = sse_err.is_retryable();
            self.record_error(sse_err);
            return Err((HttpError::HttpStatus(status), retryable));
        }

        let is_event_stream = stream
            .head()
            .header("content-type")
            .is_some_and(is_event_stream_content_type);
        if !is_event_stream {
            let msg = "SSE response missing Content-Type: text/event-stream".to_owned();
            self.record_error(SseStreamError::Transport(msg.clone()));
            return Err((HttpError::MalformedResponse(msg), false));
        }

        self.parser.reset_for_reconnect();
        self.backoff_attempt = 0;
        self.current = Some(stream);
        self.transition_state(SseConnectionState::Connected);
        Ok(())
    }

    /// Reads the next [`SseEvent`], reconnecting with `Last-Event-ID` and exponential backoff if
    /// the server closes the stream or encounters a transient error while attempts remain.
    pub fn next_event(&mut self) -> Result<Option<SseEvent>, HttpError> {
        loop {
            if let Some(ev) = self.parser.next_event() {
                return Ok(Some(ev));
            }
            if self.cancel.load(Ordering::Acquire) {
                self.closed = true;
                self.current = None;
                self.transition_state(SseConnectionState::Closed);
                return Err(HttpError::Cancelled);
            }
            if self.closed {
                return Ok(None);
            }
            let Some(stream) = self.current.as_mut() else {
                self.closed = true;
                self.transition_state(SseConnectionState::Closed);
                return Ok(None);
            };
            match stream.read_chunk(&mut self.scratch) {
                Ok(0) => {
                    self.parser.finish();
                    if let Some(ev) = self.parser.next_event() {
                        return Ok(Some(ev));
                    }
                    self.current = None;
                    if !self.schedule_reconnect()? {
                        return Ok(None);
                    }
                    self.open_with_retry()?;
                }
                Ok(n) => {
                    if let Err(err) = self.parser.try_push_bytes(&self.scratch[..n]) {
                        self.record_error(SseStreamError::from_http_error(&err));
                        self.closed = true;
                        self.current = None;
                        self.transition_state(SseConnectionState::Closed);
                        return Err(err);
                    }
                }
                Err(HttpError::Cancelled) => {
                    self.closed = true;
                    self.current = None;
                    self.transition_state(SseConnectionState::Closed);
                    return Err(HttpError::Cancelled);
                }
                Err(err) => {
                    self.current = None;
                    let retryable = is_retryable_http_error(&err);
                    self.record_error(SseStreamError::from_http_error(&err));
                    if !retryable || !self.schedule_reconnect()? {
                        self.closed = true;
                        self.transition_state(SseConnectionState::Closed);
                        return Err(err);
                    }
                    self.open_with_retry()?;
                }
            }
        }
    }

    /// Reads the next [`SseEvent`], returning [`SseStreamError`] directly so native applications
    /// handle `Unauthorized`, `Forbidden`, `HttpStatus`, `Transport`, and `FrameTooLarge` with
    /// the exact same error taxonomy as browser applications.
    pub fn next_sse_event(&mut self) -> Result<Option<SseEvent>, SseStreamError> {
        self.next_event()
            .map_err(|err| SseStreamError::from_http_error(&err))
    }
}

fn is_retryable_http_error(err: &HttpError) -> bool {
    match err {
        HttpError::Io(_)
        | HttpError::Timeout(_)
        | HttpError::Unavailable(_)
        | HttpError::MalformedResponse(_) => true,
        HttpError::HttpStatus(code) => crate::sse::is_retryable_sse_status(*code),
        HttpError::InvalidUrl(_)
        | HttpError::InvalidHeader(_)
        | HttpError::InvalidRequest(_)
        | HttpError::SsrfBlocked { .. }
        | HttpError::SchemeBlocked(_)
        | HttpError::UnsupportedHttps
        | HttpError::TooManyRedirects { .. }
        | HttpError::ResponseTooLarge { .. }
        | HttpError::Decompression(_)
        | HttpError::CertificatePinMismatch { .. }
        | HttpError::Cancelled => false,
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
