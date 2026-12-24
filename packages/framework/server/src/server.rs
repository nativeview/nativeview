//! Sans-I/O `Server<S, U, A, C>` request dispatcher with zero-body-read preflight and built-in
//! progressive form routing.

use core::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use http::header::{AUTHORIZATION, COOKIE};
use http::{HeaderMap, Method, Request, Response};
use nativeview_rpc::{
    CborCodec, CodecFormat, Effect, MaybeSend, MaybeSync, QueryCachePolicy, RpcStatus,
};

use crate::auth::{extract_bearer_token_strict, AuthResolver};
use crate::cache::{
    check_same_origin_get_headers, decode_get_rpc_body, extract_if_none_match,
    has_early_data_header, validate_accept_header,
};
use crate::config::{normalize_prefix, strip_rpc_prefix, ServerConfig};
use crate::csrf::CsrfPolicy;
use crate::prepared::PreparedKind;
pub use crate::prepared::{PreparedCors, PreparedRequest};
use crate::registry::{Cx, RpcRegistry, TagCollector};
use crate::response::{
    form_outcome_to_response, outcome_to_rpc_response, protocol_error_response_sanitized,
    PreflightError,
};

static NEXT_SERVER_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct ServerInner<S, U, A, C> {
    pub(crate) server_id: u64,
    pub(crate) state: S,
    pub(crate) registry: RpcRegistry<S, U, C>,
    auth: A,
    pub(crate) csrf: CsrfPolicy,
    pub(crate) config: ServerConfig,
    rpc_prefix_clean: String,
}

/// Sans-I/O RPC server handler (`Clone + Send + Sync + 'static` on native; `?Send` on `wasm32`).
///
/// Works identically inside `nativeview-http-hyper`, mounted in `axum::Router::nest_service` or
/// `route_service`, in-process via [`crate::DirectTransport`], or compiled to `wasm32-wasip2`.
pub struct Server<S, U, A, C = CborCodec> {
    pub(crate) inner: Arc<ServerInner<S, U, A, C>>,
}

impl<S, U, A, C> Clone for Server<S, U, A, C> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<S, U, A, C> Server<S, U, A, C>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    /// Creates a [`Server`], validating that every configured [`crate::FormRoute`] targets a form-enabled procedure.
    pub fn new(
        state: S,
        registry: RpcRegistry<S, U, C>,
        auth: A,
        csrf: CsrfPolicy,
        config: ServerConfig,
    ) -> Self {
        for route in &config.form_routes {
            let lookup = registry.lookup_index(route.proc_name());
            assert!(
                lookup.is_some(),
                "FormRoute `{}` targets unregistered procedure `{}`",
                route.path(),
                route.proc_name()
            );
            let idx = lookup.expect("checked Some above");
            assert!(
                registry.entry_at(idx).supports_form(),
                "FormRoute `{}` targets procedure `{}` registered without `register_with_form`",
                route.path(),
                route.proc_name()
            );
        }

        let rpc_prefix_clean = normalize_prefix(&config.rpc_prefix);
        let server_id = NEXT_SERVER_ID.fetch_add(1, Ordering::Relaxed);
        Self {
            inner: Arc::new(ServerInner {
                server_id,
                state,
                registry,
                auth,
                csrf,
                config,
                rpc_prefix_clean,
            }),
        }
    }

    /// Returns the server's immutable [`ServerConfig`].
    #[inline]
    pub fn config(&self) -> &ServerConfig {
        &self.inner.config
    }
    /// Returns the normalized RPC URL prefix (e.g. `"/rpc"`).
    #[inline]
    pub fn rpc_prefix(&self) -> &str {
        &self.inner.rpc_prefix_clean
    }
    /// Returns a reference to the shared application state `S`.
    #[inline]
    pub fn state(&self) -> &S {
        &self.inner.state
    }
    /// Returns the server's configured [`CsrfPolicy`].
    #[inline]
    pub fn csrf(&self) -> &CsrfPolicy {
        &self.inner.csrf
    }
    /// Returns the compiled immutable [`RpcRegistry`].
    #[inline]
    pub fn registry(&self) -> &RpcRegistry<S, U, C> {
        &self.inner.registry
    }

    /// Applies opt-in CORS response headers when `ServerConfig::cors` is enabled and `req_headers`
    /// contains a single allowed `Origin`. Safe to call on error responses (`401`, `404`, `413`,
    /// `408`) so browsers expose error statuses and `Nv-Error-Kind` instead of opaque `TypeError`.
    pub fn apply_cors_headers(&self, req_headers: &HeaderMap, resp: &mut Response<Bytes>) {
        if let Some(cors) = &self.inner.config.cors {
            cors.apply_if_allowed(req_headers, resp);
        }
    }

    /// Builds a Connect-compatible JSON protocol error HTTP response, applying this server's
    /// configured [`ServerConfig::error_sanitizer`] hook if installed.
    #[inline]
    pub fn protocol_error_response(&self, status: RpcStatus, message: &str) -> Response<Bytes> {
        protocol_error_response_sanitized(
            status,
            message,
            self.inner.config.error_sanitizer.as_ref(),
        )
    }

    /// Converts a [`PreflightError`] into an HTTP response, attaching opt-in CORS headers ONLY
    /// when the rejection occurred on an admitted CORS RPC route (never on `FormRoute`, non-RPC
    /// `404`s, or rejected `OPTIONS` preflights).
    pub fn preflight_error_response(&self, err: PreflightError) -> Response<Bytes> {
        let origin_idx = err.cors_origin_idx;
        let mut resp = err.into_response_with_sanitizer(self.inner.config.error_sanitizer.as_ref());
        if let (Some(cors), Some(idx)) = (&self.inner.config.cors, origin_idx) {
            cors.apply_origin_headers(idx, &mut resp);
        }
        resp
    }

    /// Applies opt-in CORS response headers carried on a validated [`PreparedRequest`] owned by
    /// this server (e.g. when a streaming adapter hits a `413` or `408` body read error).
    pub fn apply_prepared_cors_headers(
        &self,
        prepared: &PreparedRequest<U>,
        resp: &mut Response<Bytes>,
    ) {
        self.apply_prepared_cors_token(prepared.cors_token(), resp);
    }

    /// Applies opt-in CORS response headers from a [`PreparedCors`] token captured before moving
    /// [`PreparedRequest`] into [`Self::execute_prepared`].
    pub fn apply_prepared_cors_token(&self, cors: PreparedCors, resp: &mut Response<Bytes>) {
        if cors.server_id != self.inner.server_id {
            return;
        }
        if let (Some(policy), Some(origin_idx)) = (&self.inner.config.cors, cors.origin_idx) {
            policy.apply_origin_headers(origin_idx, resp);
        }
    }

    /// Resolves route, method (`POST`), CSRF, `Content-Type`, registry entry, and principal
    /// BEFORE reading the HTTP request body.
    ///
    /// When `nested_rpc` is `true` (e.g. `axum::Router::nest_service("/rpc", ...)`), the
    /// configured `rpc_prefix` has already been stripped from `parts.uri.path()`.
    pub async fn preflight_request(
        &self,
        parts: &mut http::request::Parts,
        nested_rpc: bool,
    ) -> Result<PreparedRequest<U>, PreflightError>
    where
        C: CodecFormat,
    {
        let path = parts.uri.path();

        if !nested_rpc
            && let Some((route_idx, route)) = self
                .inner
                .config
                .form_routes
                .iter()
                .enumerate()
                .find(|(_, r)| r.path() == path)
        {
            return self.preflight_form_parts(parts, route_idx, route).await;
        }

        self.preflight_rpc_parts(parts, nested_rpc).await
    }

    async fn preflight_rpc_parts(
        &self,
        parts: &mut http::request::Parts,
        nested_rpc: bool,
    ) -> Result<PreparedRequest<U>, PreflightError>
    where
        C: CodecFormat,
    {
        // Match route prefix BEFORE method check so `GET /favicon.ico` returns `404 Not Found`
        // rather than `405 Method Not Allowed (Allow: POST)` (RFC 9110 §15.5.6).
        let proc_name = if nested_rpc {
            strip_rpc_prefix(parts.uri.path(), "")
        } else {
            strip_rpc_prefix(parts.uri.path(), &self.inner.rpc_prefix_clean)
        };
        let Some(proc_name) = proc_name else {
            return Err(PreflightError::protocol(
                RpcStatus::NotFound,
                "unknown RPC route",
            ));
        };

        if parts.method == Method::OPTIONS
            && let Some(cors) = &self.inner.config.cors
        {
            // Validate CORS preflight origin/method BEFORE checking procedure existence so
            // untrusted origins cannot use 403 vs 404 to enumerate private procedure names.
            let origin_idx = cors
                .check_preflight(&parts.headers)
                .map_err(|reason| PreflightError::protocol(RpcStatus::PermissionDenied, reason))?;
            if self.inner.registry.lookup_index(proc_name).is_none() {
                return Err(PreflightError::protocol(
                    RpcStatus::NotFound,
                    "unknown RPC procedure",
                ));
            }
            return Ok(PreparedRequest {
                server_id: self.inner.server_id,
                kind: PreparedKind::CorsPreflight { origin_idx },
            });
        }

        let cors_enabled = self.inner.config.cors.is_some();
        let is_get = parts.method == Method::GET;
        if parts.method != Method::POST && !is_get {
            // Emit a uniform `Allow` header without looking up `proc_name` so unauthenticated
            // callers cannot probe whether a procedure exists or is a Query vs Action.
            return Err(PreflightError::method_not_allowed(
                "RPC endpoints require HTTP GET (Query) or POST",
                true,
                cors_enabled,
            ));
        }

        let cors_origin_idx = if let Some(cors) = &self.inner.config.cors {
            cors.match_origin(&parts.headers).map_err(|_| {
                PreflightError::protocol(
                    RpcStatus::PermissionDenied,
                    "duplicate or invalid Origin header",
                )
            })?
        } else {
            None
        };

        if is_get {
            validate_accept_header(&parts.headers, C::CONTENT_TYPE)
                .map_err(|msg| PreflightError::not_acceptable(msg).with_cors_origin(cors_origin_idx))?;
            if let (Some(cors), Some(origin_idx)) = (&self.inner.config.cors, cors_origin_idx) {
                cors.check_get_rpc_headers(
                    &mut parts.headers,
                    origin_idx,
                    self.inner.csrf.allows_cookies(),
                )?;
            } else {
                check_same_origin_get_headers(&mut parts.headers, &self.inner.csrf)?;
            }
        } else if let (Some(cors), Some(origin_idx)) = (&self.inner.config.cors, cors_origin_idx) {
            cors.check_rpc_headers(
                &mut parts.headers,
                C::CONTENT_TYPE,
                origin_idx,
                self.inner.csrf.allows_cookies(),
            )?;
        } else {
            let verdict = self
                .inner
                .csrf
                .check_content_type_and_origin(&parts.method, &parts.headers, C::CONTENT_TYPE)
                .map_err(|rej| PreflightError::protocol(rej.status, rej.reason))?;
            if verdict.bypassed_via_bearer {
                parts.headers.remove(COOKIE);
            }
        }

        let Some(entry_idx) = self.inner.registry.lookup_index(proc_name) else {
            return Err(
                PreflightError::protocol(RpcStatus::NotFound, "unknown RPC procedure")
                    .with_cors_origin(cors_origin_idx),
            );
        };
        let entry = self.inner.registry.entry_at(entry_idx);

        if is_get && entry.effect == Effect::Action {
            return Err(PreflightError::method_not_allowed(
                "Action RPC procedures require HTTP POST",
                false,
                cors_enabled,
            )
            .with_cors_origin(cors_origin_idx));
        }
        if !is_get && has_early_data_header(&parts.headers) {
            return Err(
                PreflightError::too_early("0-RTT Early-Data is not permitted on POST RPC requests")
                    .with_cors_origin(cors_origin_idx),
            );
        }

        let get_body = if is_get {
            Some(decode_get_rpc_body(
                parts.uri.query(),
                self.inner.config.max_body_bytes,
                cors_origin_idx,
            )?)
        } else {
            None
        };

        // Strip credentials before auth and handler execution for `Public` CDN-cacheable
        // procedures so a logged-in user's response can never poison a shared cache.
        if matches!(entry.cache_policy, QueryCachePolicy::Public { .. }) {
            parts.headers.remove(COOKIE);
            parts.headers.remove(AUTHORIZATION);
        }

        let principal = self
            .resolve_principal(&parts.headers)
            .await
            .map_err(|err| err.with_cors_origin(cors_origin_idx))?;
        Ok(PreparedRequest {
            server_id: self.inner.server_id,
            kind: PreparedKind::Rpc {
                entry_idx,
                principal,
                headers: core::mem::take(&mut parts.headers),
                cors_origin_idx,
                get_body,
            },
        })
    }

    /// Executes a request already validated by [`Self::preflight_request`] with its bounded `body`.
    pub async fn execute_prepared(
        &self,
        prepared: PreparedRequest<U>,
        body: Bytes,
    ) -> Response<Bytes>
    where
        C: CodecFormat,
    {
        if prepared.server_id != self.inner.server_id {
            return self.protocol_error_response(
                RpcStatus::Internal,
                "PreparedRequest does not belong to this Server instance",
            );
        }

        if body.len() > self.inner.config.max_body_bytes && prepared.needs_body() {
            let mut resp = self.protocol_error_response(
                RpcStatus::PayloadTooLarge,
                "request body exceeds configured max_body_bytes",
            );
            self.apply_prepared_cors_headers(&prepared, &mut resp);
            return resp;
        }

        match prepared.kind {
            PreparedKind::CorsPreflight { origin_idx } => match &self.inner.config.cors {
                Some(cors) => cors.preflight_response(origin_idx),
                None => self.protocol_error_response(RpcStatus::Internal, "CORS policy unavailable"),
            },
            PreparedKind::Rpc {
                entry_idx,
                principal,
                headers,
                cors_origin_idx,
                get_body,
            } => {
                let is_get = get_body.is_some();
                let effective_body = get_body.unwrap_or(body);
                let mut resp = self
                    .execute_rpc_entry(entry_idx, principal, headers, effective_body, is_get)
                    .await;
                if let (Some(cors), Some(origin_idx)) = (&self.inner.config.cors, cors_origin_idx) {
                    cors.apply_origin_headers(origin_idx, &mut resp);
                }
                resp
            }
            PreparedKind::Form {
                entry_idx,
                route_idx,
                principal,
                headers,
            } => {
                let outcome = self
                    .execute_prepared_form_fields(entry_idx, route_idx, principal, headers, body)
                    .await;
                form_outcome_to_response(outcome)
            }
        }
    }

    /// Unified sans-I/O request handler dispatching both `/rpc/*` and registered `FormRoute`s.
    pub async fn handle_request(&self, req: Request<Bytes>) -> Response<Bytes>
    where
        C: CodecFormat,
    {
        let (mut parts, body) = req.into_parts();
        let prepared = match self.preflight_request(&mut parts, false).await {
            Ok(p) => p,
            Err(err) => return self.preflight_error_response(err),
        };
        self.execute_prepared(prepared, body).await
    }

    /// Handles a binary RPC HTTP request (`POST <rpc_prefix>/<Procedure::NAME>`).
    pub async fn handle_rpc_request(&self, req: Request<Bytes>) -> Response<Bytes>
    where
        C: CodecFormat,
    {
        let (mut parts, body) = req.into_parts();
        let prepared = match self.preflight_rpc_parts(&mut parts, false).await {
            Ok(p) => p,
            Err(err) => return self.preflight_error_response(err),
        };
        self.execute_prepared(prepared, body).await
    }

    /// Authenticates HTTP request headers via this server's [`AuthResolver`], stripping `Cookie`
    /// when a valid `Authorization: Bearer` header is present and failing closed on duplicate
    /// `Authorization` headers.
    pub async fn authenticate_headers(&self, headers: &HeaderMap) -> Result<U, PreflightError> {
        let has_bearer = match extract_bearer_token_strict(headers) {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(msg) => return Err(PreflightError::protocol(RpcStatus::PermissionDenied, msg)),
        };
        if has_bearer && headers.contains_key(COOKIE) {
            let mut stripped = headers.clone();
            stripped.remove(COOKIE);
            return self.resolve_principal(&stripped).await;
        }
        self.resolve_principal(headers).await
    }

    pub(crate) async fn resolve_principal(&self, headers: &HeaderMap) -> Result<U, PreflightError> {
        if let Some(res) = self.inner.auth.try_resolve_sync(&self.inner.state, headers) {
            return res.map_err(|err| PreflightError::protocol(err.status, err.message));
        }
        self.inner
            .auth
            .resolve(&self.inner.state, headers)
            .await
            .map_err(|err| PreflightError::protocol(err.status, err.message))
    }

    pub(crate) fn fire_invalidation_hook(&self, invalidated: &nativeview_rpc::TagSink) {
        if invalidated.is_empty() {
            return;
        }
        if let Some(hook) = &self.inner.config.invalidation_hook {
            hook(invalidated.as_slice(), invalidated.is_overflow_all());
        }
    }

    pub(crate) async fn execute_rpc_entry(
        &self,
        entry_idx: usize,
        principal: U,
        headers: HeaderMap,
        body: Bytes,
        is_get: bool,
    ) -> Response<Bytes>
    where
        C: CodecFormat,
    {
        let Some(entry) = self.inner.registry.entry_get(entry_idx) else {
            return self.protocol_error_response(
                RpcStatus::Internal,
                "invalid prepared RPC entry index",
            );
        };
        let if_none_match = if is_get && entry.cache_policy.emits_etag() {
            extract_if_none_match(&headers)
        } else {
            Vec::new()
        };
        let tags = match entry.effect {
            Effect::Query => TagCollector::noop(),
            Effect::Action => TagCollector::active(),
        };
        let cx = Cx::new(self.inner.state.clone(), principal, headers, tags);
        let outcome = entry.call_rpc(cx, body).await;
        if entry.effect == Effect::Action
            && let crate::registry::RpcHandlerOutcome::Ok { ref invalidated, .. } = outcome
        {
            self.fire_invalidation_hook(invalidated);
        }
        outcome_to_rpc_response::<C>(
            outcome,
            entry.cache_policy,
            is_get,
            self.inner.config.cors.is_some(),
            &if_none_match,
            self.inner.config.error_sanitizer.as_ref(),
        )
    }
}
