//! Sealed pre-body dispatch tokens produced by [`crate::Server::preflight_request`].

use bytes::Bytes;
use http::HeaderMap;

/// Lightweight `Copy` token carrying the validated CORS origin index of a [`PreparedRequest`]
/// so adapters can attach CORS headers to post-preflight error responses (e.g. stalled futures)
/// with zero heap allocation even after the [`PreparedRequest`] is moved into execution.
#[derive(Debug, Clone, Copy)]
pub struct PreparedCors {
    pub(crate) server_id: u64,
    pub(crate) origin_idx: Option<usize>,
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

    /// Captures a `Copy`, zero-allocation [`PreparedCors`] token for post-preflight error paths.
    #[inline]
    pub fn cors_token(&self) -> PreparedCors {
        PreparedCors {
            server_id: self.server_id,
            origin_idx: self.cors_origin_idx(),
        }
    }

    #[inline]
    fn cors_origin_idx(&self) -> Option<usize> {
        match &self.kind {
            PreparedKind::Rpc {
                cors_origin_idx, ..
            } => *cors_origin_idx,
            PreparedKind::CorsPreflight { origin_idx } => Some(*origin_idx),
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
        cors_origin_idx: Option<usize>,
        get_body: Option<Bytes>,
    },
    Form {
        entry_idx: usize,
        route_idx: usize,
        principal: U,
        headers: HeaderMap,
    },
    CorsPreflight {
        origin_idx: usize,
    },
}
