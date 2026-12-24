//! Interruptible wire I/O and HTTP/1.1 message-body framing shared by buffered and streaming
//! exchanges.

use std::io::{self, BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};

/// Maximum byte length of one chunk-size line, extensions included.
const MAX_CHUNK_SIZE_LINE_BYTES: usize = 1024;

/// Raw bytes tolerated beyond the output limit, since compression expands tiny payloads.
pub(crate) const COMPRESSED_BODY_SLACK_BYTES: u64 = 64 * 1024;

/// Cancellation flag, absolute deadline, and per-operation idle limit governing wire I/O.
///
/// Sockets carry a short timeout slice, so a blocked syscall returns regularly and
/// [`Self::retry`] can observe all three limits.
#[derive(Debug, Clone, Copy)]
pub(crate) struct IoGuard<'a> {
    pub cancel: &'a AtomicBool,
    pub deadline: Instant,
    /// Longest time a single read or write may wait without moving a byte.
    pub idle_timeout: Option<Duration>,
    /// While set, nobody waits for the next bytes, and the time does not count as idle.
    pub paused: Option<&'a AtomicBool>,
}

/// Measures how long one operation has been waiting.
pub(crate) struct IdleClock<'a> {
    limit: Option<Duration>,
    paused: Option<&'a AtomicBool>,
    since: Instant,
}

impl IdleClock<'_> {
    pub(crate) fn check(&mut self) -> Result<(), HttpError> {
        let Some(limit) = self.limit else {
            return Ok(());
        };
        if self.paused.is_some_and(|p| p.load(Ordering::Acquire)) {
            self.since = Instant::now();
        } else if self.since.elapsed() >= limit {
            return Err(HttpError::Timeout("HTTP idle timeout exceeded".into()));
        }
        Ok(())
    }
}

impl<'a> IoGuard<'a> {
    pub(crate) fn idle_clock(&self) -> IdleClock<'a> {
        IdleClock {
            limit: self.idle_timeout,
            paused: self.paused,
            since: Instant::now(),
        }
    }

    #[inline]
    pub(crate) fn check(&self) -> Result<(), HttpError> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(HttpError::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(HttpError::Timeout("HTTP request deadline exceeded".into()));
        }
        Ok(())
    }

    /// Runs `op` until it completes, fails, or a limit of this guard is reached.
    pub(crate) fn retry<T>(&self, mut op: impl FnMut() -> io::Result<T>) -> Result<T, HttpError> {
        let mut idle = self.idle_clock();
        loop {
            self.check()?;
            match op() {
                Ok(value) => return Ok(value),
                Err(err) if is_retryable(&err) => idle.check()?,
                Err(err) => return Err(into_http_err(err)),
            }
        }
    }

    /// Reads at most `buf.len()` bytes (`0` at EOF).
    pub(crate) fn read<R: Read>(&self, reader: &mut R, buf: &mut [u8]) -> Result<usize, HttpError> {
        self.retry(|| reader.read(buf))
    }

    /// Appends one `\n`-terminated line to `out`, failing once it exceeds `max_len`.
    ///
    /// Returns the bytes appended; a line cut short by EOF is appended without its `\n`.
    pub(crate) fn read_line<R: BufRead>(
        &self,
        reader: &mut R,
        out: &mut Vec<u8>,
        max_len: usize,
    ) -> Result<usize, HttpError> {
        let mut total = 0usize;
        loop {
            if self.retry(|| reader.fill_buf().map(<[u8]>::is_empty))? {
                return Ok(total);
            }
            // The buffer is non-empty, so this returns it without touching the socket.
            let avail = reader.fill_buf().map_err(into_http_err)?;
            let newline = avail.iter().position(|&b| b == b'\n');
            let take = newline.map_or(avail.len(), |pos| pos + 1);
            if total.saturating_add(take) > max_len {
                return Err(HttpError::MalformedResponse(format!(
                    "HTTP header/status line exceeded {max_len} bytes"
                )));
            }
            out.extend_from_slice(&avail[..take]);
            reader.consume(take);
            total += take;
            if newline.is_some() {
                return Ok(total);
            }
        }
    }
}

/// Source of response bytes. Sockets give up a blocked read regularly, so a guard can watch them;
/// other sources have to watch the guard themselves.
pub(crate) trait WireRead: BufRead {
    /// Reads at most `buf.len()` bytes (`0` at EOF) within the limits of `guard`.
    fn read_within(&mut self, buf: &mut [u8], guard: IoGuard<'_>) -> Result<usize, HttpError>;
}

impl<R: Read> WireRead for io::BufReader<R> {
    fn read_within(&mut self, buf: &mut [u8], guard: IoGuard<'_>) -> Result<usize, HttpError> {
        guard.read(self, buf)
    }
}

fn is_retryable(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

pub(crate) fn wrap_http_io_err(err: HttpError) -> io::Error {
    io::Error::other(err)
}

pub(crate) fn downcast_http_io_err(err: &io::Error) -> Option<HttpError> {
    err.get_ref()
        .and_then(|inner| inner.downcast_ref::<HttpError>())
        .cloned()
}

/// Recovers the [`HttpError`] carried by an [`io::Error`] from a guarded reader or writer.
pub(crate) fn into_http_err(err: io::Error) -> HttpError {
    downcast_http_io_err(&err).unwrap_or_else(|| HttpError::Io(err.to_string()))
}

/// [`Write`] adapter applying an [`IoGuard`] to every write and flush.
pub(crate) struct GuardedWriter<'a, W> {
    pub inner: W,
    pub guard: IoGuard<'a>,
}

impl<W: Write> Write for GuardedWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let inner = &mut self.inner;
        self.guard
            .retry(|| inner.write(buf))
            .map_err(wrap_http_io_err)
    }

    fn flush(&mut self) -> io::Result<()> {
        let inner = &mut self.inner;
        self.guard.retry(|| inner.flush()).map_err(wrap_http_io_err)
    }
}

/// How the HTTP/1.1 response body is framed on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyFraming {
    Empty,
    Fixed(u64),
    Chunked,
    UntilEof,
}

/// Raw body size limit and the caller-facing limit reported when it is exceeded.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawCap {
    pub cap: u64,
    pub report_limit: usize,
}

/// RFC 9112 §6 message-body decoder state, independent of who owns the connection.
pub(crate) struct BodyState {
    framing: BodyFraming,
    /// Bytes left in the `Content-Length` body or in the current chunk.
    remaining: u64,
    done: bool,
    wire_bytes: u64,
    raw_cap: Option<RawCap>,
    line: Vec<u8>,
}

impl BodyState {
    pub(crate) fn new(framing: BodyFraming, raw_cap: Option<RawCap>) -> Self {
        let remaining = match framing {
            BodyFraming::Fixed(n) => n,
            _ => 0,
        };
        Self {
            framing,
            remaining,
            done: matches!(framing, BodyFraming::Empty | BodyFraming::Fixed(0)),
            wire_bytes: 0,
            raw_cap,
            line: Vec::new(),
        }
    }

    /// Body bytes received so far, excluding chunk framing.
    pub(crate) const fn wire_bytes(&self) -> u64 {
        self.wire_bytes
    }

    /// Reads the next raw body bytes (`0` once the body is complete).
    pub(crate) fn read<R: WireRead>(
        &mut self,
        reader: &mut R,
        buf: &mut [u8],
        guard: IoGuard<'_>,
    ) -> Result<usize, HttpError> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.framing == BodyFraming::UntilEof {
            let n = reader.read_within(buf, guard)?;
            self.done = n == 0;
            self.add_wire_bytes(n as u64)?;
            return Ok(n);
        }
        if self.framing == BodyFraming::Chunked && self.remaining == 0 {
            self.begin_chunk(reader, guard)?;
            if self.done {
                return Ok(0);
            }
        }
        let want = clamp_len(self.remaining, buf.len());
        let n = reader.read_within(&mut buf[..want], guard)?;
        if n == 0 {
            return Err(HttpError::Io(
                "connection closed inside the HTTP response body".into(),
            ));
        }
        self.remaining -= n as u64;
        self.add_wire_bytes(n as u64)?;
        if self.remaining == 0 {
            if self.framing == BodyFraming::Chunked {
                self.end_chunk(reader, guard)?;
            } else {
                self.done = true;
            }
        }
        Ok(n)
    }

    /// Consumes a pending last-chunk marker after a content decoder stopped at its own end
    /// marker. Returns `true` when the connection is positioned at the next response.
    pub(crate) fn finish<R: BufRead>(&mut self, reader: &mut R, guard: IoGuard<'_>) -> bool {
        if self.framing == BodyFraming::Chunked && !self.done && self.remaining == 0 {
            let _ = self.begin_chunk(reader, guard);
        }
        self.done && self.framing != BodyFraming::UntilEof
    }

    fn add_wire_bytes(&mut self, n: u64) -> Result<(), HttpError> {
        self.wire_bytes = self.wire_bytes.saturating_add(n);
        self.check_cap(self.wire_bytes)
    }

    fn check_cap(&self, size: u64) -> Result<(), HttpError> {
        match self.raw_cap {
            Some(limit) if size > limit.cap => Err(HttpError::ResponseTooLarge {
                size: usize::try_from(size).unwrap_or(usize::MAX),
                limit: limit.report_limit,
            }),
            _ => Ok(()),
        }
    }

    fn begin_chunk<R: BufRead>(
        &mut self,
        reader: &mut R,
        guard: IoGuard<'_>,
    ) -> Result<(), HttpError> {
        self.read_framing_line(reader, guard, MAX_CHUNK_SIZE_LINE_BYTES)?;
        let size = parse_chunk_size(super::trim_crlf(&self.line))?;
        if size == 0 {
            self.consume_trailers(reader, guard)?;
            self.done = true;
            return Ok(());
        }
        self.check_cap(self.wire_bytes.saturating_add(size))?;
        self.remaining = size;
        Ok(())
    }

    fn end_chunk<R: BufRead>(
        &mut self,
        reader: &mut R,
        guard: IoGuard<'_>,
    ) -> Result<(), HttpError> {
        self.read_framing_line(reader, guard, 2)?;
        if self.line != b"\r\n" {
            return Err(HttpError::MalformedResponse(
                "missing CRLF terminator after HTTP chunk".into(),
            ));
        }
        Ok(())
    }

    fn consume_trailers<R: BufRead>(
        &mut self,
        reader: &mut R,
        guard: IoGuard<'_>,
    ) -> Result<(), HttpError> {
        for _ in 0..=MAX_RESPONSE_HEADERS {
            self.read_framing_line(reader, guard, MAX_HEADER_LINE_BYTES)?;
            if super::trim_crlf(&self.line).is_empty() {
                return Ok(());
            }
        }
        Err(HttpError::MalformedResponse(
            "too many HTTP chunked trailer headers".into(),
        ))
    }

    fn read_framing_line<R: BufRead>(
        &mut self,
        reader: &mut R,
        guard: IoGuard<'_>,
        max_len: usize,
    ) -> Result<(), HttpError> {
        self.line.clear();
        guard.read_line(reader, &mut self.line, max_len)?;
        if self.line.ends_with(b"\n") {
            Ok(())
        } else {
            Err(HttpError::MalformedResponse(
                "truncated HTTP chunk framing before EOF".into(),
            ))
        }
    }
}

fn parse_chunk_size(line: &[u8]) -> Result<u64, HttpError> {
    let hex = line
        .split(|&b| b == b';')
        .next()
        .unwrap_or_default()
        .trim_ascii();
    core::str::from_utf8(hex)
        .ok()
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|s| u64::from_str_radix(s, 16).ok())
        .ok_or_else(|| {
            HttpError::MalformedResponse(format!(
                "invalid HTTP chunk size '{}'",
                String::from_utf8_lossy(hex)
            ))
        })
}

/// Clamps a 64-bit remaining length to a buffer length without truncating on 32-bit targets.
#[inline]
pub(crate) fn clamp_len(remaining: u64, buf_len: usize) -> usize {
    usize::try_from(remaining).map_or(buf_len, |n| n.min(buf_len))
}

/// [`Read`] view of a response body over a borrowed connection.
pub(crate) struct BodyRead<'a, R> {
    pub state: BodyState,
    pub reader: &'a mut R,
    pub guard: IoGuard<'a>,
}

impl<R: BufRead> BodyRead<'_, R> {
    pub(crate) fn finish(&mut self) -> bool {
        self.state.finish(self.reader, self.guard)
    }
}

impl<R: WireRead> Read for BodyRead<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.state
            .read(self.reader, buf, self.guard)
            .map_err(wrap_http_io_err)
    }
}
