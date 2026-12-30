//! HTTP caching (`Cache-Control`, `Vary`, `ETag`, `304 Not Modified`), `Accept` negotiation,
//! and RFC 8470 `Early-Data: 1` helpers for `nativeview-server`.

use bytes::Bytes;
use http::header::{ACCEPT, CACHE_CONTROL, COOKIE, ETAG, IF_NONE_MATCH, ORIGIN, VARY};
use http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode};
use nativeview_rpc::{
    GetQueryError, QueryCachePolicy, RpcStatus, decode_get_query_param, if_none_match_matches,
};

use crate::auth::extract_bearer_token_strict;
use crate::cors::append_vary_origin;
use crate::csrf::{CsrfPolicy, single_header_str};
use crate::response::PreflightError;

const HDR_EARLY_DATA: HeaderName = HeaderName::from_static("early-data");
const HDR_SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Validates strict single `Authorization: Bearer` semantics and strips `Cookie` whenever Bearer
/// auth is present or `allow_cookies` is `false`. Returns `Ok(true)` when Bearer auth is present.
pub(crate) fn strip_cookie_for_auth(
    headers: &mut HeaderMap,
    allow_cookies: bool,
) -> Result<bool, PreflightError> {
    match extract_bearer_token_strict(headers) {
        Ok(Some(_)) => {
            headers.remove(COOKIE);
            Ok(true)
        }
        Err(msg) => Err(PreflightError::protocol(RpcStatus::PermissionDenied, msg)),
        Ok(None) => {
            if !allow_cookies {
                headers.remove(COOKIE);
            }
            Ok(false)
        }
    }
}

/// Validates non-CORS `GET` RPC headers (no `Content-Type` required): checks strict single
/// `Sec-Fetch-Site` / `Origin` / `Authorization`, strips `Cookie` when Bearer auth is present
/// or `CsrfPolicy::bearer_only()` is active, and enforces same-origin `Sec-Fetch-Site` +
/// `Origin` rules whenever `Cookie` remains without Bearer auth.
pub(crate) async fn check_same_origin_get_headers(
    parts: &mut http::request::Parts,
    csrf: &CsrfPolicy,
) -> Result<(), PreflightError> {
    let headers = &mut parts.headers;
    for name in [&HDR_SEC_FETCH_SITE, &ORIGIN] {
        single_header_str(headers, name)
            .map_err(|msg| PreflightError::protocol(RpcStatus::PermissionDenied, msg))?;
    }
    strip_cookie_for_auth(headers, csrf.allows_cookies())?;
    if headers.contains_key(COOKIE) {
        csrf.check_for_request(parts, true)
            .await
            .map_err(|rej| PreflightError::protocol(rej.status, rej.reason))?;
    }
    Ok(())
}

/// Decodes the `?q=<base64url(cbor)>` query argument for a `GET` query RPC request.
pub(crate) fn decode_get_rpc_body(
    query: Option<&str>,
    max_body_bytes: usize,
) -> Result<Bytes, PreflightError> {
    match decode_get_query_param(query.unwrap_or(""), max_body_bytes) {
        Ok(bytes) => Ok(Bytes::from(bytes)),
        Err(GetQueryError::TooLarge { .. }) => Err(PreflightError::protocol(
            RpcStatus::PayloadTooLarge,
            "GET query parameter exceeds configured max_body_bytes",
        )),
        Err(err) => Err(PreflightError::protocol(
            RpcStatus::InvalidArgument,
            err.to_string(),
        )),
    }
}

/// Returns `true` when any `Early-Data` request header indicates TLS 1.3 / QUIC 0-RTT early data
/// (`Early-Data: 1`, RFC 8470 §5.1).
#[inline]
pub(crate) fn has_early_data_header(headers: &HeaderMap) -> bool {
    headers.get_all(&HDR_EARLY_DATA).iter().any(|val| {
        val.to_str()
            .is_ok_and(|s| s.split(',').any(|part| part.trim() == "1"))
    })
}

/// Apply the most specific matching range across all field lines (RFC 9110 §12.5.1).
pub(crate) fn validate_accept_header(
    headers: &HeaderMap,
    expected_content_type: &str,
) -> Result<(), &'static str> {
    if !headers.contains_key(ACCEPT) {
        return Ok(());
    }
    let expected_type = expected_content_type.split_once('/').map(|(ty, _)| ty);
    let mut score = None;
    let mut saw_non_empty = false;
    for raw in headers.get_all(ACCEPT) {
        let line = raw
            .to_str()
            .map_err(|_| "invalid non-UTF-8 Accept header")?
            .trim_matches([' ', '\t']);
        if line.is_empty() {
            continue;
        }
        saw_non_empty = true;
        for (range, quality) in crate::media::accept_ranges(line) {
            let specificity = if range.eq_ignore_ascii_case(expected_content_type) {
                3
            } else if let Some(ty) = range.strip_suffix("/*")
                && expected_type.is_some_and(|expected| ty.eq_ignore_ascii_case(expected))
            {
                2
            } else if range == "*/*" {
                1
            } else {
                continue;
            };
            crate::media::record_score(&mut score, quality, specificity);
        }
    }
    if !saw_non_empty || score.is_some_and(|(quality, _)| quality > 0) {
        Ok(())
    } else {
        Err("Accept header does not accept RPC media type")
    }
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
/// When `cors_enabled` is `true` and the response is cacheable, ensures `Vary` includes `Origin`
/// even when the request carried no `Origin` header to prevent shared-cache CORS poisoning.
pub(crate) fn apply_cache_headers(
    headers: &mut HeaderMap,
    policy: QueryCachePolicy,
    etag: Option<&str>,
    cors_enabled: bool,
) {
    let cc = policy.cache_control_header();
    if let Ok(val) = HeaderValue::from_str(&cc) {
        headers.insert(CACHE_CONTROL, val);
    } else {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    apply_vary(headers, policy, cors_enabled);
    if let Some(tag) = etag
        && let Ok(val) = HeaderValue::from_str(tag)
    {
        headers.insert(ETAG, val);
    }
}

pub(crate) fn apply_vary(headers: &mut HeaderMap, policy: QueryCachePolicy, cors_enabled: bool) {
    if let Some(vary) = policy.vary_header() {
        headers.insert(VARY, HeaderValue::from_static(vary));
        if cors_enabled {
            append_vary_origin(headers);
        }
    }
}

/// Builds a `304 Not Modified` response with `ETag`, `Cache-Control`, `Vary`, and empty body.
pub(crate) fn not_modified_response(
    policy: QueryCachePolicy,
    etag: &str,
    cors_enabled: bool,
) -> Response<Bytes> {
    let mut resp = Response::new(Bytes::new());
    *resp.status_mut() = StatusCode::NOT_MODIFIED;
    apply_cache_headers(resp.headers_mut(), policy, Some(etag), cors_enabled);
    resp
}
