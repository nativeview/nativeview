//! Sealed pre-body dispatch tokens produced by [`crate::Server::preflight_request`].

use bytes::Bytes;
use http::{HeaderMap, header};
use nativeview_rpc::RpcStatus;

use crate::PreflightError;

/// Validate framing before polling the body and again at handoff for buffered adapters.
/// A valid decimal larger than the platform's address space still exceeds the byte limit.
pub(crate) fn check_body_size(
    headers: &HeaderMap,
    limit: usize,
    actual: Option<usize>,
) -> Result<(), PreflightError> {
    let too_large = || {
        PreflightError::protocol(
            RpcStatus::PayloadTooLarge,
            "request body exceeds configured max_body_bytes",
        )
    };
    let invalid =
        || PreflightError::protocol(RpcStatus::InvalidArgument, "invalid request body framing");
    if actual.is_some_and(|len| len > limit) {
        return Err(too_large());
    }
    let Some(value) =
        crate::csrf::single_header_str(headers, header::CONTENT_LENGTH).map_err(|_| invalid())?
    else {
        return Ok(());
    };
    let value = value.trim_matches([' ', '\t']);
    if value.is_empty()
        || !value.bytes().all(|b| b.is_ascii_digit())
        || headers.contains_key(header::TRANSFER_ENCODING)
    {
        return Err(invalid());
    }
    let declared = value.parse::<usize>().map_err(|_| too_large())?;
    if declared > limit {
        return Err(too_large());
    }
    if actual.is_some_and(|len| declared != len) {
        return Err(invalid());
    }
    Ok(())
}

/// Server-bound token carrying the validated CORS origin of a [`PreparedRequest`]
/// so adapters can attach CORS headers to post-preflight error responses (e.g. stalled futures)
/// with zero heap allocation even after the [`PreparedRequest`] is moved into execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCors {
    pub(crate) server_id: u64,
    pub(crate) origin: Option<AdmittedOrigin>,
}

/// Validated pre-body dispatch token returned by [`crate::Server::preflight_request`].
///
/// Sealed to the originating [`crate::Server`] instance and owns the sanitized [`HeaderMap`] (with
/// `Cookie` already stripped whenever `Authorization: Bearer` bypassed CSRF), so callers cannot
/// accidentally pass unstripped headers or cross-server tokens into
/// [`crate::Server::execute_prepared`].
#[derive(Debug)]
pub struct PreparedRequest<U> {
    pub(crate) server_id: u64,
    pub(crate) kind: PreparedKind<U>,
}

impl<U> PreparedRequest<U> {
    /// Returns `false` when the prepared response needs no HTTP request body (e.g. an `OPTIONS`
    /// CORS preflight or a `GET` query whose CBOR args were decoded from `?q=`) so streaming
    /// adapters can skip body polling entirely.
    #[inline]
    pub fn needs_body(&self) -> bool {
        match &self.kind {
            PreparedKind::CorsPreflight { .. } => false,
            PreparedKind::Rpc { get_body, .. } => get_body.is_none(),
            PreparedKind::Form { .. } => true,
        }
    }

    /// Returns `true` when this prepared request matched a registered [`crate::FormRoute`].
    #[inline]
    pub fn is_form(&self) -> bool {
        matches!(self.kind, PreparedKind::Form { .. })
    }

    /// Captures a zero-allocation [`PreparedCors`] token for post-preflight error paths.
    #[inline]
    pub fn cors_token(&self) -> PreparedCors {
        PreparedCors {
            server_id: self.server_id,
            origin: self.cors_origin(),
        }
    }

    #[inline]
    fn cors_origin(&self) -> Option<AdmittedOrigin> {
        match &self.kind {
            PreparedKind::Rpc { cors_origin, .. } => cors_origin.clone(),
            PreparedKind::CorsPreflight { origin } => Some(origin.clone()),
            PreparedKind::Form { .. } => None,
        }
    }
}

#[derive(Debug)]
pub(crate) enum PreparedKind<U> {
    Rpc {
        entry_idx: usize,
        principal: U,
        headers: HeaderMap,
        cors_origin: Option<AdmittedOrigin>,
        get_body: Option<Bytes>,
    },
    Form {
        entry_idx: usize,
        route_idx: usize,
        principal: U,
        headers: HeaderMap,
    },
    CorsPreflight {
        origin: AdmittedOrigin,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AdmittedOrigin {
    Static(usize),
    Dynamic(http::HeaderValue),
}
