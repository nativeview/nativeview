//! Per-stream HTTP/2 state, pull-based [`H2StreamBody`] (`WireRead` + `BufRead` + `Read`),
//! and flow-controlled [`H2BodyWriter`] for request uploads.

use std::collections::VecDeque;
use std::io::{self, BufRead, Read, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::framing::{IoGuard, ParsedResponseHead, WireRead, wrap_http_io_err};
use crate::spec::HttpHeader;

use super::H2Conn;
use super::frame::CLIENT_STREAM_WINDOW;

const STREAM_WINDOW_REFILL_THRESHOLD: u32 = CLIENT_STREAM_WINDOW / 2;
const WAIT_SLICE: Duration = Duration::from_millis(50);

/// Maximum buffered outbound upload bytes queued per stream before backpressure blocks the writer.
pub(crate) const MAX_PENDING_UPLOAD_BYTES: usize = 256 * 1024;

/// Shared state between the H2 connection driver thread and one active stream caller.
pub(crate) struct StreamShared {
    pub inbox: Mutex<StreamInbox>,
    pub cv: Condvar,
}

pub(crate) struct StreamInbox {
    pub head: Option<Result<ParsedResponseHead, HttpError>>,
    pub data: VecDeque<u8>,
    pub trailers: Vec<HttpHeader>,
    pub eof: bool,
    pub error: Option<HttpError>,
    /// True when the peer rejected the stream before processing (GOAWAY/REFUSED_STREAM).
    pub retryable_unprocessed: bool,
    /// Remaining outbound flow-control budget for this stream (may briefly go negative on SETTINGS shrink).
    pub send_window: i64,
    /// Outbound bytes queued in the driver but not yet written to `out_buf`.
    pub pending_upload_bytes: usize,
    pub send_closed: bool,
    /// True when the server ended the response stream before the client finished uploading.
    pub early_response_closed: bool,
    pub interim_count: usize,
    pub auto_decompress: bool,
}

impl StreamShared {
    pub(crate) fn new(initial_send_window: i64, auto_decompress: bool) -> Self {
        Self {
            inbox: Mutex::new(StreamInbox {
                head: None,
                data: VecDeque::new(),
                trailers: Vec::new(),
                eof: false,
                error: None,
                retryable_unprocessed: false,
                send_window: initial_send_window,
                pending_upload_bytes: 0,
                send_closed: false,
                early_response_closed: false,
                interim_count: 0,
                auto_decompress,
            }),
            cv: Condvar::new(),
        }
    }

    pub(crate) fn has_early_response(&self) -> bool {
        let inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        inbox.early_response_closed && inbox.error.is_none()
    }

    pub(crate) fn wait_head(
        &self,
        guard: IoGuard<'_>,
    ) -> Result<(ParsedResponseHead, bool), (HttpError, bool)> {
        let mut idle = guard.idle_clock();
        let mut inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(res) = inbox.head.take() {
                let retryable = inbox.retryable_unprocessed;
                return match res {
                    Ok(head) => Ok((head, retryable)),
                    Err(err) => Err((err, retryable)),
                };
            }
            if let Some(err) = inbox.error.clone() {
                return Err((err, inbox.retryable_unprocessed));
            }
            if let Err(err) = guard.check() {
                return Err((err, false));
            }
            if let Err(err) = idle.check() {
                return Err((err, false));
            }
            let wait = guard
                .deadline
                .saturating_duration_since(Instant::now())
                .min(WAIT_SLICE)
                .max(Duration::from_millis(1));
            let (next, _) = self
                .cv
                .wait_timeout(inbox, wait)
                .unwrap_or_else(|e| e.into_inner());
            inbox = next;
        }
    }
}

/// Pull-based HTTP/2 response body plugged directly into [`crate::client::hop::Carrier::H2`].
pub(crate) struct H2StreamBody {
    stream_id: u32,
    conn: Arc<H2Conn>,
    shared: Arc<StreamShared>,
    buf: Vec<u8>,
    pos: usize,
    unacked: u32,
    done: bool,
}

impl H2StreamBody {
    pub(crate) fn new(stream_id: u32, conn: Arc<H2Conn>, shared: Arc<StreamShared>) -> Self {
        Self {
            stream_id,
            conn,
            shared,
            buf: Vec::new(),
            pos: 0,
            unacked: 0,
            done: false,
        }
    }

    fn record_consumed(&mut self, count: usize) {
        if self.done || count == 0 {
            return;
        }
        self.unacked = self.unacked.saturating_add(count as u32);
        if self.unacked >= STREAM_WINDOW_REFILL_THRESHOLD {
            let delta = self.unacked;
            self.unacked = 0;
            self.conn.update_stream_window(self.stream_id, delta);
        }
    }

    fn pull_next(&mut self, out: &mut [u8], guard: Option<IoGuard<'_>>) -> Result<usize, HttpError> {
        if out.is_empty() || self.done {
            return Ok(0);
        }
        // Serve any bytes buffered from an earlier `BufRead::fill_buf` first (already window-accounted).
        if self.pos < self.buf.len() {
            let take = (self.buf.len() - self.pos).min(out.len());
            out[..take].copy_from_slice(&self.buf[self.pos..self.pos + take]);
            self.pos += take;
            if self.pos == self.buf.len() {
                self.buf.clear();
                self.pos = 0;
            }
            return Ok(take);
        }

        let mut idle = guard.map(|g| g.idle_clock());
        let mut inbox = self.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            // Surface protocol/stream errors before draining buffered partial payload.
            if let Some(ref err) = inbox.error {
                self.done = true;
                return Err(err.clone());
            }
            if !inbox.data.is_empty() {
                let take = inbox.data.len().min(out.len());
                for dst in &mut out[..take] {
                    if let Some(b) = inbox.data.pop_front() {
                        *dst = b;
                    }
                }
                let finished_now = inbox.eof && inbox.data.is_empty();
                drop(inbox);
                if finished_now {
                    self.done = true;
                } else {
                    self.record_consumed(take);
                }
                return Ok(take);
            }
            if inbox.eof {
                self.done = true;
                return Ok(0);
            }
            if let Some(g) = guard {
                g.check()?;
            }
            if let Some(ref mut clk) = idle {
                clk.check()?;
            }
            let wait = guard
                .map(|g| {
                    g.deadline
                        .saturating_duration_since(Instant::now())
                        .min(WAIT_SLICE)
                        .max(Duration::from_millis(1))
                })
                .unwrap_or(WAIT_SLICE);
            let (next, _) = self
                .shared
                .cv
                .wait_timeout(inbox, wait)
                .unwrap_or_else(|e| e.into_inner());
            inbox = next;
        }
    }
}

impl Drop for H2StreamBody {
    fn drop(&mut self) {
        if !self.done {
            self.conn.cancel_stream(self.stream_id);
        }
    }
}

impl Read for H2StreamBody {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.pull_next(buf, None).map_err(wrap_http_io_err)
    }
}

impl BufRead for H2StreamBody {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.pos >= self.buf.len() {
            self.buf.clear();
            self.pos = 0;
            let mut tmp = [0u8; 8192];
            let n = self.pull_next(&mut tmp, None).map_err(wrap_http_io_err)?;
            self.buf.extend_from_slice(&tmp[..n]);
        }
        Ok(&self.buf[self.pos..])
    }

    fn consume(&mut self, amt: usize) {
        let take = amt.min(self.buf.len().saturating_sub(self.pos));
        self.pos += take;
        if self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
    }
}

impl WireRead for H2StreamBody {
    fn read_within(&mut self, buf: &mut [u8], guard: IoGuard<'_>) -> Result<usize, HttpError> {
        self.pull_next(buf, Some(guard))
    }
}

/// Flow-controlled [`Write`] adapter streaming request body bytes as HTTP/2 `DATA` frames.
pub(crate) struct H2BodyWriter<'a> {
    pub stream_id: u32,
    pub conn: &'a Arc<H2Conn>,
    pub shared: &'a Arc<StreamShared>,
    pub guard: IoGuard<'a>,
}

impl Write for H2BodyWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut idle = self.guard.idle_clock();
        let mut sent = 0usize;
        while sent < buf.len() {
            self.guard.check().map_err(wrap_http_io_err)?;
            let max_frame = self.conn.max_frame_size() as usize;
            let allowed = {
                let mut inbox = self.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(ref err) = inbox.error {
                        return Err(wrap_http_io_err(err.clone()));
                    }
                    if inbox.send_closed {
                        return Err(wrap_http_io_err(HttpError::Io(
                            "HTTP/2 stream closed while sending body".into(),
                        )));
                    }
                    let budget = MAX_PENDING_UPLOAD_BYTES.saturating_sub(inbox.pending_upload_bytes);
                    if inbox.send_window > 0 && budget > 0 {
                        let avail = usize::try_from(inbox.send_window).unwrap_or(usize::MAX);
                        let take = (buf.len() - sent).min(max_frame).min(avail).min(budget);
                        inbox.send_window -= take as i64;
                        inbox.pending_upload_bytes =
                            inbox.pending_upload_bytes.saturating_add(take);
                        break take;
                    }
                    self.guard.check().map_err(wrap_http_io_err)?;
                    idle.check().map_err(wrap_http_io_err)?;
                    let wait = self
                        .guard
                        .deadline
                        .saturating_duration_since(Instant::now())
                        .min(WAIT_SLICE)
                        .max(Duration::from_millis(1));
                    let (next, _) = self
                        .shared
                        .cv
                        .wait_timeout(inbox, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    inbox = next;
                }
            };
            self.conn
                .send_data(self.stream_id, buf[sent..sent + allowed].to_vec(), false)
                .map_err(wrap_http_io_err)?;
            sent += allowed;
        }
        Ok(sent)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
