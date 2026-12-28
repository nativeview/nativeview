//! Single byte ranges and UTF-8 download names.
use crate::csrf::single_header_str;
use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Response, header::*};
use std::fmt::Write as _;

/// RFC 8187 UTF-8 Content-Disposition attachment. Reject path components and control bytes.
pub fn attachment(name: &str) -> Result<HeaderValue, &'static str> {
    if name.trim().is_empty()
        || matches!(name.trim(), "." | "..")
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        return Err("invalid filename");
    }
    let mut field = String::from("attachment; filename*=UTF-8''");
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            field.push(b as char);
        } else {
            let _ = write!(field, "%{b:02X}");
        }
    }
    HeaderValue::from_maybe_shared(Bytes::from(field)).map_err(|_| "invalid filename")
}

fn decimal(s: &str) -> Option<u64> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn bounds(raw: &str, len: usize) -> Option<std::ops::Range<usize>> {
    let len = u64::try_from(len).ok()?;
    let (a, b) = raw.trim().split_once('-')?;
    let (start, end) = if a.is_empty() {
        (len.saturating_sub(decimal(b)?), len)
    } else {
        (
            decimal(a)?,
            if b.is_empty() {
                len
            } else {
                decimal(b)?.saturating_add(1).min(len)
            },
        )
    };
    // When nonempty both positions are bounded by the original usize length.
    (start < end).then_some(start as usize..end as usize)
}

/// Serve a GET from an existing byte buffer, without copying the selected bytes.
/// Unknown range units, multipart ranges and unverified If-Range validators fall back
/// to the full representation. Invalid or unsatisfiable single byte ranges return 416.
pub fn byte_range_response(headers: &HeaderMap, data: Bytes) -> Response<Bytes> {
    let len = data.len();
    let mut resp = Response::new(Bytes::new());
    resp.headers_mut()
        .insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    let range = if headers.contains_key(IF_RANGE) {
        Ok(None)
    } else {
        single_header_str(headers, RANGE)
    };
    let selection = match range {
        Ok(None) => None,
        Ok(Some(raw)) => match raw.split_once('=') {
            Some((unit, spec)) if unit.eq_ignore_ascii_case("bytes") && !spec.contains(',') => {
                Some(bounds(spec, len))
            }
            _ => None,
        },
        Err(_) => Some(None),
    };
    let body = match selection {
        None => data,
        Some(None) => {
            *resp.status_mut() = http::StatusCode::RANGE_NOT_SATISFIABLE;
            if let Ok(val) = HeaderValue::from_str(&format!("bytes */{len}")) {
                resp.headers_mut().insert(CONTENT_RANGE, val);
            }
            Bytes::new()
        }
        Some(Some(range)) => {
            *resp.status_mut() = http::StatusCode::PARTIAL_CONTENT;
            if let Ok(val) =
                HeaderValue::from_str(&format!("bytes {}-{}/{len}", range.start, range.end - 1))
            {
                resp.headers_mut().insert(CONTENT_RANGE, val);
            }
            data.slice(range)
        }
    };
    if let Ok(val) = HeaderValue::from_str(&body.len().to_string()) {
        resp.headers_mut().insert(CONTENT_LENGTH, val);
    }
    *resp.body_mut() = body;
    resp
}
