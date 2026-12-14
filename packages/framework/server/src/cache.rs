//! HTTP caching (`Cache-Control`, `Vary`, `ETag`, `304 Not Modified`), `Accept` negotiation,
//! and RFC 8470 `Early-Data: 1` helpers for `nativeview-server`.

use bytes::Bytes;
use http::header::{ACCEPT, CACHE_CONTROL, ETAG, IF_NONE_MATCH, VARY};
use http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode};
use nativeview_rpc::{if_none_match_matches, QueryCachePolicy};

use crate::auth::extract_bearer_token_strict;
use crate::csrf::single_header_str;
use crate::response::PreflightError;
use http::header::COOKIE;
use nativeview_rpc::{decode_get_query_param, GetQueryError, RpcStatus};

const HDR_EARLY_DATA: HeaderName = HeaderName::from_static("early-data");
const HDR_SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Validates non-CORS `GET` RPC headers (no `Content-Type` required, checks `Accept`,
/// `Sec-Fetch-Site`, and strict `Authorization` / `Cookie` stripping).
pub(crate) fn check_same_origin_get_headers(
    headers: &mut HeaderMap,
    csrf_allows_cookies: bool,
) -> Result<(), PreflightError> {
    let _ = single_header_str(headers, &HDR_SEC_FETCH_SITE).map_err(|_| {
        PreflightError::protocol(
            RpcStatus::PermissionDenied,
            "duplicate or invalid Sec-Fetch-Site header",
        )
    })?;
    match extract_bearer_token_strict(headers) {
        Ok(Some(_)) => {
            headers.remove(COOKIE);
        }
        Err(_) => {
            return Err(PreflightError::protocol(
                RpcStatus::PermissionDenied,
                "duplicate or invalid Authorization header",
            ));
        }
        Ok(None) => {
            if !csrf_allows_cookies {
                headers.remove(COOKIE);
            }
        }
    }
    Ok(())
}

/// Decodes the `?q=<base64url(cbor)>` query argument for a `GET` query RPC request.
pub(crate) fn decode_get_rpc_body(
    query: Option<&str>,
    max_body_bytes: usize,
    cors_origin_idx: Option<usize>,
) -> Result<Bytes, PreflightError> {
    match decode_get_query_param(query.unwrap_or(""), max_body_bytes) {
        Ok(bytes) => Ok(Bytes::from(bytes)),
        Err(GetQueryError::TooLarge { .. }) => Err(PreflightError::protocol(
            RpcStatus::PayloadTooLarge,
            "GET query parameter exceeds configured max_body_bytes",
        )
        .with_cors_origin(cors_origin_idx)),
        Err(err) => Err(
            PreflightError::protocol(RpcStatus::InvalidArgument, err.to_string())
                .with_cors_origin(cors_origin_idx),
        ),
    }
}

/// Returns `true` when any `Early-Data` request header indicates TLS 1.3 / QUIC 0-RTT early data
/// (`Early-Data: 1`, RFC 8470 §5.1).
#[inline]
pub(crate) fn has_early_data_header(headers: &HeaderMap) -> bool {
    headers
        .get_all(&HDR_EARLY_DATA)
        .iter()
        .any(|val| val.to_str().is_ok_and(|s| s.trim() == "1"))
}

/// Validates optional `Accept` header(s) on `GET` RPC requests.
///
/// Missing `Accept` is allowed. When present, at least one media range must accept
/// `expected_content_type` (e.g. `application/cbor`), `<type>/*`, or `*/*` with non-zero quality.
pub(crate) fn validate_accept_header(
    headers: &HeaderMap,
    expected_content_type: &str,
) -> Result<(), &'static str> {
    let mut saw_any = false;
    let expected_type = expected_content_type
        .split_once('/')
        .map(|(t, _)| t)
        .unwrap_or(expected_content_type);

    for raw_val in headers.get_all(ACCEPT) {
        saw_any = true;
        let Ok(s) = raw_val.to_str() else {
            return Err("invalid non-UTF-8 Accept header");
        };
        for raw_range in s.split(',') {
            let mut parts = raw_range.split(';');
            let media_range = parts.next().unwrap_or("").trim();
            if media_range.is_empty() {
                continue;
            }
            if is_zero_q(parts) {
                continue;
            }
            if media_range == "*/*" || media_range.eq_ignore_ascii_case(expected_content_type) {
                return Ok(());
            }
            if let Some((ty, sub)) = media_range.split_once('/')
                && sub.trim() == "*"
                && ty.trim().eq_ignore_ascii_case(expected_type)
            {
                return Ok(());
            }
        }
    }

    if !saw_any {
        Ok(())
    } else {
        Err("Accept header does not accept RPC media type")
    }
}

fn is_zero_q<'a>(params: impl Iterator<Item = &'a str>) -> bool {
    for param in params {
        if let Some((k, v)) = param.split_once('=')
            && k.trim().eq_ignore_ascii_case("q")
        {
            let trimmed = v.trim();
            if let Ok(q) = trimmed.parse::<f32>()
                && q <= 0.0
            {
                return true;
            }
        }
    }
    false
}

/// Captures `If-None-Match` header values (only when present) before moving `HeaderMap` into `Cx`.
pub(crate) fn extract_if_none_match(headers: &HeaderMap) -> Vec<String> {
    let mut out = Vec::new();
    for val in headers.get_all(IF_NONE_MATCH) {
        if let Ok(s) = val.to_str() {
            out.push(s.to_owned());
        }
    }
    out
}

/// Returns `true` if any captured `If-None-Match` value matches `strong_etag`.
pub(crate) fn any_if_none_match_matches(values: &[String], strong_etag: &str) -> bool {
    values
        .iter()
        .any(|val| if_none_match_matches(val, strong_etag))
}

/// Applies `Cache-Control`, `Vary`, and optional `ETag` headers for `policy`.
pub(crate) fn apply_cache_headers(
    headers: &mut HeaderMap,
    policy: QueryCachePolicy,
    etag: Option<&str>,
) {
    let cc = policy.cache_control_header();
    if let Ok(val) = HeaderValue::from_str(&cc) {
        headers.insert(CACHE_CONTROL, val);
    } else {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    if let Some(vary) = policy.vary_header() {
        headers.insert(VARY, HeaderValue::from_static(vary));
    }
    if let Some(tag) = etag
        && let Ok(val) = HeaderValue::from_str(tag)
    {
        headers.insert(ETAG, val);
    }
}

/// Builds a `304 Not Modified` response with `ETag`, `Cache-Control`, `Vary`, and empty body.
pub(crate) fn not_modified_response(policy: QueryCachePolicy, etag: &str) -> Response<Bytes> {
    let mut resp = Response::builder()
        .status(StatusCode::NOT_MODIFIED)
        .body(Bytes::new())
        .expect("304 response builds cleanly");
    apply_cache_headers(resp.headers_mut(), policy, Some(etag));
    resp
}
