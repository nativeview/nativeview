//! Incremental HTTP/1.1 streaming response reader supporting `Content-Length`,
//! `Transfer-Encoding: chunked`, EOF framing, streaming decompression (`gzip`, `deflate`, `br`),
//! keep-alive connection return-to-pool, and per-phase [`HttpTransactionMetrics`].

use std::io::{self, BufRead, Read};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::framing::{
    check_cancel_or_deadline, downcast_http_io_err, map_io_err, read_line_bounded, trim_crlf,
    wrap_http_io_err,
};
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};
use crate::pool::{ConnectionPool, PoolKey, PooledConn};
use crate::session::metrics::MetricsTracker;
use crate::spec::{HttpResponseHead, HttpTransactionMetrics};
use crate::stream::ContentEncoding;

/// How the HTTP/1.1 response body is framed on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BodyFraming {
    Empty,
    Fixed(u64),
    Chunked,
    UntilEof,
}

/// Owned incremental response stream returned by [`crate::HttpClient::open_response_stream`].
///
/// Reads response payload chunks lazily without buffering the entire body in memory. When drained
/// cleanly to EOF on a keep-alive connection, the underlying socket is returned to the owning
/// [`ConnectionPool`].
pub struct HttpResponseStream {
    head: HttpResponseHead,
    conn: Option<PooledConn>,
    pool: Option<(Arc<ConnectionPool>, PoolKey)>,
    keep_alive: bool,
    framing: BodyFraming,
    remaining_fixed: u64,
    chunk_remaining: usize,
    chunk_done: bool,
    eof_reached: bool,
    encoding: ContentEncoding,
    decoder: Option<StreamDecoder>,
    max_output_bytes: Option<u64>,
    wire_bytes: u64,
    decoded_bytes: u64,
    deadline: Instant,
    read_timeout: Option<Duration>,
    cancel: Arc<AtomicBool>,
    metrics: MetricsTracker,
    read_started: bool,
}

enum StreamDecoder {
    Gzip(Box<flate2::write::GzDecoder<Vec<u8>>>),
    Deflate(Box<flate2::write::ZlibDecoder<Vec<u8>>>),
    Brotli(Box<brotli_decompressor::DecompressorWriter<Vec<u8>>>),
}

impl HttpResponseStream {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        head: HttpResponseHead,
        conn: PooledConn,
        pool: Option<(Arc<ConnectionPool>, PoolKey)>,
        keep_alive: bool,
        framing: BodyFraming,
        encoding: ContentEncoding,
        max_output_bytes: Option<u64>,
        deadline: Instant,
        read_timeout: Option<Duration>,
        cancel: Arc<AtomicBool>,
        metrics: MetricsTracker,
    ) -> Self {
        let remaining_fixed = match framing {
            BodyFraming::Fixed(n) => n,
            _ => 0,
        };
        let eof_reached = matches!(framing, BodyFraming::Empty)
            || (matches!(framing, BodyFraming::Fixed(0)));
        let decoder = match encoding {
            ContentEncoding::Identity => None,
            ContentEncoding::Gzip => Some(StreamDecoder::Gzip(Box::new(
                flate2::write::GzDecoder::new(Vec::new()),
            ))),
            ContentEncoding::Deflate => Some(StreamDecoder::Deflate(Box::new(
                flate2::write::ZlibDecoder::new(Vec::new()),
            ))),
            ContentEncoding::Brotli => Some(StreamDecoder::Brotli(Box::new(
                brotli_decompressor::DecompressorWriter::new(Vec::new(), 4096),
            ))),
        };
        let mut this = Self {
            head,
            conn: Some(conn),
            pool,
            keep_alive,
            framing,
            remaining_fixed,
            chunk_remaining: 0,
            chunk_done: false,
            eof_reached,
            encoding,
            decoder,
            max_output_bytes,
            wire_bytes: 0,
            decoded_bytes: 0,
            deadline,
            read_timeout,
            cancel,
            metrics,
            read_started: false,
        };
        if this.eof_reached {
            this.return_conn_to_pool();
        }
        this
    }

    /// Returns the parsed response status, headers, final URL, and protocol.
    #[must_use]
    pub fn head(&self) -> &HttpResponseHead {
        &self.head
    }

    /// Returns cumulative raw wire body bytes received so far.
    #[must_use]
    pub const fn wire_bytes(&self) -> u64 {
        self.wire_bytes
    }

    /// Returns cumulative decoded body bytes delivered so far.
    #[must_use]
    pub const fn decoded_bytes(&self) -> u64 {
        self.decoded_bytes
    }

    /// Builds final [`HttpTransactionMetrics`] after the stream completes or terminates.
    #[must_use]
    pub fn finish_metrics(&self) -> HttpTransactionMetrics {
        self.metrics
            .finish(self.wire_bytes, self.decoded_bytes, false)
    }

    /// Reads the next chunk of decoded response bytes into `buf` (returns `Ok(0)` at EOF).
    ///
    /// Never allocates more than the caller's slice (for uncompressed streams) or the current
    /// compressed chunk's decompressed expansion.
    pub fn read_chunk(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        if buf.is_empty() {
            return Ok(0);
        }
        if !self.read_started {
            self.read_started = true;
            self.metrics.mark_body_read_start();
        }
        if self.encoding == ContentEncoding::Identity {
            if self.eof_reached {
                return Ok(0);
            }
            let n = self.read_raw_wire(buf)?;
            if n == 0 {
                self.eof_reached = true;
                self.metrics.mark_body_read_end();
                self.return_conn_to_pool();
                return Ok(0);
            }
            self.decoded_bytes = self.decoded_bytes.saturating_add(n as u64);
            if let Some(cap) = self.max_output_bytes
                && self.decoded_bytes > cap
            {
                return Err(HttpError::ResponseTooLarge {
                    size: usize::try_from(self.decoded_bytes).unwrap_or(usize::MAX),
                    limit: usize::try_from(cap).unwrap_or(usize::MAX),
                });
            }
            return Ok(n);
        }

        // Compressed streaming path: drain buffered decoded bytes first, then feed raw wire chunks.
        loop {
            if let Some(out) = self.take_decoded_bytes(buf) {
                return Ok(out);
            }
            if self.eof_reached {
                return Ok(0);
            }
            let mut raw = [0u8; 4096];
            let n = self.read_raw_wire(&mut raw)?;
            if n == 0 {
                self.finish_decoder()?;
                self.eof_reached = true;
                self.metrics.mark_body_read_end();
                self.return_conn_to_pool();
                if let Some(out) = self.take_decoded_bytes(buf) {
                    return Ok(out);
                }
                return Ok(0);
            }
            self.feed_decoder(&raw[..n])?;
        }
    }

    fn take_decoded_bytes(&mut self, dst: &mut [u8]) -> Option<usize> {
        let dec = self.decoder.as_mut()?;
        let inner = match dec {
            StreamDecoder::Gzip(d) => d.get_mut(),
            StreamDecoder::Deflate(d) => d.get_mut(),
            StreamDecoder::Brotli(d) => d.get_mut(),
        };
        if inner.is_empty() {
            return None;
        }
        let n = dst.len().min(inner.len());
        dst[..n].copy_from_slice(&inner[..n]);
        inner.drain(..n);
        self.decoded_bytes = self.decoded_bytes.saturating_add(n as u64);
        Some(n)
    }

    fn feed_decoder(&mut self, raw: &[u8]) -> Result<(), HttpError> {
        use std::io::Write as _;
        let Some(dec) = self.decoder.as_mut() else {
            return Ok(());
        };
        let res = match dec {
            StreamDecoder::Gzip(d) => d.write_all(raw),
            StreamDecoder::Deflate(d) => d.write_all(raw),
            StreamDecoder::Brotli(d) => d.write_all(raw),
        };
        res.map_err(|e| HttpError::Decompression(e.to_string()))?;
        let buffered_len = match dec {
            StreamDecoder::Gzip(d) => d.get_ref().len(),
            StreamDecoder::Deflate(d) => d.get_ref().len(),
            StreamDecoder::Brotli(d) => d.get_ref().len(),
        };
        if let Some(cap) = self.max_output_bytes {
            let projected = self.decoded_bytes.saturating_add(buffered_len as u64);
            if projected > cap {
                return Err(HttpError::ResponseTooLarge {
                    size: usize::try_from(projected).unwrap_or(usize::MAX),
                    limit: usize::try_from(cap).unwrap_or(usize::MAX),
                });
            }
        }
        Ok(())
    }

    fn finish_decoder(&mut self) -> Result<(), HttpError> {
        use std::io::Write as _;
        let Some(dec) = self.decoder.as_mut() else {
            return Ok(());
        };
        let res = match dec {
            StreamDecoder::Gzip(d) => d.try_finish(),
            StreamDecoder::Deflate(d) => d.try_finish(),
            StreamDecoder::Brotli(d) => d.flush(),
        };
        res.map_err(|e| HttpError::Decompression(e.to_string()))
    }

    fn read_raw_wire(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        check_cancel_or_deadline(&self.cancel, self.deadline)?;
        let Some(conn) = self.conn.as_mut() else {
            return Ok(0);
        };
        match self.framing {
            BodyFraming::Empty => Ok(0),
            BodyFraming::Fixed(_) => {
                if self.remaining_fixed == 0 {
                    return Ok(0);
                }
                let want = buf.len().min(usize::try_from(self.remaining_fixed).unwrap_or(usize::MAX));
                let n = read_slice_interruptible(
                    &mut conn.reader,
                    &mut buf[..want],
                    &self.cancel,
                    self.deadline,
                    self.read_timeout,
                )?;
                if n == 0 {
                    return Err(HttpError::MalformedResponse(
                        "unexpected EOF before Content-Length bytes received".into(),
                    ));
                }
                self.remaining_fixed -= n as u64;
                self.wire_bytes = self.wire_bytes.saturating_add(n as u64);
                Ok(n)
            }
            BodyFraming::UntilEof => {
                let n = read_slice_interruptible(
                    &mut conn.reader,
                    buf,
                    &self.cancel,
                    self.deadline,
                    self.read_timeout,
                )?;
                self.wire_bytes = self.wire_bytes.saturating_add(n as u64);
                Ok(n)
            }
            BodyFraming::Chunked => {
                if self.chunk_done {
                    return Ok(0);
                }
                while self.chunk_remaining == 0 {
                    let size = read_chunk_size_interruptible(
                        &mut conn.reader,
                        &self.cancel,
                        self.deadline,
                        self.read_timeout,
                    )?;
                    if size == 0 {
                        consume_chunk_trailers_interruptible(
                            &mut conn.reader,
                            &self.cancel,
                            self.deadline,
                            self.read_timeout,
                        )?;
                        self.chunk_done = true;
                        return Ok(0);
                    }
                    self.chunk_remaining = size;
                }
                let want = buf.len().min(self.chunk_remaining);
                let n = read_slice_interruptible(
                    &mut conn.reader,
                    &mut buf[..want],
                    &self.cancel,
                    self.deadline,
                    self.read_timeout,
                )?;
                if n == 0 {
                    return Err(HttpError::MalformedResponse(
                        "unexpected EOF inside HTTP chunk payload".into(),
                    ));
                }
                self.chunk_remaining -= n;
                self.wire_bytes = self.wire_bytes.saturating_add(n as u64);
                if self.chunk_remaining == 0 {
                    consume_crlf_interruptible(
                        &mut conn.reader,
                        &self.cancel,
                        self.deadline,
                        self.read_timeout,
                    )?;
                }
                Ok(n)
            }
        }
    }

    fn return_conn_to_pool(&mut self) {
        if !self.keep_alive || matches!(self.framing, BodyFraming::UntilEof) {
            self.conn = None;
            return;
        }
        if let (Some(conn), Some((pool, key))) = (self.conn.take(), self.pool.take()) {
            pool.put(key, conn);
        }
    }
}

impl Read for HttpResponseStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_chunk(buf).map_err(wrap_http_io_err)
    }
}

fn read_slice_interruptible<R: Read>(
    reader: &mut R,
    buf: &mut [u8],
    cancel: &AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
) -> Result<usize, HttpError> {
    let op_start = read_timeout.map(|_| Instant::now());
    loop {
        check_cancel_or_deadline(cancel, deadline)?;
        if let (Some(rt), Some(start)) = (read_timeout, op_start)
            && Instant::now().saturating_duration_since(start) >= rt
        {
            return Err(HttpError::Timeout("HTTP read timeout exceeded".into()));
        }
        match reader.read(buf) {
            Ok(n) => return Ok(n),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                if let Some(http_err) = downcast_http_io_err(&err) {
                    return Err(http_err);
                }
                continue;
            }
            Err(err) => return Err(map_io_err(err, cancel, deadline)),
        }
    }
}

fn read_exact_interruptible<R: Read>(
    reader: &mut R,
    mut buf: &mut [u8],
    cancel: &AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
) -> Result<(), HttpError> {
    while !buf.is_empty() {
        let n = read_slice_interruptible(reader, buf, cancel, deadline, read_timeout)?;
        if n == 0 {
            return Err(HttpError::MalformedResponse(
                "unexpected EOF while reading HTTP response framing".into(),
            ));
        }
        buf = &mut buf[n..];
    }
    Ok(())
}

fn read_line_interruptible<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_len: usize,
    cancel: &AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
) -> Result<usize, HttpError> {
    struct RetryBuf<'a, R> {
        inner: &'a mut R,
        cancel: &'a AtomicBool,
        deadline: Instant,
        read_timeout: Option<Duration>,
    }
    impl<R: Read> Read for RetryBuf<'_, R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            read_slice_interruptible(self.inner, buf, self.cancel, self.deadline, self.read_timeout)
                .map_err(wrap_http_io_err)
        }
    }
    impl<R: BufRead> BufRead for RetryBuf<'_, R> {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            let op_start = self.read_timeout.map(|_| Instant::now());
            loop {
                check_cancel_or_deadline(self.cancel, self.deadline).map_err(wrap_http_io_err)?;
                if let (Some(rt), Some(start)) = (self.read_timeout, op_start)
                    && Instant::now().saturating_duration_since(start) >= rt
                {
                    return Err(wrap_http_io_err(HttpError::Timeout(
                        "HTTP read timeout exceeded".into(),
                    )));
                }
                // Work around NLL borrow limitation with explicit unsafe lifetime cast? No —
                // use a clean probe via `inner.fill_buf()` only once ready:
                let retry = match self.inner.fill_buf() {
                    Ok(slice) => return Ok(unsafe { core::mem::transmute::<&[u8], &[u8]>(slice) }),
                    Err(err)
                        if matches!(
                            err.kind(),
                            io::ErrorKind::TimedOut
                                | io::ErrorKind::WouldBlock
                                | io::ErrorKind::Interrupted
                        ) =>
                    {
                        true
                    }
                    Err(err) => return Err(err),
                };
                if !retry {
                    unreachable!()
                }
            }
        }
        fn consume(&mut self, amt: usize) {
            self.inner.consume(amt);
        }
    }
    let mut wrapped = RetryBuf {
        inner: reader,
        cancel,
        deadline,
        read_timeout,
    };
    read_line_bounded(&mut wrapped, out, max_len, cancel, deadline)
}

fn read_chunk_size_interruptible<R: BufRead>(
    reader: &mut R,
    cancel: &AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
) -> Result<usize, HttpError> {
    let mut line = Vec::with_capacity(32);
    let n = read_line_interruptible(reader, &mut line, 1024, cancel, deadline, read_timeout)?;
    if n == 0 {
        return Err(HttpError::MalformedResponse(
            "unexpected EOF reading HTTP chunk size".into(),
        ));
    }
    let line_str = core::str::from_utf8(trim_crlf(&line))
        .map_err(|_| HttpError::MalformedResponse("non-UTF-8 HTTP chunk size line".into()))?;
    let hex = line_str.split(';').next().unwrap_or("").trim();
    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(HttpError::MalformedResponse(format!(
            "invalid HTTP chunk size '{hex}'"
        )));
    }
    usize::from_str_radix(hex, 16)
        .map_err(|_| HttpError::MalformedResponse(format!("invalid HTTP chunk size '{hex}'")))
}

fn consume_crlf_interruptible<R: Read>(
    reader: &mut R,
    cancel: &AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
) -> Result<(), HttpError> {
    let mut crlf = [0u8; 2];
    read_exact_interruptible(reader, &mut crlf, cancel, deadline, read_timeout)?;
    if crlf != *b"\r\n" {
        return Err(HttpError::MalformedResponse(
            "missing CRLF terminator after HTTP chunk".into(),
        ));
    }
    Ok(())
}

fn consume_chunk_trailers_interruptible<R: BufRead>(
    reader: &mut R,
    cancel: &AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
) -> Result<(), HttpError> {
    let mut line = Vec::with_capacity(64);
    for _ in 0..=MAX_RESPONSE_HEADERS {
        line.clear();
        let n = read_line_interruptible(
            reader,
            &mut line,
            MAX_HEADER_LINE_BYTES,
            cancel,
            deadline,
            read_timeout,
        )?;
        if n == 0 {
            return Err(HttpError::MalformedResponse(
                "unexpected EOF in HTTP chunked trailers".into(),
            ));
        }
        if trim_crlf(&line).is_empty() {
            return Ok(());
        }
    }
    Err(HttpError::MalformedResponse(
        "too many HTTP chunked trailer headers".into(),
    ))
}
