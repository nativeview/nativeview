//! Bounded HTTP/1.1 request/response framing, keep-alive head parsing, and `CancellableStream`.

mod response;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::pool::TransportStream;
use crate::session::metrics::{MetricsTracker, elapsed_u32};
use crate::spec::{HttpHeader, HttpMethod, HttpProtocol};
use crate::streaming::body::PreparedBody;
use crate::url::{ParsedUrl, validate_header_name, validate_header_value};

pub(crate) use response::{classify_response_body, exchange_http1_buffered, read_response_head};

/// Parsed HTTP/1.1 response head before reading the body.
pub(crate) struct ParsedResponseHead {
    pub status: u16,
    pub protocol: HttpProtocol,
    pub headers: Vec<HttpHeader>,
    pub location: Option<String>,
    pub content_length: Option<u64>,
    pub chunked: bool,
    pub keep_alive: bool,
    pub content_encodings: Vec<String>,
    pub auto_decompress: bool,
}

/// Raw single-hop HTTP/1.1 response decoded from a connected stream.
pub(crate) struct RawResponse {
    pub status: u16,
    pub protocol: HttpProtocol,
    pub headers: Vec<HttpHeader>,
    pub location: Option<String>,
    pub body: Vec<u8>,
    pub keep_alive: bool,
    pub response_wire_bytes: u64,
}

/// Parameters controlling a single HTTP/1.1 hop exchange.
pub(crate) struct ExchangeParams<'a> {
    pub method_str: &'a str,
    pub is_head: bool,
    pub parsed: &'a ParsedUrl,
    pub headers: &'a [HttpHeader],
    pub body: &'a PreparedBody<'a>,
    pub user_agent: &'a str,
    pub accept_compressed: bool,
    pub follow_redirects: bool,
    pub keep_alive: bool,
    pub max_bytes: usize,
    pub deadline: Instant,
    pub read_timeout: Option<Duration>,
    pub cancel: &'a AtomicBool,
}

/// Wraps a `Read + Write` stream with a short socket timeout slice so cooperative cancellation,
/// per-operation read timeouts, and total request deadlines interrupt stalled reads/writes cleanly.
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
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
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
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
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

/// Validates an RFC 9110 HTTP method token (non-empty ASCII tchar).
pub(crate) fn validate_method_token(method: &str) -> Result<(), HttpError> {
    validate_header_name(method)
        .map_err(|_| HttpError::InvalidRequest(format!("invalid HTTP method token '{method}'")))
}

/// Returns `true` when `method_str` is idempotent and safe to retry once on a stale pooled socket.
#[must_use]
pub(crate) fn is_idempotent_method(method_str: &str) -> bool {
    method_str.eq_ignore_ascii_case("GET")
        || method_str.eq_ignore_ascii_case("HEAD")
        || method_str.eq_ignore_ascii_case("OPTIONS")
        || method_str.eq_ignore_ascii_case("PUT")
        || method_str.eq_ignore_ascii_case("DELETE")
}

#[inline]
pub(crate) fn check_cancel_or_deadline(
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(), HttpError> {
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
    let mut has_content_type = false;
    for h in params.headers {
        validate_header_name(&h.name)?;
        validate_header_value(&h.value)?;
        if h.name.eq_ignore_ascii_case("user-agent") {
            has_user_agent = true;
        } else if h.name.eq_ignore_ascii_case("accept-encoding") {
            has_accept_encoding = true;
        } else if h.name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
    }

    let _ = write!(
        out,
        "{} {} HTTP/1.1\r\nHost: {}\r\n",
        params.method_str, params.parsed.path_and_query, params.parsed.host_header
    );

    if !has_user_agent && !params.user_agent.is_empty() {
        validate_header_value(params.user_agent)?;
        let _ = write!(out, "User-Agent: {}\r\n", params.user_agent);
    }

    let auto_decompress = params.accept_compressed && !has_accept_encoding;
    if auto_decompress {
        out.extend_from_slice(b"Accept-Encoding: br, gzip, deflate\r\n");
    }

    if !has_content_type
        && let Some(auto_ct) = params.body.auto_content_type()
    {
        let _ = write!(out, "Content-Type: {auto_ct}\r\n");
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

    if params.body.is_chunked() {
        out.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
    } else if let Some(len) = params.body.content_length() {
        let method_expects_length = params.method_str.eq_ignore_ascii_case(HttpMethod::Post.as_str())
            || params.method_str.eq_ignore_ascii_case(HttpMethod::Put.as_str())
            || params.method_str.eq_ignore_ascii_case(HttpMethod::Patch.as_str());
        if len > 0 || method_expects_length {
            let _ = write!(out, "Content-Length: {len}\r\n");
        }
    }

    if params.keep_alive {
        out.extend_from_slice(b"Connection: keep-alive\r\n\r\n");
    } else {
        out.extend_from_slice(b"Connection: close\r\n\r\n");
    }
    Ok(auto_decompress)
}

/// Sends the HTTP/1.1 request head + body over `reader.get_mut()` and reads the response head.
pub(crate) fn send_and_read_head(
    reader: &mut BufReader<TransportStream>,
    params: &ExchangeParams<'_>,
    metrics: &mut MetricsTracker,
    mut on_upload_progress: Option<&mut dyn FnMut(u64, Option<u64>)>,
) -> Result<ParsedResponseHead, HttpError> {
    check_cancel_or_deadline(params.cancel, params.deadline)?;

    let total_body_len = params.body.content_length();
    let inline_coalesce = match params.body {
        PreparedBody::Bytes(b) if !b.is_empty() && b.len() <= 4096 => Some(*b),
        _ => None,
    };

    let mut head = Vec::with_capacity(256 + inline_coalesce.map_or(0, <[u8]>::len));
    let auto_decompress = encode_request_head(params, &mut head)?;
    if let Some(inline) = inline_coalesce {
        head.extend_from_slice(inline);
    }

    let send_start = Instant::now();
    let mut wire_sent = head.len() as u64;
    {
        let mut cancel_w = CancellableStream::new(
            reader.get_mut(),
            params.deadline,
            params.read_timeout,
            params.cancel,
        );
        cancel_w
            .write_all(&head)
            .map_err(|e| map_io_err(e, params.cancel, params.deadline))?;
        if inline_coalesce.is_some() {
            if let Some(cb) = on_upload_progress.as_mut() {
                cb(total_body_len.unwrap_or(0), total_body_len);
            }
        } else {
            let has_progress = on_upload_progress.is_some();
            let mut progress_cb = |written: u64| {
                if let Some(cb) = on_upload_progress.as_mut() {
                    cb(written, total_body_len);
                }
            };
            let body_written = params.body.write_to(
                &mut cancel_w,
                params.cancel,
                params.deadline,
                if has_progress {
                    Some(&mut progress_cb)
                } else {
                    None
                },
            )?;
            wire_sent = wire_sent.saturating_add(body_written);
        }
        cancel_w
            .flush()
            .map_err(|e| map_io_err(e, params.cancel, params.deadline))?;
    }
    metrics.add_request_send_ms(elapsed_u32(send_start));
    metrics.add_request_wire_bytes(wire_sent);

    read_response_head(reader, params, auto_decompress, metrics)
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
