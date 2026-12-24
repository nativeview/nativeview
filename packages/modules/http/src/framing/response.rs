//! HTTP/1.1 response head parser, body framing classifier, and buffered exchange driver.

use std::io::{BufRead, BufReader, Read};

use crate::error::HttpError;
use crate::policy::{MAX_HEADER_LINE_BYTES, MAX_RESPONSE_HEADERS};
use crate::pool::TransportStream;
use crate::session::metrics::MetricsTracker;
use crate::spec::{HttpHeader, HttpProtocol};

use super::decode::{ContentEncoding, Decoder, parse_content_encoding};
use super::wire::{
    BodyFraming, BodyRead, BodyState, COMPRESSED_BODY_SLACK_BYTES, RawCap, WireRead,
};
use super::{ExchangeParams, ParsedResponseHead, RawResponse, send_and_read_head, trim_crlf};

/// Maximum number of interim `1xx` responses tolerated before the final `>= 200` status.
const MAX_INTERIM_RESPONSES: usize = 8;

/// Reads and validates an HTTP/1.1 response status line and headers, skipping `1xx` interim frames.
pub(crate) fn read_response_head<R: BufRead>(
    reader: &mut R,
    params: &ExchangeParams<'_>,
    auto_decompress: bool,
    metrics: &mut MetricsTracker,
) -> Result<ParsedResponseHead, HttpError> {
    let mut line = Vec::with_capacity(256);
    let mut interim_count = 0usize;

    loop {
        line.clear();
        let n = params
            .guard
            .read_line(reader, &mut line, MAX_HEADER_LINE_BYTES)?;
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
            let read = params
                .guard
                .read_line(reader, &mut line, MAX_HEADER_LINE_BYTES)?;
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

        // RFC 9112 §6.3: receiving both Transfer-Encoding: chunked and Content-Length is a
        // framing smuggling vector; always close the connection afterward instead of pooling it.
        let dual_te_cl = chunked && content_length.is_some();
        let keep_alive = if !params.keep_alive || conn_close || dual_te_cl {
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
    let head = send_and_read_head(reader, params, metrics, on_upload_progress)?;
    read_body(reader, head, params, metrics)
}

/// Reads the body that belongs to `head` into memory.
pub(crate) fn read_body<R: WireRead>(
    reader: &mut R,
    mut head: ParsedResponseHead,
    params: &ExchangeParams<'_>,
    metrics: &mut MetricsTracker,
) -> Result<RawResponse, HttpError> {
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
        let (framing, encoding) = classify_response_body(&head, params.is_head, false)?;
        let raw_cap = match encoding {
            ContentEncoding::Identity => params.max_bytes as u64,
            _ => (params.max_bytes as u64).saturating_add(COMPRESSED_BODY_SLACK_BYTES),
        };
        if let BodyFraming::Fixed(len) = framing
            && len > raw_cap
        {
            return Err(HttpError::ResponseTooLarge {
                size: usize::try_from(len).unwrap_or(usize::MAX),
                limit: params.max_bytes,
            });
        }
        metrics.mark_body_read_start();
        let mut decoder = Decoder::new(
            encoding,
            BodyRead {
                state: BodyState::new(
                    framing,
                    Some(RawCap {
                        cap: raw_cap,
                        report_limit: params.max_bytes,
                    }),
                ),
                reader,
                guard: params.guard,
            },
        );
        let decoded = read_to_cap(&mut decoder, params.max_bytes)?;
        let raw = decoder.get_mut();
        keep_alive &= raw.finish();
        let raw_read = raw.state.wire_bytes();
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

fn read_to_cap<R: Read>(decoder: &mut Decoder<R>, max_bytes: usize) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    let mut scratch = [0u8; 8192];
    loop {
        let n = decoder.read_decoded(&mut scratch)?;
        if n == 0 {
            return Ok(out);
        }
        let size = out.len().saturating_add(n);
        if size > max_bytes {
            return Err(HttpError::ResponseTooLarge {
                size,
                limit: max_bytes,
            });
        }
        out.extend_from_slice(&scratch[..n]);
    }
}
