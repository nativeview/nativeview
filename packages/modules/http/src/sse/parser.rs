//! Incremental WHATWG EventSource (`text/event-stream`) sans-I/O parser.

use std::collections::VecDeque;

use crate::error::HttpError;

use super::{DEFAULT_MAX_SSE_EVENT_BYTES, SseEvent, SseRetryMs, SseStreamError};

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Utf8TailLen(u8);

/// Incremental WHATWG EventSource parser handling arbitrary chunk boundaries, UTF-8 BOM,
/// split multi-byte UTF-8 sequences, CR/LF/CRLF endings, comments, multi-line `data:`,
/// `event:`, `id:` (ignoring values containing NUL `\0`), `retry:`, empty-data suppression,
/// and a configurable `max_event_bytes` cap.
#[derive(Debug, Clone)]
pub struct SseParser {
    started: bool,
    pending_cr: bool,
    utf8_tail: [u8; 4],
    utf8_tail_len: Utf8TailLen,
    max_event_bytes: usize,
    overflowed: Option<(usize, usize)>,
    line_buf: String,
    data_buf: String,
    has_data: bool,
    event_type: String,
    pending_id: String,
    has_pending_id: bool,
    last_event_id: String,
    retry_ms: Option<SseRetryMs>,
    pending_events: VecDeque<SseEvent>,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    /// Creates a fresh [`SseParser`] with empty `last_event_id` and [`DEFAULT_MAX_SSE_EVENT_BYTES`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_max_event_bytes(DEFAULT_MAX_SSE_EVENT_BYTES)
    }

    /// Creates a fresh [`SseParser`] enforcing `max_event_bytes` per buffered line/event.
    #[must_use]
    pub fn with_max_event_bytes(max_event_bytes: usize) -> Self {
        Self {
            started: false,
            pending_cr: false,
            utf8_tail: [0u8; 4],
            utf8_tail_len: Utf8TailLen(0),
            max_event_bytes: max_event_bytes.max(1),
            overflowed: None,
            line_buf: String::new(),
            data_buf: String::new(),
            has_data: false,
            event_type: String::new(),
            pending_id: String::new(),
            has_pending_id: false,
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

    /// Creates a parser pre-seeded with `last_event_id` and an explicit `max_event_bytes` cap.
    #[must_use]
    pub fn with_last_event_id_and_cap(
        last_event_id: impl Into<String>,
        max_event_bytes: usize,
    ) -> Self {
        let mut p = Self::with_max_event_bytes(max_event_bytes);
        p.last_event_id = last_event_id.into();
        p
    }

    /// Returns the most recent dispatched `id:` value observed (persisted across events &
    /// reconnects per WHATWG EventSource §9.2.6).
    #[must_use]
    pub fn last_event_id(&self) -> &str {
        &self.last_event_id
    }

    /// Returns the latest server-provided `retry:` delay in milliseconds, if any.
    #[must_use]
    pub const fn retry_ms(&self) -> Option<u64> {
        match self.retry_ms {
            Some(ms) => Some(ms.0),
            None => None,
        }
    }

    /// Sets the active server-provided `retry:` hint in milliseconds (used when restoring state).
    pub fn set_retry_ms(&mut self, retry_ms: Option<u64>) {
        self.retry_ms = retry_ms.map(SseRetryMs);
    }

    /// Returns the configured maximum buffered event size in bytes.
    #[must_use]
    pub const fn max_event_bytes(&self) -> usize {
        self.max_event_bytes
    }

    /// Resets per-connection framing buffers for a new HTTP stream while preserving
    /// `last_event_id`, `retry_ms`, `max_event_bytes`, and allocated buffer capacity.
    pub fn reset_for_reconnect(&mut self) {
        self.started = false;
        self.pending_cr = false;
        self.utf8_tail_len = Utf8TailLen(0);
        self.overflowed = None;
        self.line_buf.clear();
        self.data_buf.clear();
        self.has_data = false;
        self.event_type.clear();
        self.pending_id.clear();
        self.has_pending_id = false;
        self.pending_events.clear();
    }

    /// Returns any buffered size-cap overflow error recorded by [`Self::push_bytes`].
    pub fn take_error(&mut self) -> Option<HttpError> {
        self.overflowed
            .take()
            .map(|(size, limit)| HttpError::ResponseTooLarge { size, limit })
    }

    /// Feeds an arbitrary chunk of raw UTF-8 bytes into the parser, enforcing `max_event_bytes`.
    pub fn push_bytes(&mut self, chunk: &[u8]) {
        let _ = self.try_push_bytes(chunk);
    }

    /// Feeds an arbitrary chunk of raw UTF-8 bytes into the parser, returning
    /// [`SseStreamError::FrameTooLarge`] if buffered event or line bytes exceed `max_event_bytes`.
    pub fn try_push_sse_bytes(&mut self, chunk: &[u8]) -> Result<(), SseStreamError> {
        self.try_push_bytes(chunk)
            .map_err(|_| SseStreamError::FrameTooLarge)
    }

    /// Feeds an arbitrary chunk of raw UTF-8 bytes into the parser, returning
    /// [`HttpError::ResponseTooLarge`] if buffered event or line bytes exceed `max_event_bytes`.
    pub fn try_push_bytes(&mut self, chunk: &[u8]) -> Result<(), HttpError> {
        if let Some((size, limit)) = self.overflowed {
            return Err(HttpError::ResponseTooLarge { size, limit });
        }
        if chunk.is_empty() {
            return Ok(());
        }

        let mut slice = chunk;

        // Complete any pending BOM / multi-byte UTF-8 sequence using a tiny stack buffer
        // so we never concatenate or copy `chunk` onto the heap.
        if !self.started || self.utf8_tail_len.0 > 0 {
            let tail_len = usize::from(self.utf8_tail_len.0);
            if !self.started {
                let need_bom = 3usize.saturating_sub(tail_len);
                let take = slice.len().min(need_bom);
                let mut bom_probe = [0u8; 3];
                bom_probe[..tail_len].copy_from_slice(&self.utf8_tail[..tail_len]);
                bom_probe[tail_len..tail_len + take].copy_from_slice(&slice[..take]);
                let total = tail_len + take;
                if total < 3 && bom_probe[..total] == [0xEF, 0xBB, 0xBF][..total] {
                    self.utf8_tail[..total].copy_from_slice(&bom_probe[..total]);
                    self.utf8_tail_len = Utf8TailLen(total as u8);
                    return Ok(());
                }
                self.started = true;
                if total == 3 && bom_probe == [0xEF, 0xBB, 0xBF] {
                    self.utf8_tail_len = Utf8TailLen(0);
                    slice = &slice[take..];
                }
            }
            if self.utf8_tail_len.0 > 0 {
                let tail_len = usize::from(self.utf8_tail_len.0);
                let take = slice.len().min(4);
                let mut probe = [0u8; 8];
                probe[..tail_len].copy_from_slice(&self.utf8_tail[..tail_len]);
                probe[tail_len..tail_len + take].copy_from_slice(&slice[..take]);
                let probe_len = tail_len + take;
                let mut pos = 0usize;
                let mut finished_tail = false;
                while pos < tail_len {
                    match core::str::from_utf8(&probe[pos..probe_len]) {
                        Ok(valid) => {
                            self.push_str(valid)?;
                            self.utf8_tail_len = Utf8TailLen(0);
                            slice = &slice[take..];
                            finished_tail = true;
                            break;
                        }
                        Err(err) => {
                            let valid_len = err.valid_up_to();
                            if valid_len > 0 {
                                if let Ok(valid) =
                                    core::str::from_utf8(&probe[pos..pos + valid_len])
                                {
                                    self.push_str(valid)?;
                                }
                                pos += valid_len;
                                if pos >= tail_len {
                                    self.utf8_tail_len = Utf8TailLen(0);
                                    slice = &slice[pos - tail_len..];
                                    finished_tail = true;
                                    break;
                                }
                            }
                            match err.error_len() {
                                None => {
                                    let rem = probe_len - pos;
                                    self.utf8_tail[..rem].copy_from_slice(&probe[pos..probe_len]);
                                    self.utf8_tail_len = Utf8TailLen(rem as u8);
                                    return Ok(());
                                }
                                Some(invalid_len) => {
                                    self.push_str("\u{FFFD}")?;
                                    pos += invalid_len;
                                    if pos >= tail_len {
                                        self.utf8_tail_len = Utf8TailLen(0);
                                        slice = &slice[pos - tail_len..];
                                        finished_tail = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                if !finished_tail {
                    self.utf8_tail_len = Utf8TailLen(0);
                }
            }
        }

        let mut pos = 0usize;
        while pos < slice.len() {
            match core::str::from_utf8(&slice[pos..]) {
                Ok(valid) => {
                    self.push_str(valid)?;
                    break;
                }
                Err(err) => {
                    let valid_len = err.valid_up_to();
                    if valid_len > 0 {
                        if let Ok(valid) = core::str::from_utf8(&slice[pos..pos + valid_len]) {
                            self.push_str(valid)?;
                        }
                        pos += valid_len;
                    }
                    match err.error_len() {
                        None => {
                            let rem = slice.len() - pos;
                            self.utf8_tail[..rem].copy_from_slice(&slice[pos..]);
                            self.utf8_tail_len = Utf8TailLen(rem as u8);
                            break;
                        }
                        Some(invalid_len) => {
                            self.push_str("\u{FFFD}")?;
                            pos += invalid_len;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Flushes any incomplete UTF-8 tail at stream EOF (does NOT dispatch an unterminated event
    /// without a blank line, matching WHATWG EventSource §9.2.6).
    pub fn finish(&mut self) {
        if self.utf8_tail_len.0 > 0 {
            let len = usize::from(self.utf8_tail_len.0);
            let tail = self.utf8_tail;
            self.utf8_tail_len = Utf8TailLen(0);
            if !self.started {
                self.started = true;
                if len == 3 && tail[..3] == [0xEF, 0xBB, 0xBF] {
                    self.pending_cr = false;
                    return;
                }
            }
            let decoded = String::from_utf8_lossy(&tail[..len]);
            let _ = self.push_str(&decoded);
        }
        // A trailing `\r` already invoked `process_line()` when received; do NOT invoke it
        // a second time at EOF or an unterminated event would be falsely dispatched.
        self.pending_cr = false;
    }

    /// Pops the next dispatched [`SseEvent`], if available.
    pub fn next_event(&mut self) -> Option<SseEvent> {
        self.pending_events.pop_front()
    }

    fn current_buffered_bytes(&self) -> usize {
        self.line_buf
            .len()
            .saturating_add(self.data_buf.len())
            .saturating_add(self.event_type.len())
    }

    fn check_cap(&mut self, add_bytes: usize) -> Result<(), HttpError> {
        let projected = self.current_buffered_bytes().saturating_add(add_bytes);
        if projected > self.max_event_bytes {
            self.overflowed = Some((projected, self.max_event_bytes));
            return Err(HttpError::ResponseTooLarge {
                size: projected,
                limit: self.max_event_bytes,
            });
        }
        Ok(())
    }

    fn push_str(&mut self, text: &str) -> Result<(), HttpError> {
        for ch in text.chars() {
            if self.pending_cr {
                self.pending_cr = false;
                if ch == '\n' {
                    continue;
                }
            }
            match ch {
                '\r' => {
                    self.process_line()?;
                    self.pending_cr = true;
                }
                '\n' => {
                    self.process_line()?;
                }
                other => {
                    self.check_cap(other.len_utf8())?;
                    self.line_buf.push(other);
                }
            }
        }
        Ok(())
    }

    fn process_line(&mut self) -> Result<(), HttpError> {
        if self.line_buf.is_empty() {
            self.dispatch_event();
            return Ok(());
        }
        if self.line_buf.starts_with(':') {
            self.line_buf.clear();
            return Ok(());
        }
        let colon = self.line_buf.find(':');
        let (field_end, val_start) = match colon {
            Some(idx) => {
                let mut vs = idx + 1;
                if self.line_buf.as_bytes().get(vs) == Some(&b' ') {
                    vs += 1;
                }
                (idx, vs)
            }
            None => (self.line_buf.len(), self.line_buf.len()),
        };
        let field = &self.line_buf[..field_end];
        let val_len = self.line_buf.len() - val_start;
        match field {
            "event" => {
                let projected = self.data_buf.len().saturating_add(val_len);
                if projected > self.max_event_bytes {
                    self.line_buf.clear();
                    self.overflowed = Some((projected, self.max_event_bytes));
                    return Err(HttpError::ResponseTooLarge {
                        size: projected,
                        limit: self.max_event_bytes,
                    });
                }
                self.event_type.clear();
                self.event_type.push_str(&self.line_buf[val_start..]);
            }
            "data" => {
                let extra = val_len.saturating_add(usize::from(self.has_data));
                let projected = self
                    .data_buf
                    .len()
                    .saturating_add(self.event_type.len())
                    .saturating_add(extra);
                if projected > self.max_event_bytes {
                    self.line_buf.clear();
                    self.overflowed = Some((projected, self.max_event_bytes));
                    return Err(HttpError::ResponseTooLarge {
                        size: projected,
                        limit: self.max_event_bytes,
                    });
                }
                if self.has_data {
                    self.data_buf.push('\n');
                }
                self.data_buf.push_str(&self.line_buf[val_start..]);
                self.has_data = true;
            }
            "id" => {
                let value = &self.line_buf[val_start..];
                if !value.contains('\0') {
                    if value.len() > self.max_event_bytes {
                        let size = value.len();
                        self.line_buf.clear();
                        self.overflowed = Some((size, self.max_event_bytes));
                        return Err(HttpError::ResponseTooLarge {
                            size,
                            limit: self.max_event_bytes,
                        });
                    }
                    self.pending_id.clear();
                    self.pending_id.push_str(value);
                    self.has_pending_id = true;
                }
            }
            "retry" => {
                let value = &self.line_buf[val_start..];
                if !value.is_empty()
                    && value.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(ms) = value.parse::<u64>()
                {
                    self.retry_ms = Some(SseRetryMs(ms));
                }
            }
            _ => {}
        }
        self.line_buf.clear();
        Ok(())
    }

    fn dispatch_event(&mut self) {
        // WHATWG EventSource §9.2.6 Step 1: commit last event ID buffer on dispatch boundary
        // (before Step 2 empty-data suppression) so truncated mid-frame drops never advance
        // `last_event_id` prematurely while explicit `id:\n\n` checkpoints still take effect.
        if self.has_pending_id {
            self.last_event_id.clear();
            self.last_event_id.push_str(&self.pending_id);
            self.pending_id.clear();
            self.has_pending_id = false;
        }
        let has_data = self.has_data;
        self.has_data = false;
        if !has_data {
            self.data_buf.clear();
            self.event_type.clear();
            return;
        }
        let data = std::mem::take(&mut self.data_buf);
        let ev_type = std::mem::take(&mut self.event_type);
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
