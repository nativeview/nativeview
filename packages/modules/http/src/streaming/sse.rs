//! Pure-Rust WHATWG EventSource (`text/event-stream` / SSE) incremental parser and reconnecting
//! stream adapter built on top of `nativeview-http` streaming.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::error::HttpError;
use crate::spec::{HttpHeader, HttpRequest};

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

/// Incremental WHATWG EventSource parser handling arbitrary chunk boundaries, UTF-8 BOM,
/// split multi-byte UTF-8 sequences, CR/LF/CRLF endings, comments, multi-line `data:`,
/// `event:`, `id:`, and `retry:`.
#[derive(Debug, Clone)]
pub struct SseParser {
    started: bool,
    pending_cr: bool,
    utf8_tail: Vec<u8>,
    line_buf: String,
    data_buf: String,
    has_data: bool,
    event_type: String,
    last_event_id: String,
    retry_ms: Option<u64>,
    pending_events: VecDeque<SseEvent>,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    /// Creates a fresh [`SseParser`] with empty `last_event_id`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            started: false,
            pending_cr: false,
            utf8_tail: Vec::new(),
            line_buf: String::new(),
            data_buf: String::new(),
            has_data: false,
            event_type: String::new(),
            last_event_id: String::new(),
            retry_ms: None,
            pending_events: VecDeque::new(),
        }
    }

    /// Creates a parser pre-seeded with `last_event_id` (used across reconnects).
    #[must_use]
    pub fn with_last_event_id(last_event_id: impl Into<String>) -> Self {
        let mut p = Self::new();
        p.last_event_id = last_event_id.into();
        p
    }

    /// Returns the most recent `id:` value observed (persisted across events & reconnects).
    #[must_use]
    pub fn last_event_id(&self) -> &str {
        &self.last_event_id
    }

    /// Returns the latest server-provided `retry:` delay in milliseconds, if any.
    #[must_use]
    pub const fn retry_ms(&self) -> Option<u64> {
        self.retry_ms
    }

    /// Feeds an arbitrary chunk of raw UTF-8 bytes into the parser.
    pub fn push_bytes(&mut self, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let mut slice = chunk;
        let combined: Vec<u8>;
        if !self.utf8_tail.is_empty() {
            combined = [self.utf8_tail.as_slice(), chunk].concat();
            self.utf8_tail.clear();
            slice = &combined;
        }

        // Strip a single UTF-8 BOM at byte 0 of the stream (handling split BOM across chunks).
        if !self.started {
            if slice.len() < 3
                && ((slice.len() == 1 && slice[0] == 0xEF)
                    || (slice.len() == 2 && slice == [0xEF, 0xBB]))
            {
                self.utf8_tail.extend_from_slice(slice);
                return;
            }
            self.started = true;
            if slice.starts_with(&[0xEF, 0xBB, 0xBF]) {
                slice = &slice[3..];
            }
        }

        let mut pos = 0usize;
        while pos < slice.len() {
            match core::str::from_utf8(&slice[pos..]) {
                Ok(valid) => {
                    self.push_str(valid);
                    break;
                }
                Err(err) => {
                    let valid_len = err.valid_up_to();
                    if valid_len > 0 {
                        // SAFETY: `valid_up_to()` guarantees valid UTF-8 prefix.
                        let valid = unsafe { core::str::from_utf8_unchecked(&slice[pos..pos + valid_len]) };
                        self.push_str(valid);
                        pos += valid_len;
                    }
                    match err.error_len() {
                        None => {
                            // Incomplete multi-byte UTF-8 sequence at chunk end; retain for next chunk.
                            self.utf8_tail.extend_from_slice(&slice[pos..]);
                            break;
                        }
                        Some(invalid_len) => {
                            self.push_str("\u{FFFD}");
                            pos += invalid_len;
                        }
                    }
                }
            }
        }
    }

    /// Flushes any incomplete UTF-8 tail at stream EOF (does NOT dispatch an unterminated event
    /// without a blank line, matching WHATWG EventSource §9.2.6).
    pub fn finish(&mut self) {
        if !self.utf8_tail.is_empty() {
            let tail = std::mem::take(&mut self.utf8_tail);
            if !self.started {
                self.started = true;
                if tail == [0xEF, 0xBB, 0xBF] {
                    return;
                }
            }
            let decoded = String::from_utf8_lossy(&tail).into_owned();
            self.push_str(&decoded);
        }
        if self.pending_cr {
            self.pending_cr = false;
            self.process_line();
        }
    }

    /// Pops the next dispatched [`SseEvent`], if available.
    pub fn next_event(&mut self) -> Option<SseEvent> {
        self.pending_events.pop_front()
    }

    fn push_str(&mut self, text: &str) {
        for ch in text.chars() {
            if self.pending_cr {
                self.pending_cr = false;
                if ch == '\n' {
                    // CRLF pair already processed on the `\r`.
                    continue;
                }
            }
            match ch {
                '\r' => {
                    self.process_line();
                    self.pending_cr = true;
                }
                '\n' => {
                    self.process_line();
                }
                other => self.line_buf.push(other),
            }
        }
    }

    fn process_line(&mut self) {
        let line = std::mem::take(&mut self.line_buf);
        if line.is_empty() {
            self.dispatch_event();
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line.as_str(), ""),
        };
        match field {
            "event" => {
                self.event_type.clear();
                self.event_type.push_str(value);
            }
            "data" => {
                if self.has_data {
                    self.data_buf.push('\n');
                }
                self.data_buf.push_str(value);
                self.has_data = true;
            }
            "id" => {
                // WHATWG spec: ignore `id` field containing U+0000 NULL.
                if !value.contains('\0') {
                    self.last_event_id.clear();
                    self.last_event_id.push_str(value);
                }
            }
            "retry" => {
                if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(ms) = value.parse::<u64>()
                {
                    self.retry_ms = Some(ms);
                }
            }
            _ => {}
        }
    }

    fn dispatch_event(&mut self) {
        let has_data = self.has_data;
        self.has_data = false;
        let data = std::mem::take(&mut self.data_buf);
        let ev_type = std::mem::take(&mut self.event_type);
        if !has_data {
            return;
        }
        let event = if ev_type.is_empty() {
            "message".to_owned()
        } else {
            ev_type
        };
        self.pending_events.push_back(SseEvent {
            event,
            data,
            id: self.last_event_id.clone(),
            retry_ms: self.retry_ms,
        });
    }
}

/// Configuration for [`SseStream`] automatic `Last-Event-ID` reconnection.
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

/// Streaming Server-Sent Events (`EventSource`) reader over any [`Read`] source, or over a
/// reconnecting [`crate::HttpClient`] stream with automatic `Last-Event-ID` propagation.
pub struct SseStream<R: Read> {
    reader: R,
    parser: SseParser,
    eof: bool,
    scratch: [u8; 4096],
}

impl<R: Read> SseStream<R> {
    /// Wraps any `Read` byte stream in an [`SseStream`].
    #[must_use]
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            parser: SseParser::new(),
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
            let n = self
                .reader
                .read(&mut self.scratch)
                .map_err(|e| HttpError::Io(e.to_string()))?;
            if n == 0 {
                self.eof = true;
                self.parser.finish();
            } else {
                self.parser.push_bytes(&self.scratch[..n]);
            }
        }
    }
}

/// Reconnecting EventSource client built over [`crate::HttpClient::open_response_stream`] that
/// automatically sends `Accept: text/event-stream`, `Cache-Control: no-cache`, and `Last-Event-ID`
/// on reconnect.
pub struct ReconnectingSseStream<'a> {
    client: &'a crate::HttpClient,
    base_request: HttpRequest,
    reconnect: SseReconnectConfig,
    cancel: &'a AtomicBool,
    parser: SseParser,
    current: Option<crate::streaming::HttpResponseStream>,
    reconnect_count: u32,
    scratch: [u8; 4096],
}

impl<'a> ReconnectingSseStream<'a> {
    /// Connects a new [`ReconnectingSseStream`] against `client`.
    pub fn connect(
        client: &'a crate::HttpClient,
        base_request: HttpRequest,
        reconnect: SseReconnectConfig,
        cancel: &'a AtomicBool,
    ) -> Result<Self, HttpError> {
        let mut this = Self {
            client,
            base_request,
            reconnect,
            cancel,
            parser: SseParser::new(),
            current: None,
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
        let stream = self.client.open_response_stream(&req, self.cancel)?;
        let saved_id = self.parser.last_event_id().to_owned();
        let saved_retry = self.parser.retry_ms();
        self.parser = SseParser::with_last_event_id(saved_id);
        self.parser.retry_ms = saved_retry;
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
                        return Ok(None);
                    }
                    self.reconnect_count += 1;
                    let delay_ms = self
                        .parser
                        .retry_ms()
                        .unwrap_or(self.reconnect.default_retry_ms);
                    if !sleep_cancellable(delay_ms, self.cancel) {
                        return Err(HttpError::Cancelled);
                    }
                    self.open_next()?;
                }
                Ok(n) => {
                    self.parser.push_bytes(&self.scratch[..n]);
                }
                Err(HttpError::Cancelled) => return Err(HttpError::Cancelled),
                Err(err) => {
                    self.current = None;
                    if !self.reconnect.enabled
                        || self.reconnect_count >= self.reconnect.max_reconnects
                    {
                        return Err(err);
                    }
                    self.reconnect_count += 1;
                    let delay_ms = self
                        .parser
                        .retry_ms()
                        .unwrap_or(self.reconnect.default_retry_ms);
                    if !sleep_cancellable(delay_ms, self.cancel) {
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
    let end = std::time::Instant::now() + Duration::from_millis(delay_ms);
    while std::time::Instant::now() < end {
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        let rem = end.saturating_duration_since(std::time::Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(10)));
    }
    !cancel.load(Ordering::Acquire)
}
