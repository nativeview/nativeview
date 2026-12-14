//! HTTP caching (`Cache-Control`, `Vary`, `ETag`, `304 Not Modified`), `Accept` negotiation,
//! and RFC 8470 `Early-Data: 1` helpers for `nativeview-server`.

use bytes::Bytes;
use http::header::{ACCEPT, CACHE_CONTROL, COOKIE, ETAG, IF_NONE_MATCH, ORIGIN, VARY};
use http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode};
use nativeview_rpc::{
    decode_get_query_param, if_none_match_matches, GetQueryError, QueryCachePolicy, RpcStatus,
};

use crate::auth::extract_bearer_token_strict;
use crate::cors::append_vary_origin;
use crate::csrf::{single_header_str, CsrfPolicy};
use crate::response::PreflightError;

const HDR_EARLY_DATA: HeaderName = HeaderName::from_static("early-data");
const HDR_SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Validates strict single `Authorization: Bearer` semantics and strips `Cookie` whenever Bearer
/// auth is present or `allow_cookies` is `false`. Returns `Ok(true)` when Bearer auth is present.
pub(crate) fn strip_cookie_for_auth(
    headers: &mut HeaderMap,
    allow_cookies: bool,
    cors_origin_idx: Option<usize>,
) -> Result<bool, PreflightError> {
    match extract_bearer_token_strict(headers) {
        Ok(Some(_)) => {
            headers.remove(COOKIE);
            Ok(true)
        }
        Err(_) => Err(PreflightError::protocol(
            RpcStatus::PermissionDenied,
            "duplicate or invalid Authorization header",
        )
        .with_cors_origin(cors_origin_idx)),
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
pub(crate) fn check_same_origin_get_headers(
    headers: &mut HeaderMap,
    csrf: &CsrfPolicy,
) -> Result<(), PreflightError> {
    let bad_fetch_site = match single_header_str(headers, &HDR_SEC_FETCH_SITE) {
        Err(_) => {
            return Err(PreflightError::protocol(
                RpcStatus::PermissionDenied,
                "duplicate or invalid Sec-Fetch-Site header",
            ));
        }
        Ok(Some(site)) => {
            let trimmed = site.trim();
            !(trimmed.eq_ignore_ascii_case("same-origin") || trimmed.eq_ignore_ascii_case("none"))
        }
        Ok(None) => false,
    };
    let bad_origin = match single_header_str(headers, ORIGIN) {
        Err(_) => {
            return Err(PreflightError::protocol(
                RpcStatus::PermissionDenied,
                "duplicate or invalid Origin header",
            ));
        }
        Ok(Some(origin_val)) => {
            let trimmed = origin_val.trim();
            trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("null")
                || !csrf.is_origin_allowed(trimmed)
        }
        Ok(None) => false,
    };
    let has_bearer = strip_cookie_for_auth(headers, csrf.allows_cookies(), None)?;
    if !has_bearer && headers.contains_key(COOKIE) {
        if bad_fetch_site {
            return Err(PreflightError::protocol(
                RpcStatus::PermissionDenied,
                "rejected by Sec-Fetch-Site policy",
            ));
        }
        if bad_origin {
            return Err(PreflightError::protocol(
                RpcStatus::PermissionDenied,
                "Origin does not match configured canonical origins",
            ));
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
    headers.get_all(&HDR_EARLY_DATA).iter().any(|val| {
        val.to_str()
            .is_ok_and(|s| s.split(',').any(|part| part.trim() == "1"))
    })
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
    if let Some(vary) = policy.vary_header() {
        headers.insert(VARY, HeaderValue::from_static(vary));
        if cors_enabled {
            append_vary_origin(headers);
        }
    }
    if let Some(tag) = etag
        && let Ok(val) = HeaderValue::from_str(tag)
    {
        headers.insert(ETAG, val);
    }
}

/// Builds a `304 Not Modified` response with `ETag`, `Cache-Control`, `Vary`, and empty body.
pub(crate) fn not_modified_response(
    policy: QueryCachePolicy,
    etag: &str,
    cors_enabled: bool,
) -> Response<Bytes> {
    let mut resp = Response::builder()
        .status(StatusCode::NOT_MODIFIED)
        .body(Bytes::new())
        .expect("304 response builds cleanly");
    apply_cache_headers(resp.headers_mut(), policy, Some(etag), cors_enabled);
    resp
}
