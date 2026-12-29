//! HTTP response builders, `FormOutcome` / `PreflightError`, and shared reply-header parsing
//! for `nativeview-server`.

use std::borrow::Cow;

use bytes::Bytes;
use http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, LOCATION};
use http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode};
use nativeview_rpc::{
    CONTENT_TYPE_ERROR_JSON, CodecError, CodecFormat, ERROR_KIND_DOMAIN,
    ERROR_KIND_FORM_VALIDATION, ERROR_KIND_PROTOCOL, Effect, FieldErrors, FormPairs,
    HEADER_ERROR_KIND, HEADER_INVALIDATE, QueryCachePolicy, RawReply, ReplyKind, RpcStatus,
    TagSink, classify_http_reply, encode_protocol_error_json, format_etag_xxh64,
    format_invalidate_sink,
};

use crate::cache::{any_if_none_match_matches, apply_cache_headers, not_modified_response};
use crate::config::ErrorSanitizer;
use crate::registry::RpcHandlerOutcome;

const HDR_ERROR_KIND: HeaderName = HeaderName::from_static(HEADER_ERROR_KIND);
const HDR_INVALIDATE: HeaderName = HeaderName::from_static(HEADER_INVALIDATE);
const CONTENT_TYPE_TEXT_PLAIN_UTF8: &str = "text/plain; charset=utf-8";

/// Typed outcome returned by [`crate::Server::execute_form_action`] so SSR layers can re-render
/// HTML forms with submitted [`FormPairs`] and [`FieldErrors`] instead of emitting binary payloads.
#[derive(Debug)]
pub enum FormOutcome {
    /// Form action succeeded and should redirect via `303 See Other`.
    Redirect {
        /// HTTP response metadata set by the handler.
        edits: crate::ResponseEdits,
        /// Validated same-origin target path for the `Location` header.
        location: String,
        /// Cache tags invalidated by the completed action.
        invalidated: TagSink,
    },
    /// HTML form fields failed `FormDecode` validation (`422 Unprocessable Entity`).
    ValidationFailed {
        /// Per-field validation errors to display next to inputs.
        errors: FieldErrors,
        /// Original submitted form pairs for preserving user input on re-render.
        form: FormPairs,
    },
    /// Action handler returned a typed domain error.
    DomainError {
        /// HTTP response metadata set by the handler.
        edits: crate::ResponseEdits,
        /// HTTP-native status mapped from `DomainStatus::rpc_status`.
        status: RpcStatus,
        /// Codec-encoded domain error payload.
        body: Bytes,
    },
    /// Request failed route, CSRF, auth, or body-limit validation before handler execution.
    ProtocolError(Box<Response<Bytes>>),
}

/// Compact pre-body rejection returned by [`crate::Server::preflight_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightError {
    /// Classified HTTP-native RPC protocol status.
    pub status: RpcStatus,
    /// `true` when the rejection must emit `405 Method Not Allowed` with an `Allow` header.
    pub method_not_allowed: bool,
    pub(crate) allow_get: bool,
    pub(crate) allow_options: bool,
    pub(crate) http_status_override: Option<StatusCode>,
    pub(crate) cors: Option<crate::PreparedCors>,
    /// Human-readable error message encoded in the protocol JSON response.
    pub message: Cow<'static, str>,
}

impl PreflightError {
    #[inline]
    pub(crate) fn protocol(status: RpcStatus, message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            status,
            method_not_allowed: false,
            allow_get: false,
            allow_options: false,
            http_status_override: None,
            cors: None,
            message: message.into(),
        }
    }

    #[inline]
    pub(crate) fn method_not_allowed(
        message: &'static str,
        allow_get: bool,
        allow_options: bool,
    ) -> Self {
        Self {
            status: RpcStatus::InvalidArgument,
            method_not_allowed: true,
            allow_get,
            allow_options,
            http_status_override: None,
            cors: None,
            message: Cow::Borrowed(message),
        }
    }

    #[inline]
    pub(crate) fn too_early(message: &'static str) -> Self {
        Self {
            status: RpcStatus::Unavailable,
            method_not_allowed: false,
            allow_get: false,
            allow_options: false,
            http_status_override: Some(StatusCode::TOO_EARLY),
            cors: None,
            message: Cow::Borrowed(message),
        }
    }

    #[inline]
    pub(crate) fn not_acceptable(message: &'static str) -> Self {
        Self {
            status: RpcStatus::InvalidArgument,
            method_not_allowed: false,
            allow_get: false,
            allow_options: false,
            http_status_override: Some(StatusCode::NOT_ACCEPTABLE),
            cors: None,
            message: Cow::Borrowed(message),
        }
    }

    /// Converts this preflight rejection into a standard JSON protocol error HTTP response.
    pub fn into_response(self) -> Response<Bytes> {
        self.into_response_with_sanitizer(None)
    }

    pub(crate) fn into_response_with_sanitizer(
        self,
        sanitizer: Option<&ErrorSanitizer>,
    ) -> Response<Bytes> {
        if self.method_not_allowed {
            method_not_allowed_response(
                &self.message,
                self.allow_get,
                self.allow_options,
                sanitizer,
            )
        } else {
            let mut resp = protocol_error_response_sanitized(self.status, &self.message, sanitizer);
            if let Some(code) = self.http_status_override {
                *resp.status_mut() = code;
            }
            resp
        }
    }
}

pub(crate) fn outcome_to_rpc_response<C: CodecFormat>(
    outcome: RpcHandlerOutcome,
    cache_policy: QueryCachePolicy,
    is_get: bool,
    cors_enabled: bool,
    if_none_match: &[String],
    sanitizer: Option<&ErrorSanitizer>,
) -> Response<Bytes> {
    match outcome {
        RpcHandlerOutcome::Ok { body, invalidated } => {
            let etag = (is_get && cache_policy.emits_etag()).then(|| format_etag_xxh64(&body));
            if let Some(ref tag) = etag
                && any_if_none_match_matches(if_none_match, tag)
            {
                return not_modified_response(cache_policy, tag, cors_enabled);
            }
            let mut builder = Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, C::CONTENT_TYPE);
            if let Some(hdr) = format_invalidate_sink(&invalidated) {
                builder = builder.header(&HDR_INVALIDATE, hdr);
            }
            match builder.body(body) {
                Ok(mut resp) => {
                    if is_get {
                        apply_cache_headers(
                            resp.headers_mut(),
                            cache_policy,
                            etag.as_deref(),
                            cors_enabled,
                        );
                    } else {
                        resp.headers_mut()
                            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
                    }
                    resp
                }
                Err(_) => protocol_error_response_sanitized(
                    RpcStatus::Internal,
                    "failed to build RPC response",
                    sanitizer,
                ),
            }
        }
        RpcHandlerOutcome::DomainErr { status, body } => {
            typed_error_response(status, C::CONTENT_TYPE, ERROR_KIND_DOMAIN, body, sanitizer)
        }
        RpcHandlerOutcome::BadInput(err @ CodecError::MaxBytesExceeded(_)) => {
            protocol_error_response_sanitized(
                RpcStatus::PayloadTooLarge,
                &err.to_string(),
                sanitizer,
            )
        }
        RpcHandlerOutcome::BadInput(err) => protocol_error_response_sanitized(
            RpcStatus::InvalidArgument,
            &err.to_string(),
            sanitizer,
        ),
        RpcHandlerOutcome::EncodeFailure(err) => {
            protocol_error_response_sanitized(RpcStatus::Internal, &err.to_string(), sanitizer)
        }
    }
}

/// Converts a [`FormOutcome`] into its standard HTTP response (`303 See Other`, `422`,
/// clamped domain error, or verbatim protocol error).
pub fn form_outcome_to_response(outcome: FormOutcome) -> Response<Bytes> {
    match outcome {
        FormOutcome::Redirect {
            location, edits, ..
        } => {
            let mut response = Response::builder()
                .status(StatusCode::SEE_OTHER)
                .header(LOCATION, location)
                .header(CACHE_CONTROL, "no-store")
                .body(Bytes::new())
                .unwrap_or_else(|_| {
                    protocol_error_response(RpcStatus::Internal, "failed to build redirect")
                });
            edits.apply(&mut response);
            response
        }
        FormOutcome::ValidationFailed { errors, .. } => Response::builder()
            .status(StatusCode::UNPROCESSABLE_ENTITY)
            .header(CONTENT_TYPE, CONTENT_TYPE_TEXT_PLAIN_UTF8)
            .header(&HDR_ERROR_KIND, ERROR_KIND_FORM_VALIDATION)
            .header(CACHE_CONTROL, "no-store")
            .body(Bytes::from(errors.to_string()))
            .unwrap_or_else(|_| {
                protocol_error_response(RpcStatus::Unprocessable, "validation failed")
            }),
        FormOutcome::DomainError { status, edits, .. } => {
            let http_status = clamp_error_http_status(status);
            let mut response = Response::builder()
                .status(http_status)
                .header(CONTENT_TYPE, CONTENT_TYPE_TEXT_PLAIN_UTF8)
                .header(&HDR_ERROR_KIND, ERROR_KIND_DOMAIN)
                .header(CACHE_CONTROL, "no-store")
                .body(Bytes::from_static(status.code_str().as_bytes()))
                .unwrap_or_else(|_| protocol_error_response(status, status.code_str()));
            edits.apply(&mut response);
            response
        }
        FormOutcome::ProtocolError(resp) => *resp,
    }
}

fn clamp_error_http_status(status: RpcStatus) -> StatusCode {
    let raw = status.http_status();
    if (400..600).contains(&raw) {
        StatusCode::from_u16(raw).unwrap_or(StatusCode::UNPROCESSABLE_ENTITY)
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    }
}

fn typed_error_response(
    status: RpcStatus,
    content_type: &'static str,
    error_kind: &'static str,
    body: Bytes,
    sanitizer: Option<&ErrorSanitizer>,
) -> Response<Bytes> {
    let http_status = clamp_error_http_status(status);
    Response::builder()
        .status(http_status)
        .header(CONTENT_TYPE, content_type)
        .header(&HDR_ERROR_KIND, error_kind)
        .header(CACHE_CONTROL, "no-store")
        .body(body)
        .unwrap_or_else(|_| {
            protocol_error_response_sanitized(
                RpcStatus::Internal,
                "failed to build domain error response",
                sanitizer,
            )
        })
}

fn method_not_allowed_response(
    message: &str,
    allow_get: bool,
    allow_options: bool,
    sanitizer: Option<&ErrorSanitizer>,
) -> Response<Bytes> {
    let mut resp =
        protocol_error_response_sanitized(RpcStatus::InvalidArgument, message, sanitizer);
    *resp.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
    let allow_val = match (allow_get, allow_options) {
        (true, true) => HeaderValue::from_static("GET, POST, OPTIONS"),
        (true, false) => HeaderValue::from_static("GET, POST"),
        (false, true) => HeaderValue::from_static("POST, OPTIONS"),
        (false, false) => HeaderValue::from_static("POST"),
    };
    resp.headers_mut().insert(ALLOW, allow_val);
    resp
}

#[inline]
fn sanitize_error_message<'a>(
    sanitizer: Option<&ErrorSanitizer>,
    status: RpcStatus,
    message: &'a str,
) -> Cow<'a, str> {
    match sanitizer {
        Some(f) => Cow::Owned(f(status, message)),
        None => Cow::Borrowed(message),
    }
}

/// Builds a Connect-compatible JSON protocol error HTTP response without `serde_json`.
/// Clamps [`RpcStatus::Ok`] to [`RpcStatus::Internal`] (`500`) so protocol errors can never
/// emit HTTP `200 OK`.
pub fn protocol_error_response(status: RpcStatus, message: &str) -> Response<Bytes> {
    protocol_error_response_sanitized(status, message, None)
}

/// Builds a Connect-compatible JSON protocol error HTTP response, applying `sanitizer` if present.
pub(crate) fn protocol_error_response_sanitized(
    status: RpcStatus,
    message: &str,
    sanitizer: Option<&ErrorSanitizer>,
) -> Response<Bytes> {
    let safe_status = if status == RpcStatus::Ok {
        RpcStatus::Internal
    } else {
        status
    };
    let sanitized = sanitize_error_message(sanitizer, safe_status, message);
    let http_status = StatusCode::from_u16(safe_status.http_status())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = Bytes::from(encode_protocol_error_json(safe_status, &sanitized));
    let mut response = Response::new(body);
    *response.status_mut() = http_status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_ERROR_JSON));
    headers.insert(&HDR_ERROR_KIND, HeaderValue::from_static(ERROR_KIND_PROTOCOL));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Builds a Connect-compatible JSON protocol error [`RawReply`] directly without allocating an
/// `http::Response`. Clamps [`RpcStatus::Ok`] to [`RpcStatus::Internal`] (`500`).
pub(crate) fn protocol_error_raw_reply(
    status: RpcStatus,
    message: &str,
    sanitizer: Option<&ErrorSanitizer>,
) -> RawReply {
    let safe_status = if status == RpcStatus::Ok {
        RpcStatus::Internal
    } else {
        status
    };
    let sanitized = sanitize_error_message(sanitizer, safe_status, message);
    RawReply {
        http_status: safe_status.http_status(),
        kind: ReplyKind::Protocol,
        invalidated_tags: Vec::new(),
        invalidate_all: false,
        body: Bytes::from(encode_protocol_error_json(safe_status, &sanitized)),
    }
}

/// Converts a handler outcome directly into `(RawReply, Option<TagSink>)` with zero
/// `http::Response` allocation and zero ASCII-hex tag formatting/parsing.
pub(crate) fn outcome_to_raw_reply(
    effect: Effect,
    outcome: RpcHandlerOutcome,
    sanitizer: Option<&ErrorSanitizer>,
) -> (RawReply, Option<TagSink>) {
    match outcome {
        RpcHandlerOutcome::Ok { body, invalidated } => {
            let invalidate_all = invalidated.is_overflow_all();
            let invalidated_tags = if invalidate_all {
                Vec::new()
            } else {
                invalidated.as_slice().to_vec()
            };
            let sink = (effect == Effect::Action && !invalidated.is_empty()).then_some(invalidated);
            (
                RawReply {
                    http_status: StatusCode::OK.as_u16(),
                    kind: ReplyKind::Ok,
                    invalidated_tags,
                    invalidate_all,
                    body,
                },
                sink,
            )
        }
        RpcHandlerOutcome::DomainErr { status, body } => (
            RawReply {
                http_status: clamp_error_http_status(status).as_u16(),
                kind: ReplyKind::Domain,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body,
            },
            None,
        ),
        RpcHandlerOutcome::BadInput(err @ CodecError::MaxBytesExceeded(_)) => (
            protocol_error_raw_reply(RpcStatus::PayloadTooLarge, &err.to_string(), sanitizer),
            None,
        ),
        RpcHandlerOutcome::BadInput(err) => (
            protocol_error_raw_reply(RpcStatus::InvalidArgument, &err.to_string(), sanitizer),
            None,
        ),
        RpcHandlerOutcome::EncodeFailure(err) => (
            protocol_error_raw_reply(RpcStatus::Internal, &err.to_string(), sanitizer),
            None,
        ),
    }
}

/// Shared HTTP reply metadata parser used by both [`crate::DirectTransport`] and HTTP client
/// transports (e.g. `nativeview-http-hyper::HyperTransport`).
///
/// Any malformed or overflowing `Nv-Invalidate` header safely collapses to `invalidate_all = true`
/// rather than failing the call, preventing clients from retrying an already-committed mutation.
pub fn parse_rpc_http_reply(status: StatusCode, headers: &HeaderMap, body: Bytes) -> RawReply {
    let mut kinds = headers.get_all(&HDR_ERROR_KIND).iter();
    let error_kind = match (kinds.next(), kinds.next()) {
        (_, Some(_)) => Some(ERROR_KIND_PROTOCOL.as_bytes()),
        (kind, None) => kind.map(HeaderValue::as_bytes),
    };
    let invalidate = headers
        .get_all(&HDR_INVALIDATE)
        .iter()
        .map(HeaderValue::as_bytes);
    classify_http_reply(status.as_u16(), error_kind, invalidate, body)
}
