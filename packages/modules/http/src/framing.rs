//! Bounded HTTP/1.1 request/response framing and `CancellableStream` wrapper.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};
use crate::spec::{HttpHeader, HttpMethod};
use crate::stream::{
    ContentEncoding, parse_content_encoding, read_and_decode_body,
};
use crate::url::{ParsedUrl, validate_header_name, validate_header_value};

/// Maximum number of interim `1xx` responses tolerated before the final `>= 200` status.
const MAX_INTERIM_RESPONSES: usize = 8;

/// Raw single-hop HTTP/1.1 response decoded from a connected stream.
pub(crate) struct RawResponse {
    pub status: u16,
    pub headers: Vec<HttpHeader>,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// Parameters controlling a single HTTP/1.1 hop exchange.
pub(crate) struct ExchangeParams<'a> {
    pub method: HttpMethod,
    pub parsed: &'a ParsedUrl,
    pub headers: &'a [HttpHeader],
    pub body: &'a [u8],
    pub user_agent: &'a str,
    pub accept_compressed: bool,
    pub follow_redirects: bool,
    pub max_bytes: usize,
    pub deadline: Instant,
    pub cancel: &'a AtomicBool,
}

/// Wraps a `Read + Write` stream with a short socket timeout slice so cooperative cancellation,
/// per-operation read timeouts, and total request deadlines interrupt stalled reads/writes cleanly
/// (including underneath `rustls`).
pub(crate) struct CancellableStream<'a, S> {
    inner: S,
    deadline: Instant,
    read_timeout: Option<Duration>,
    cancel: &'a AtomicBool,
}

impl<'a, S> CancellableStream<'a, S> {
    pub(crate) fn new(
        inner: S,
        deadline: Instant,
        read_timeout: Option<Duration>,
        cancel: &'a AtomicBool,
    ) -> Self {
        Self {
            inner,
            deadline,
            read_timeout,
            cancel,
        }
    }
}

impl<S: Read> Read for CancellableStream<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let op_start = self.read_timeout.map(|_| Instant::now());
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(wrap_http_io_err(HttpError::Cancelled));
            }
            let now = Instant::now();
            if now >= self.deadline {
                return Err(wrap_http_io_err(HttpError::Timeout(
                    "HTTP request deadline exceeded".into(),
                )));
            }
            if let (Some(rt), Some(start)) = (self.read_timeout, op_start)
                && now.saturating_duration_since(start) >= rt
            {
                return Err(wrap_http_io_err(HttpError::Timeout(
                    "HTTP read timeout exceeded".into(),
                )));
            }
            match self.inner.read(buf) {
                Ok(n) => return Ok(n),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    if self.cancel.load(Ordering::Acquire) {
                        return Err(wrap_http_io_err(HttpError::Cancelled));
                    }
                    let now = Instant::now();
                    if now >= self.deadline {
                        return Err(wrap_http_io_err(HttpError::Timeout(err.to_string())));
                    }
                    if let (Some(rt), Some(start)) = (self.read_timeout, op_start)
                        && now.saturating_duration_since(start) >= rt
                    {
                        return Err(wrap_http_io_err(HttpError::Timeout(
                            "HTTP read timeout exceeded".into(),
                        )));
                    }
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl<S: Write> Write for CancellableStream<'_, S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(wrap_http_io_err(HttpError::Cancelled));
            }
            if Instant::now() >= self.deadline {
                return Err(wrap_http_io_err(HttpError::Timeout(
                    "HTTP request deadline exceeded".into(),
                )));
            }
            match self.inner.write(buf) {
                Ok(n) => return Ok(n),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    if self.cancel.load(Ordering::Acquire) {
                        return Err(wrap_http_io_err(HttpError::Cancelled));
                    }
                    if Instant::now() >= self.deadline {
                        return Err(wrap_http_io_err(HttpError::Timeout(err.to_string())));
                    }
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(wrap_http_io_err(HttpError::Cancelled));
        }
        self.inner.flush()
    }
}

#[inline]
pub(crate) fn check_cancel_or_deadline(cancel: &AtomicBool, deadline: Instant) -> Result<(), HttpError> {
    if cancel.load(Ordering::Acquire) {
        return Err(HttpError::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(HttpError::Timeout("HTTP request deadline exceeded".into()));
    }
    Ok(())
}

pub(crate) fn map_io_err(err: io::Error, cancel: &AtomicBool, deadline: Instant) -> HttpError {
    if let Some(http_err) = downcast_http_io_err(&err) {
        return http_err;
    }
    if cancel.load(Ordering::Acquire) {
        return HttpError::Cancelled;
    }
    if matches!(err.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
        || Instant::now() >= deadline
    {
        return HttpError::Timeout(err.to_string());
    }
    HttpError::Io(err.to_string())
}

pub(crate) fn wrap_http_io_err(err: HttpError) -> io::Error {
    io::Error::other(err)
}

pub(crate) fn downcast_http_io_err(err: &io::Error) -> Option<HttpError> {
    err.get_ref()
        .and_then(|inner| inner.downcast_ref::<HttpError>())
        .cloned()
}

/// Encodes an HTTP/1.1 request head into `out` after validating every caller header.
pub(crate) fn encode_request_head(
    params: &ExchangeParams<'_>,
    out: &mut Vec<u8>,
) -> Result<bool, HttpError> {
    let mut has_user_agent = false;
    let mut has_accept_encoding = false;
    for h in params.headers {
        validate_header_name(&h.name)?;
        validate_header_value(&h.value)?;
        if h.name.eq_ignore_ascii_case("user-agent") {
            has_user_agent = true;
        } else if h.name.eq_ignore_ascii_case("accept-encoding") {
            has_accept_encoding = true;
        }
    }

    let _ = write!(
        out,
        "{} {} HTTP/1.1\r\nHost: {}\r\n",
        params.method.as_str(),
        params.parsed.path_and_query,
        params.parsed.host_header
    );

    if !has_user_agent && !params.user_agent.is_empty() {
        validate_header_value(params.user_agent)?;
        let _ = write!(out, "User-Agent: {}\r\n", params.user_agent);
    }

    let auto_decompress = params.accept_compressed && !has_accept_encoding;
    if auto_decompress {
        out.extend_from_slice(b"Accept-Encoding: br, gzip, deflate\r\n");
    }

    for h in params.headers {
        // Never allow callers to smuggle conflicting Host / Connection / Transfer-Encoding / Content-Length headers.
        if h.name.eq_ignore_ascii_case("host")
            || h.name.eq_ignore_ascii_case("connection")
            || h.name.eq_ignore_ascii_case("transfer-encoding")
            || h.name.eq_ignore_ascii_case("content-length")
        {
            continue;
        }
        let _ = write!(out, "{}: {}\r\n", h.name, h.value);
    }

    if !params.body.is_empty()
        || matches!(params.method, HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch)
    {
        let _ = write!(out, "Content-Length: {}\r\n", params.body.len());
    }

    out.extend_from_slice(b"Connection: close\r\n\r\n");
    Ok(auto_decompress)
}

/// Executes one HTTP/1.1 request/response exchange on `stream`.
pub(crate) fn exchange_http1<S: Read + Write>(
    mut stream: S,
    params: &ExchangeParams<'_>,
) -> Result<RawResponse, HttpError> {
    check_cancel_or_deadline(params.cancel, params.deadline)?;

    let coalesce = !params.body.is_empty() && params.body.len() <= 4096;
    let mut head = Vec::with_capacity(256 + if coalesce { params.body.len() } else { 0 });
    let auto_decompress = encode_request_head(params, &mut head)?;
    if coalesce {
        head.extend_from_slice(params.body);
    }

    stream
        .write_all(&head)
        .map_err(|e| map_io_err(e, params.cancel, params.deadline))?;
    if !params.body.is_empty() && !coalesce {
        check_cancel_or_deadline(params.cancel, params.deadline)?;
        stream
            .write_all(params.body)
            .map_err(|e| map_io_err(e, params.cancel, params.deadline))?;
    }
    stream
        .flush()
        .map_err(|e| map_io_err(e, params.cancel, params.deadline))?;

    let mut reader = BufReader::new(stream);
    let mut line = Vec::with_capacity(256);

    let (status, mut headers, content_length, chunked, location, content_encodings) = {
        let mut interim_count = 0usize;
        loop {
            line.clear();
            let n = read_line_bounded(
                &mut reader,
                &mut line,
                MAX_HEADER_LINE_BYTES,
                params.cancel,
                params.deadline,
            )?;
            if n == 0 {
                return Err(HttpError::MalformedResponse("empty HTTP response".into()));
            }
            if !line.ends_with(b"\n") {
                return Err(HttpError::MalformedResponse(
                    "truncated HTTP status line before EOF".into(),
                ));
            }
            let status_line = core::str::from_utf8(trim_crlf(&line))
                .map_err(|_| HttpError::MalformedResponse("non-UTF-8 HTTP status line".into()))?;
            let mut parts = status_line.split_whitespace();
            let version = parts
                .next()
                .ok_or_else(|| HttpError::MalformedResponse("missing HTTP version".into()))?;
            if !version.starts_with("HTTP/1.") {
                return Err(HttpError::MalformedResponse(format!(
                    "unsupported HTTP version '{version}'"
                )));
            }
            let status_tok = parts
                .next()
                .ok_or_else(|| HttpError::MalformedResponse("missing HTTP status code".into()))?;
            if status_tok.len() != 3 || !status_tok.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpError::MalformedResponse(format!(
                    "malformed HTTP status code '{status_tok}'"
                )));
            }
            let status = status_tok
                .parse::<u16>()
                .ok()
                .filter(|&code| (100..600).contains(&code))
                .ok_or_else(|| HttpError::MalformedResponse("malformed HTTP status code".into()))?;

            let mut headers = Vec::new();
            let mut content_length: Option<usize> = None;
            let mut chunked = false;
            let mut location: Option<String> = None;
            let mut content_encodings: Vec<String> = Vec::new();
            let mut saw_terminator = false;

            for _ in 0..=MAX_RESPONSE_HEADERS {
                line.clear();
                let read = read_line_bounded(
                    &mut reader,
                    &mut line,
                    MAX_HEADER_LINE_BYTES,
                    params.cancel,
                    params.deadline,
                )?;
                if read == 0 {
                    return Err(HttpError::MalformedResponse(
                        "unexpected EOF before end of HTTP response headers".into(),
                    ));
                }
                if !line.ends_with(b"\n") {
                    return Err(HttpError::MalformedResponse(
                        "truncated HTTP response header line before EOF".into(),
                    ));
                }
                let trimmed = trim_crlf(&line);
                if trimmed.is_empty() {
                    saw_terminator = true;
                    break;
                }
                if headers.len() >= MAX_RESPONSE_HEADERS {
                    return Err(HttpError::MalformedResponse(format!(
                        "HTTP response exceeded {MAX_RESPONSE_HEADERS} headers"
                    )));
                }
                let line_str = core::str::from_utf8(trimmed)
                    .map_err(|_| HttpError::MalformedResponse("non-UTF-8 HTTP header line".into()))?;
                let Some((raw_name, raw_val)) = line_str.split_once(':') else {
                    return Err(HttpError::MalformedResponse(
                        "malformed HTTP header line missing ':'".into(),
                    ));
                };
                let name = raw_name.trim();
                let val = raw_val.trim();

                if name.eq_ignore_ascii_case("content-length") {
                    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(HttpError::MalformedResponse(format!(
                            "invalid Content-Length '{val}'"
                        )));
                    }
                    let parsed_len = val.parse::<usize>().map_err(|_| {
                        HttpError::MalformedResponse(format!("invalid Content-Length '{val}'"))
                    })?;
                    if let Some(prev) = content_length
                        && prev != parsed_len
                    {
                        return Err(HttpError::MalformedResponse(
                            "conflicting duplicate Content-Length headers".into(),
                        ));
                    }
                    content_length = Some(parsed_len);
                } else if name.eq_ignore_ascii_case("transfer-encoding") {
                    let mut saw_coding = false;
                    for raw_tok in val.split(',') {
                        let tok = raw_tok.trim();
                        if tok.is_empty() {
                            continue;
                        }
                        saw_coding = true;
                        if !tok.eq_ignore_ascii_case("chunked") {
                            return Err(HttpError::MalformedResponse(format!(
                                "unsupported Transfer-Encoding '{tok}'"
                            )));
                        }
                        if chunked {
                            return Err(HttpError::MalformedResponse(
                                "duplicate chunked Transfer-Encoding".into(),
                            ));
                        }
                        chunked = true;
                    }
                    if !saw_coding {
                        return Err(HttpError::MalformedResponse(
                            "empty Transfer-Encoding header".into(),
                        ));
                    }
                } else if name.eq_ignore_ascii_case("location") {
                    location = Some(val.to_owned());
                } else if name.eq_ignore_ascii_case("content-encoding") {
                    content_encodings.push(val.to_owned());
                }

                headers.push(HttpHeader {
                    name: name.to_owned(),
                    value: val.to_owned(),
                });
            }

            if !saw_terminator {
                return Err(HttpError::MalformedResponse(format!(
                    "HTTP response exceeded {MAX_RESPONSE_HEADERS} headers without terminator"
                )));
            }

            // RFC 9110 §15.2: skip interim 1xx informational responses (e.g. 100 Continue, 103 Early Hints).
            if (100..200).contains(&status) {
                interim_count += 1;
                if interim_count > MAX_INTERIM_RESPONSES {
                    return Err(HttpError::MalformedResponse(format!(
                        "too many 1xx interim HTTP responses (limit {MAX_INTERIM_RESPONSES})"
                    )));
                }
                continue;
            }

            break (status, headers, content_length, chunked, location, content_encodings);
        }
    };

    let will_follow_redirect =
        params.follow_redirects && matches!(status, 301 | 302 | 303 | 307 | 308);
    let skip_body = params.method == HttpMethod::Head
        || matches!(status, 204 | 304)
        || will_follow_redirect;

    let body = if skip_body {
        Vec::new()
    } else {
        let encoding = if auto_decompress {
            if content_encodings.len() > 1 {
                return Err(HttpError::Decompression(
                    "duplicate Content-Encoding headers are not supported".into(),
                ));
            }
            parse_content_encoding(content_encodings.first().map(String::as_str))?
        } else {
            ContentEncoding::Identity
        };

        let raw_cap = match encoding {
            ContentEncoding::Identity => params.max_bytes,
            _ => params.max_bytes.saturating_add(64 * 1024),
        };
        if !chunked
            && let Some(len) = content_length
            && len > raw_cap
        {
            return Err(HttpError::ResponseTooLarge {
                size: len,
                limit: params.max_bytes,
            });
        }
        let decoded = read_and_decode_body(
            &mut reader,
            chunked,
            content_length,
            encoding,
            raw_cap,
            params.max_bytes,
            params.cancel,
            params.deadline,
        )?;
        if encoding != ContentEncoding::Identity {
            // Strip stale compressed representation headers once auto-decompressed.
            headers.retain(|h| {
                !h.name.eq_ignore_ascii_case("content-encoding")
                    && !h.name.eq_ignore_ascii_case("content-length")
            });
        }
        decoded
    };

    Ok(RawResponse {
        status,
        headers,
        location,
        body,
    })
}

/// Reads a single `\n`-terminated line into `out`, failing cleanly if the line exceeds `max_len`.
pub(crate) fn read_line_bounded<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_len: usize,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<usize, HttpError> {
    let mut total = 0usize;
    loop {
        check_cancel_or_deadline(cancel, deadline)?;
        let avail = reader
            .fill_buf()
            .map_err(|e| map_io_err(e, cancel, deadline))?;
        if avail.is_empty() {
            return Ok(total);
        }
        let nl_pos = avail.iter().position(|&b| b == b'\n');
        let take = nl_pos.map_or(avail.len(), |pos| pos + 1);
        if total.saturating_add(take) > max_len {
            return Err(HttpError::MalformedResponse(format!(
                "HTTP header/status line exceeded {max_len} bytes"
            )));
        }
        out.extend_from_slice(&avail[..take]);
        reader.consume(take);
        total += take;
        if nl_pos.is_some() {
            return Ok(total);
        }
    }
}

#[inline]
pub(crate) fn trim_crlf(mut bytes: &[u8]) -> &[u8] {
    if bytes.ends_with(b"\n") {
        bytes = &bytes[..bytes.len() - 1];
    }
    if bytes.ends_with(b"\r") {
        bytes = &bytes[..bytes.len() - 1];
    }
    bytes
}
