//! HTTP/1.1 response head parser, body framing classifier, and buffered exchange driver.

use std::io::{self, BufRead, BufReader, Read};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::error::HttpError;
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};
use crate::pool::TransportStream;
use crate::session::metrics::MetricsTracker;
use crate::spec::{HttpHeader, HttpProtocol};
use crate::stream::{ContentEncoding, parse_content_encoding, read_and_decode_body};
use crate::streaming::reader::BodyFraming;

use super::{
    ExchangeParams, ParsedResponseHead, RawResponse, check_cancel_or_deadline,
    downcast_http_io_err, read_line_bounded, send_and_read_head, trim_crlf, wrap_http_io_err,
};

/// Maximum number of interim `1xx` responses tolerated before the final `>= 200` status.
const MAX_INTERIM_RESPONSES: usize = 8;

/// Reads and validates an HTTP/1.1 response status line and headers, skipping `1xx` interim frames.
pub(crate) fn read_response_head(
    reader: &mut BufReader<TransportStream>,
    params: &ExchangeParams<'_>,
    auto_decompress: bool,
    metrics: &mut MetricsTracker,
) -> Result<ParsedResponseHead, HttpError> {
    let mut line = Vec::with_capacity(256);
    let mut interim_count = 0usize;

    loop {
        line.clear();
        let n = read_line_interruptible_conn(
            reader,
            &mut line,
            MAX_HEADER_LINE_BYTES,
            params.cancel,
            params.deadline,
            params.read_timeout,
        )?;
        if n == 0 {
            return Err(HttpError::MalformedResponse("empty HTTP response".into()));
        }
        metrics.mark_ttfb();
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
        let protocol = if version == "HTTP/1.1" {
            HttpProtocol::Http11
        } else if version == "HTTP/1.0" {
            HttpProtocol::Http10
        } else if version.starts_with("HTTP/1.") {
            HttpProtocol::Http11
        } else {
            return Err(HttpError::MalformedResponse(format!(
                "unsupported HTTP version '{version}'"
            )));
        };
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
        let mut content_length: Option<u64> = None;
        let mut chunked = false;
        let mut location: Option<String> = None;
        let mut content_encodings: Vec<String> = Vec::new();
        let mut conn_close = false;
        let mut conn_keep_alive = false;
        let mut saw_terminator = false;

        for _ in 0..=MAX_RESPONSE_HEADERS {
            line.clear();
            let read = read_line_interruptible_conn(
                reader,
                &mut line,
                MAX_HEADER_LINE_BYTES,
                params.cancel,
                params.deadline,
                params.read_timeout,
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
                let parsed_len = val.parse::<u64>().map_err(|_| {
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
            } else if name.eq_ignore_ascii_case("connection") {
                for tok in val.split(',') {
                    let t = tok.trim();
                    if t.eq_ignore_ascii_case("close") {
                        conn_close = true;
                    } else if t.eq_ignore_ascii_case("keep-alive") {
                        conn_keep_alive = true;
                    }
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

        if (100..200).contains(&status) {
            interim_count += 1;
            if interim_count > MAX_INTERIM_RESPONSES {
                return Err(HttpError::MalformedResponse(format!(
                    "too many 1xx interim HTTP responses (limit {MAX_INTERIM_RESPONSES})"
                )));
            }
            continue;
        }

        let keep_alive = if !params.keep_alive || conn_close {
            false
        } else if protocol == HttpProtocol::Http10 {
            conn_keep_alive
        } else {
            true
        };
        metrics.set_protocol(protocol);

        return Ok(ParsedResponseHead {
            status,
            protocol,
            headers,
            location,
            content_length,
            chunked,
            keep_alive,
            content_encodings,
            auto_decompress,
        });
    }
}

/// Resolves [`BodyFraming`] and [`ContentEncoding`] for a parsed response head.
pub(crate) fn classify_response_body(
    head: &ParsedResponseHead,
    is_head_method: bool,
    will_follow_redirect: bool,
) -> Result<(BodyFraming, ContentEncoding), HttpError> {
    let no_body = is_head_method || matches!(head.status, 204 | 304) || will_follow_redirect;
    if no_body {
        return Ok((BodyFraming::Empty, ContentEncoding::Identity));
    }
    let encoding = if head.auto_decompress {
        if head.content_encodings.len() > 1 {
            return Err(HttpError::Decompression(
                "duplicate Content-Encoding headers are not supported".into(),
            ));
        }
        parse_content_encoding(head.content_encodings.first().map(String::as_str))?
    } else {
        ContentEncoding::Identity
    };
    let framing = if head.chunked {
        BodyFraming::Chunked
    } else if let Some(len) = head.content_length {
        BodyFraming::Fixed(len)
    } else {
        BodyFraming::UntilEof
    };
    Ok((framing, encoding))
}

/// Executes one buffered HTTP/1.1 exchange on a pooled `BufReader<TransportStream>`.
pub(crate) fn exchange_http1_buffered(
    reader: &mut BufReader<TransportStream>,
    params: &ExchangeParams<'_>,
    metrics: &mut MetricsTracker,
    on_upload_progress: Option<&mut dyn FnMut(u64, Option<u64>)>,
) -> Result<RawResponse, HttpError> {
    let mut head = send_and_read_head(reader, params, metrics, on_upload_progress)?;
    let will_follow_redirect =
        params.follow_redirects && matches!(head.status, 301 | 302 | 303 | 307 | 308);

    // For a 3xx redirect that we are about to follow, only keep the socket alive if the
    // server sent Content-Length: 0; otherwise close to avoid leaving unread redirect body bytes.
    let mut keep_alive = head.keep_alive;
    let skip_body = params.is_head || matches!(head.status, 204 | 304) || will_follow_redirect;
    if will_follow_redirect && (head.chunked || head.content_length != Some(0)) {
        keep_alive = false;
    }

    let (body, wire_bytes) = if skip_body {
        (Vec::new(), 0u64)
    } else {
        let (_, encoding) = classify_response_body(&head, params.is_head, false)?;
        if !head.chunked && head.content_length.is_none() {
            keep_alive = false;
        }
        let raw_cap = match encoding {
            ContentEncoding::Identity => params.max_bytes,
            _ => params.max_bytes.saturating_add(64 * 1024),
        };
        let cl_usize = head
            .content_length
            .map(|n| usize::try_from(n).unwrap_or(usize::MAX));
        if !head.chunked
            && let Some(len) = cl_usize
            && len > raw_cap
        {
            return Err(HttpError::ResponseTooLarge {
                size: len,
                limit: params.max_bytes,
            });
        }
        metrics.mark_body_read_start();
        let mut cancel_buf = RetryBufReader {
            inner: reader,
            cancel: params.cancel,
            deadline: params.deadline,
            read_timeout: params.read_timeout,
            wire_read: 0,
        };
        let decoded = read_and_decode_body(
            &mut cancel_buf,
            head.chunked,
            cl_usize,
            encoding,
            raw_cap,
            params.max_bytes,
            params.cancel,
            params.deadline,
        )?;
        let raw_read = cancel_buf.wire_read;
        metrics.mark_body_read_end();
        if encoding != ContentEncoding::Identity {
            head.headers.retain(|h| {
                !h.name.eq_ignore_ascii_case("content-encoding")
                    && !h.name.eq_ignore_ascii_case("content-length")
            });
        }
        (decoded, raw_read)
    };

    Ok(RawResponse {
        status: head.status,
        protocol: head.protocol,
        headers: head.headers,
        location: head.location,
        body,
        keep_alive,
        response_wire_bytes: wire_bytes,
    })
}

struct RetryBufReader<'a, R> {
    inner: &'a mut R,
    cancel: &'a AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
    wire_read: u64,
}

impl<R: Read> Read for RetryBufReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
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
            match self.inner.read(buf) {
                Ok(n) => {
                    self.wire_read = self.wire_read.saturating_add(n as u64);
                    return Ok(n);
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    if let Some(http_err) = downcast_http_io_err(&err) {
                        return Err(wrap_http_io_err(http_err));
                    }
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl<R: BufRead> BufRead for RetryBufReader<'_, R> {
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
            let retry = match self.inner.fill_buf() {
                Ok(slice) => {
                    // SAFETY: Polonius borrow-checker workaround; `slice` borrows from `self.inner`
                    // and we return immediately on `Ok`.
                    return Ok(unsafe { core::mem::transmute::<&[u8], &[u8]>(slice) });
                }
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
        self.wire_read = self.wire_read.saturating_add(amt as u64);
        self.inner.consume(amt);
    }
}

fn read_line_interruptible_conn(
    reader: &mut BufReader<TransportStream>,
    out: &mut Vec<u8>,
    max_len: usize,
    cancel: &AtomicBool,
    deadline: Instant,
    read_timeout: Option<Duration>,
) -> Result<usize, HttpError> {
    let mut wrapped = RetryBufReader {
        inner: reader,
        cancel,
        deadline,
        read_timeout,
        wire_read: 0,
    };
    read_line_bounded(&mut wrapped, out, max_len, cancel, deadline)
}
