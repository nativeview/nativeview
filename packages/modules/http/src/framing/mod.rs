//! Bounded HTTP/1.1 request/response framing, keep-alive head parsing, and body decoding.

mod decode;
mod response;
mod wire;

use std::io::{BufReader, Write};
use std::time::Instant;

use crate::error::HttpError;
use crate::pool::TransportStream;
use crate::proxy::{ProxyEndpoint, ProxyProtocol, basic_credentials};
use crate::session::metrics::{MetricsTracker, elapsed_u32};
use crate::spec::{HttpHeader, HttpMethod, HttpProtocol};
use crate::streaming::body::PreparedBody;
use crate::url::{ParsedUrl, validate_header_name, validate_header_value};

pub(crate) use decode::{ContentEncoding, Decoder};
pub(crate) use response::{
    classify_response_body, exchange_http1_buffered, read_body, read_response_head,
};
pub(crate) use wire::{
    BodyFraming, BodyState, COMPRESSED_BODY_SLACK_BYTES, GuardedWriter, IoGuard, RawCap, clamp_len,
    downcast_http_io_err, into_http_err, wrap_http_io_err,
};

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
    pub proxy: Option<&'a ProxyEndpoint>,
    pub headers: &'a [HttpHeader],
    pub body: &'a PreparedBody<'a>,
    pub user_agent: &'a str,
    pub accept_compressed: bool,
    pub follow_redirects: bool,
    pub keep_alive: bool,
    pub max_bytes: usize,
    pub guard: IoGuard<'a>,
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

/// Encodes the header lines that do not depend on how the message is framed, after validating every
/// caller header. Returns whether the response may be decompressed.
///
/// `caller_proxy_authorization`: the caller's `Proxy-Authorization` reaches a proxy, not the origin.
pub(crate) fn encode_fields(
    params: &ExchangeParams<'_>,
    caller_proxy_authorization: bool,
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

    if !has_user_agent && !params.user_agent.is_empty() {
        validate_header_value(params.user_agent)?;
        let _ = write!(out, "User-Agent: {}\r\n", params.user_agent);
    }
    let auto_decompress = params.accept_compressed && !has_accept_encoding;
    if auto_decompress {
        out.extend_from_slice(b"Accept-Encoding: br, gzip, deflate\r\n");
    }
    if !has_content_type && let Some(auto_ct) = params.body.auto_content_type() {
        let _ = write!(out, "Content-Type: {auto_ct}\r\n");
    }
    for h in params.headers {
        if h.name.eq_ignore_ascii_case("proxy-authorization") && !caller_proxy_authorization {
            continue;
        }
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
    Ok(auto_decompress)
}

/// Encodes an HTTP/1.1 request head into `out` after validating every caller header.
pub(crate) fn encode_request_head(
    params: &ExchangeParams<'_>,
    out: &mut Vec<u8>,
) -> Result<bool, HttpError> {
    let forwarded = params
        .proxy
        .filter(|proxy| proxy.protocol == ProxyProtocol::Http && !params.parsed.is_https);
    let _ = write!(
        out,
        "{} {}{} HTTP/1.1\r\nHost: {}\r\n",
        params.method_str,
        // A forwarding proxy needs the full URL (RFC 9112 §3.2.2).
        forwarded.map_or_else(String::new, |_| {
            format!("http://{}", params.parsed.host_header)
        }),
        params.parsed.path_and_query,
        params.parsed.host_header
    );
    if let Some((user, pass)) = forwarded.and_then(|proxy| proxy.credentials.as_ref()) {
        let _ = write!(
            out,
            "Proxy-Authorization: {}\r\n",
            basic_credentials(user, pass)
        );
    }
    // Only a forwarding proxy may see the caller's, and configured credentials come first.
    let callers = forwarded.is_some_and(|proxy| proxy.credentials.is_none());
    let auto_decompress = encode_fields(params, callers, out)?;
    if params.body.is_chunked() {
        out.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
    } else if let Some(len) = params.body.content_length() {
        let method_expects_length = params
            .method_str
            .eq_ignore_ascii_case(HttpMethod::Post.as_str())
            || params
                .method_str
                .eq_ignore_ascii_case(HttpMethod::Put.as_str())
            || params
                .method_str
                .eq_ignore_ascii_case(HttpMethod::Patch.as_str());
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
    params.guard.check()?;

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
        let mut writer = GuardedWriter {
            inner: reader.get_mut(),
            guard: params.guard,
        };
        writer.write_all(&head).map_err(into_http_err)?;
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
                &mut writer,
                params.guard,
                if has_progress {
                    Some(&mut progress_cb)
                } else {
                    None
                },
            )?;
            wire_sent = wire_sent.saturating_add(body_written);
        }
        writer.flush().map_err(into_http_err)?;
    }
    metrics.add_request_send_ms(elapsed_u32(send_start));
    metrics.add_request_wire_bytes(wire_sent);

    read_response_head(reader, params, auto_decompress, metrics)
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
