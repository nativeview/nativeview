//! Bounded streaming HTTP/1.1 body readers (`Content-Length`, EOF, `Transfer-Encoding: chunked`)
//! and streaming decompression (`gzip`, `deflate`, `br`) with strict byte caps.

use std::io::{self, BufRead, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::error::HttpError;
use crate::framing::{
    check_cancel_or_deadline, downcast_http_io_err, map_io_err, read_line_bounded, trim_crlf,
    wrap_http_io_err,
};
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};

/// Supported HTTP `Content-Encoding` modes for streaming decompression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContentEncoding {
    Identity,
    Gzip,
    Deflate,
    Brotli,
}

pub(crate) fn parse_content_encoding(raw: Option<&str>) -> Result<ContentEncoding, HttpError> {
    let Some(raw) = raw else {
        return Ok(ContentEncoding::Identity);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("identity") {
        return Ok(ContentEncoding::Identity);
    }
    if trimmed.eq_ignore_ascii_case("gzip") || trimmed.eq_ignore_ascii_case("x-gzip") {
        return Ok(ContentEncoding::Gzip);
    }
    if trimmed.eq_ignore_ascii_case("deflate") {
        return Ok(ContentEncoding::Deflate);
    }
    if trimmed.eq_ignore_ascii_case("br") {
        return Ok(ContentEncoding::Brotli);
    }
    Err(HttpError::Decompression(format!(
        "unsupported Content-Encoding '{trimmed}'"
    )))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn read_and_decode_body<R: BufRead>(
    reader: &mut R,
    chunked: bool,
    content_length: Option<usize>,
    encoding: ContentEncoding,
    raw_cap: usize,
    max_output_bytes: usize,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<u8>, HttpError> {
    if chunked {
        let mut chunked_reader =
            ChunkedReader::new(reader, raw_cap, max_output_bytes, cancel, deadline);
        decode_stream(&mut chunked_reader, encoding, max_output_bytes, cancel, deadline)
    } else if let Some(len) = content_length {
        let mut fixed = FixedReader::new(reader, len, cancel, deadline);
        decode_stream(&mut fixed, encoding, max_output_bytes, cancel, deadline)
    } else {
        let mut bounded =
            BoundedEofReader::new(reader, raw_cap, max_output_bytes, cancel, deadline);
        decode_stream(&mut bounded, encoding, max_output_bytes, cancel, deadline)
    }
}

fn decode_stream<R: Read>(
    raw: &mut R,
    encoding: ContentEncoding,
    max_output_bytes: usize,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<u8>, HttpError> {
    match encoding {
        ContentEncoding::Identity => {
            read_bounded_output(raw, max_output_bytes, cancel, deadline, false)
        }
        ContentEncoding::Gzip => {
            let mut dec = flate2::read::MultiGzDecoder::new(raw);
            read_bounded_output(&mut dec, max_output_bytes, cancel, deadline, true)
        }
        ContentEncoding::Deflate => {
            let mut dec = flate2::read::ZlibDecoder::new(raw);
            read_bounded_output(&mut dec, max_output_bytes, cancel, deadline, true)
        }
        ContentEncoding::Brotli => {
            let mut dec = brotli_decompressor::Decompressor::new(raw, 4096);
            read_bounded_output(&mut dec, max_output_bytes, cancel, deadline, true)
        }
    }
}

fn read_bounded_output<R: Read>(
    reader: &mut R,
    max_output_bytes: usize,
    cancel: &AtomicBool,
    deadline: Instant,
    is_decompression: bool,
) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    let mut scratch = [0u8; 8192];
    loop {
        check_cancel_or_deadline(cancel, deadline)?;
        match reader.read(&mut scratch) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                let next_len = out.len().saturating_add(n);
                if next_len > max_output_bytes {
                    return Err(HttpError::ResponseTooLarge {
                        size: next_len,
                        limit: max_output_bytes,
                    });
                }
                out.extend_from_slice(&scratch[..n]);
            }
            Err(err) => {
                if let Some(http_err) = downcast_http_io_err(&err) {
                    return Err(http_err);
                }
                if cancel.load(Ordering::Acquire) {
                    return Err(HttpError::Cancelled);
                }
                if matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
                    || Instant::now() >= deadline
                {
                    return Err(HttpError::Timeout(err.to_string()));
                }
                if is_decompression {
                    return Err(HttpError::Decompression(err.to_string()));
                }
                return Err(HttpError::Io(err.to_string()));
            }
        }
    }
}

/// Streaming `Content-Length` reader enforcing exact length, cancellation, and deadline.
struct FixedReader<'a, R> {
    inner: &'a mut R,
    remaining: usize,
    cancel: &'a AtomicBool,
    deadline: Instant,
}

impl<'a, R: Read> FixedReader<'a, R> {
    fn new(inner: &'a mut R, remaining: usize, cancel: &'a AtomicBool, deadline: Instant) -> Self {
        Self {
            inner,
            remaining,
            cancel,
            deadline,
        }
    }
}

impl<R: Read> Read for FixedReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Err(e) = check_cancel_or_deadline(self.cancel, self.deadline) {
            return Err(wrap_http_io_err(e));
        }
        if self.remaining == 0 {
            return Ok(0);
        }
        let to_read = buf.len().min(self.remaining);
        let n = self.inner.read(&mut buf[..to_read])?;
        if n == 0 {
            return Err(wrap_http_io_err(HttpError::MalformedResponse(
                "unexpected EOF before Content-Length bytes received".into(),
            )));
        }
        self.remaining -= n;
        Ok(n)
    }
}

/// Streaming EOF-delimited reader enforcing `raw_cap`, cancellation, and deadline.
struct BoundedEofReader<'a, R> {
    inner: &'a mut R,
    read_so_far: usize,
    raw_cap: usize,
    report_limit: usize,
    cancel: &'a AtomicBool,
    deadline: Instant,
}

impl<'a, R: Read> BoundedEofReader<'a, R> {
    fn new(
        inner: &'a mut R,
        raw_cap: usize,
        report_limit: usize,
        cancel: &'a AtomicBool,
        deadline: Instant,
    ) -> Self {
        Self {
            inner,
            read_so_far: 0,
            raw_cap,
            report_limit,
            cancel,
            deadline,
        }
    }
}

impl<R: Read> Read for BoundedEofReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Err(e) = check_cancel_or_deadline(self.cancel, self.deadline) {
            return Err(wrap_http_io_err(e));
        }
        let n = self.inner.read(buf)?;
        if n == 0 {
            return Ok(0);
        }
        self.read_so_far = self.read_so_far.saturating_add(n);
        if self.read_so_far > self.raw_cap {
            return Err(wrap_http_io_err(HttpError::ResponseTooLarge {
                size: self.read_so_far,
                limit: self.report_limit,
            }));
        }
        Ok(n)
    }
}

/// Streaming RFC 9112 `Transfer-Encoding: chunked` reader with raw byte cap, cancellation, and deadline.
struct ChunkedReader<'a, R> {
    inner: &'a mut R,
    chunk_remaining: usize,
    total_raw: usize,
    raw_cap: usize,
    report_limit: usize,
    done: bool,
    cancel: &'a AtomicBool,
    deadline: Instant,
}

impl<'a, R: BufRead> ChunkedReader<'a, R> {
    fn new(
        inner: &'a mut R,
        raw_cap: usize,
        report_limit: usize,
        cancel: &'a AtomicBool,
        deadline: Instant,
    ) -> Self {
        Self {
            inner,
            chunk_remaining: 0,
            total_raw: 0,
            raw_cap,
            report_limit,
            done: false,
            cancel,
            deadline,
        }
    }

    fn read_next_chunk_size(&mut self) -> Result<usize, HttpError> {
        let mut line = Vec::with_capacity(32);
        let n = read_line_bounded(self.inner, &mut line, 1024, self.cancel, self.deadline)?;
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

    fn consume_crlf(&mut self) -> Result<(), HttpError> {
        let mut crlf = [0u8; 2];
        self.inner
            .read_exact(&mut crlf)
            .map_err(|e| map_io_err(e, self.cancel, self.deadline))?;
        if crlf != *b"\r\n" {
            return Err(HttpError::MalformedResponse(
                "missing CRLF terminator after HTTP chunk".into(),
            ));
        }
        Ok(())
    }

    fn consume_trailers(&mut self) -> Result<(), HttpError> {
        let mut line = Vec::with_capacity(64);
        for _ in 0..=MAX_RESPONSE_HEADERS {
            line.clear();
            let n = read_line_bounded(
                self.inner,
                &mut line,
                MAX_HEADER_LINE_BYTES,
                self.cancel,
                self.deadline,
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
}

impl<R: BufRead> Read for ChunkedReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Err(e) = check_cancel_or_deadline(self.cancel, self.deadline) {
            return Err(wrap_http_io_err(e));
        }
        if self.done {
            return Ok(0);
        }
        while self.chunk_remaining == 0 {
            let size = self.read_next_chunk_size().map_err(wrap_http_io_err)?;
            if size == 0 {
                self.consume_trailers().map_err(wrap_http_io_err)?;
                self.done = true;
                return Ok(0);
            }
            let next_total = self.total_raw.saturating_add(size);
            if next_total > self.raw_cap {
                return Err(wrap_http_io_err(HttpError::ResponseTooLarge {
                    size: next_total,
                    limit: self.report_limit,
                }));
            }
            self.chunk_remaining = size;
        }

        let to_read = buf.len().min(self.chunk_remaining);
        let n = self.inner.read(&mut buf[..to_read])?;
        if n == 0 {
            return Err(wrap_http_io_err(HttpError::MalformedResponse(
                "unexpected EOF inside HTTP chunk payload".into(),
            )));
        }
        self.chunk_remaining -= n;
        self.total_raw = self.total_raw.saturating_add(n);
        if self.chunk_remaining == 0 {
            self.consume_crlf().map_err(wrap_http_io_err)?;
        }
        Ok(n)
    }
}
