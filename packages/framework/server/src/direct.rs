//! In-process [`nativeview_rpc::Transport`] (`DirectTransport`) for SSR loaders and integration tests.

use bytes::Bytes;
use http::header::CONTENT_TYPE;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request};
use nativeview_rpc::{
    format_rpc_path, BoxFuture, CborCodec, CodecFormat, Effect, MaybeSend, MaybeSync, ProcId,
    RawCall, RawReply, RpcStatus, TagSink, Transport, TransportError,
};

use crate::auth::{make_bearer_header, AuthResolver};
use crate::registry::{Cx, TagCollector};
use crate::response::{outcome_to_raw_reply, parse_rpc_http_reply, protocol_error_raw_reply};
use crate::server::Server;

#[derive(Clone)]
enum DirectMode<U> {
    /// Trusted in-process SSR mode: skips browser CSRF checks for read-only
    /// [`nativeview_rpc::Effect::Query`] calls so SSR loaders can forward navigation `Cookie` +
    /// `Sec-Fetch-Site: cross-site` headers safely. Rejects [`nativeview_rpc::Effect::Action`] unless
    /// explicitly enabled via [`DirectTransport::allow_trusted_actions`].
    Trusted {
        principal_override: Option<U>,
        allow_actions: bool,
    },
    /// Strict HTTP mode: routes every call through [`Server::handle_rpc_request`] with full CSRF,
    /// `Content-Type`, and [`AuthResolver`] checks.
    StrictHttp,
}

/// In-process [`Transport`] executing directly against a [`Server`].
///
/// Use [`Self::new`] (trusted SSR mode, read-only queries by default) or [`Self::strict_http`]
/// (full HTTP CSRF/auth simulation). Because the mode is mutually exclusive by construction,
/// pre-resolved principals can never be silently dropped under strict HTTP mode.
///
/// # Examples
///
/// ```rust
/// use nativeview_server::{AnonymousAuth, CsrfPolicy, DirectTransport, RpcRegistry, Server, ServerConfig};
///
/// let server = Server::new(
///     (),
///     RpcRegistry::<(), ()>::builder().build(),
///     AnonymousAuth,
///     CsrfPolicy::bearer_only(),
///     ServerConfig::default(),
/// );
/// let _transport = DirectTransport::new(server);
/// ```
pub struct DirectTransport<S, U, A, C = CborCodec> {
    server: Server<S, U, A, C>,
    default_headers: HeaderMap,
    mode: DirectMode<U>,
}

impl<S, U: Clone, A, C> Clone for DirectTransport<S, U, A, C> {
    fn clone(&self) -> Self {
        Self {
            server: self.server.clone(),
            default_headers: self.default_headers.clone(),
            mode: self.mode.clone(),
        }
    }
}

impl<S, U, A, C> DirectTransport<S, U, A, C>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    /// Creates a trusted in-process transport for SSR loaders (read-only queries allowed without
    /// browser CSRF checks; actions require [`Self::allow_trusted_actions`] or [`Self::strict_http`]).
    pub fn new(server: Server<S, U, A, C>) -> Self {
        Self {
            server,
            default_headers: HeaderMap::new(),
            mode: DirectMode::Trusted {
                principal_override: None,
                allow_actions: false,
            },
        }
    }

    /// Creates a trusted in-process transport backed by an already-authenticated principal,
    /// bypassing [`AuthResolver`].
    pub fn with_principal(server: Server<S, U, A, C>, principal: U) -> Self {
        Self {
            server,
            default_headers: HeaderMap::new(),
            mode: DirectMode::Trusted {
                principal_override: Some(principal),
                allow_actions: false,
            },
        }
    }

    /// Creates a strict HTTP in-process transport that routes calls through
    /// [`Server::handle_rpc_request`] with identical CSRF, `Content-Type`, and auth enforcement
    /// as live HTTP requests.
    pub fn strict_http(server: Server<S, U, A, C>) -> Self {
        Self {
            server,
            default_headers: HeaderMap::new(),
            mode: DirectMode::StrictHttp,
        }
    }

    /// Opts a trusted in-process transport into executing state-mutating [`nativeview_rpc::Effect::Action`]
    /// procedures without browser CSRF checks (e.g. trusted backend jobs or tests).
    ///
    /// Has no effect on [`Self::strict_http`] transports, which always enforce CSRF on actions.
    pub fn allow_trusted_actions(mut self, allow: bool) -> Self {
        if let DirectMode::Trusted { allow_actions, .. } = &mut self.mode {
            *allow_actions = allow;
        }
        self
    }

    /// Attaches a default HTTP header forwarded on every in-process call.
    pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.default_headers.insert(name, value);
        self
    }

    /// Validates and attaches an `Authorization: Bearer <token>` header on every in-process call.
    pub fn with_bearer_token(mut self, token: &str) -> Result<Self, TransportError> {
        let val = make_bearer_header(token)?;
        self.default_headers.insert(http::header::AUTHORIZATION, val);
        Ok(self)
    }
}

impl<S, U, A, C> Transport for DirectTransport<S, U, A, C>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
{
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let proc_name = req.name;
        let content_type = req.content_type;
        let body = req.body;

        Box::pin(async move {
            match &self.mode {
                DirectMode::StrictHttp => {
                    let path = format_rpc_path(self.server.rpc_prefix(), proc_name);
                    let mut http_req = Request::builder()
                        .method(Method::POST)
                        .uri(&path)
                        .body(body)
                        .map_err(|err| TransportError::new(err.to_string()))?;
                    *http_req.headers_mut() = self.default_headers.clone();
                    let media = HeaderValue::from_maybe_shared(Bytes::from_static(content_type.as_bytes()))
                        .map_err(|err| TransportError::new(err.to_string()))?;
                    http_req.headers_mut().insert(CONTENT_TYPE, media);
                    let resp = self.server.handle_rpc_request(http_req).await;
                    let (parts, body) = resp.into_parts();
                    Ok(parse_rpc_http_reply(parts.status, &parts.headers, body))
                }
                DirectMode::Trusted {
                    principal_override,
                    allow_actions,
                } => {
                    self.server
                        .execute_trusted_direct(
                            proc_name,
                            content_type,
                            self.default_headers.clone(),
                            principal_override.clone(),
                            *allow_actions,
                            body,
                        )
                        .await
                }
            }
        })
    }
}

impl<S, U, A, C> Server<S, U, A, C>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    /// Executes a binary RPC call directly by [`ProcId`] with zero `http::Response` allocation
    /// and zero ASCII-hex `Nv-Invalidate` round-trip.
    ///
    /// Does NOT invoke `ServerConfig::invalidation_hook`; instead returns `Option<TagSink>` so
    /// multiplexed wire servers (e.g. `nativeview-rpc-wire`) can broadcast invalidations while excluding
    /// the originating peer session.
    pub async fn execute_raw_rpc(
        &self,
        proc_id: ProcId,
        mut headers: HeaderMap,
        body: Bytes,
    ) -> (RawReply, Option<TagSink>)
    where
        C: CodecFormat,
    {
        let sanitizer = self.inner.config.error_sanitizer.as_ref();
        if body.len() > self.inner.config.max_body_bytes {
            return (
                protocol_error_raw_reply(
                    RpcStatus::PayloadTooLarge,
                    "request body exceeds configured max_body_bytes",
                    sanitizer,
                ),
                None,
            );
        }
        let Some(entry_idx) = self.inner.registry.lookup_index_by_id(proc_id) else {
            return (
                protocol_error_raw_reply(RpcStatus::NotFound, "unknown RPC procedure", sanitizer),
                None,
            );
        };
        let principal = match self.authenticate_mut_headers(&mut headers).await {
            Ok(p) => p,
            Err(err) => {
                return (
                    protocol_error_raw_reply(err.status, &err.message, sanitizer),
                    None,
                );
            }
        };
        self.execute_rpc_entry_raw(entry_idx, principal, headers, body)
            .await
    }

    async fn execute_rpc_entry_raw(
        &self,
        entry_idx: usize,
        principal: U,
        headers: HeaderMap,
        body: Bytes,
    ) -> (RawReply, Option<TagSink>) {
        let sanitizer = self.inner.config.error_sanitizer.as_ref();
        let Some(entry) = self.inner.registry.entry_get(entry_idx) else {
            return (
                protocol_error_raw_reply(
                    RpcStatus::Internal,
                    "invalid prepared RPC entry index",
                    sanitizer,
                ),
                None,
            );
        };
        let tags = match entry.effect {
            Effect::Query => TagCollector::noop(),
            Effect::Action => TagCollector::active(),
        };
        let cx = Cx::new(self.state().clone(), principal, headers, tags);
        let outcome = entry.call_rpc(cx, body).await;
        outcome_to_raw_reply(entry.effect, outcome, sanitizer)
    }

    pub(crate) async fn execute_trusted_direct(
        &self,
        proc_name: &str,
        content_type: &str,
        mut headers: HeaderMap,
        principal_override: Option<U>,
        allow_actions: bool,
        body: Bytes,
    ) -> Result<RawReply, TransportError>
    where
        C: CodecFormat,
    {
        let sanitizer = self.inner.config.error_sanitizer.as_ref();
        if !crate::media::matches_content_type(content_type, C::CONTENT_TYPE) {
            return Ok(protocol_error_raw_reply(
                RpcStatus::UnsupportedMediaType,
                "unsupported RPC Content-Type",
                sanitizer,
            ));
        }
        if body.len() > self.inner.config.max_body_bytes {
            return Ok(protocol_error_raw_reply(
                RpcStatus::PayloadTooLarge,
                "request body exceeds configured max_body_bytes",
                sanitizer,
            ));
        }
        let Some(entry_idx) = self.inner.registry.lookup_index(proc_name) else {
            return Ok(protocol_error_raw_reply(
                RpcStatus::NotFound,
                "unknown RPC procedure",
                sanitizer,
            ));
        };
        // Enforce Action guard against the registry's authoritative metadata rather than
        // trusting the caller-supplied `RawCall.effect`.
        if self.inner.registry.entry_at(entry_idx).effect == Effect::Action && !allow_actions {
            return Err(TransportError::new(
                "trusted DirectTransport blocks Action calls by default to prevent GET-triggered SSR mutations; use allow_trusted_actions(true) or DirectTransport::strict_http()",
            ));
        }
        let principal = match principal_override {
            Some(p) => {
                if let Err(err) = crate::cache::strip_cookie_for_auth(&mut headers, true) {
                    return Ok(protocol_error_raw_reply(
                        err.status,
                        &err.message,
                        sanitizer,
                    ));
                }
                p
            }
            None => match self.authenticate_mut_headers(&mut headers).await {
                Ok(p) => p,
                Err(err) => {
                    return Ok(protocol_error_raw_reply(
                        err.status,
                        &err.message,
                        sanitizer,
                    ));
                }
            },
        };
        let (reply, sink) = self
            .execute_rpc_entry_raw(entry_idx, principal, headers, body)
            .await;
        if let Some(ref invalidated) = sink {
            self.fire_invalidation_hook(invalidated);
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use core::task::{Context, Poll, Waker};
    use http::header::{AUTHORIZATION, COOKIE};
    use nativeview_rpc::{
        CONTENT_TYPE_CBOR, CborCodec, DomainStatus, Procedure, ReplyKind, RpcCodec, procedures,
    };

    use super::*;
    use crate::{AuthError, CsrfPolicy, RpcRegistry, ServerConfig, extract_cookie_value};

    #[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
    struct DirectErr;

    impl DomainStatus for DirectErr {
        fn rpc_status(&self) -> RpcStatus {
            RpcStatus::InvalidArgument
        }
    }

    procedures! {
        query DirectPing = "direct.v1.Health/Ping" (u64) -> u64, DirectErr;
    }

    #[derive(Clone)]
    struct CookieOnlyAuth;

    impl AuthResolver<(), String> for CookieOnlyAuth {
        fn resolve<'a>(
            &'a self,
            _state: &'a (),
            headers: &'a HeaderMap,
        ) -> BoxFuture<'a, Result<String, AuthError>> {
            let res = if let Some(c) = extract_cookie_value(headers, "nv_session") {
                Ok(c.to_owned())
            } else {
                Err(AuthError::unauthenticated("missing cookie"))
            };
            Box::pin(async move { res })
        }
    }

    fn poll_ready<F: core::future::Future>(fut: F) -> F::Output {
        let mut fut = core::pin::pin!(fut);
        let mut cx = Context::from_waker(Waker::noop());
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(out) => out,
            Poll::Pending => panic!("unexpected Pending"),
        }
    }

    #[test]
    fn execute_trusted_direct_rejects_duplicate_authorization_and_strips_cookie_for_bearer() {
        let mut reg = RpcRegistry::<(), String>::builder();
        reg.register::<DirectPing, _, _>(|cx: Cx<(), String>, n: u64| async move {
            assert!(!cx.headers.contains_key(COOKIE));
            Ok(n + 1)
        });
        let server = Server::new(
            (),
            reg.build(),
            CookieOnlyAuth,
            CsrfPolicy::allow_origins(["https://app.example.com"]),
            ServerConfig::default(),
        );
        let mut body = Vec::new();
        CborCodec::default().encode_into(&1u64, &mut body).unwrap();
        let body = Bytes::from(body);

        // 1. Duplicate Authorization fails closed (403) in execute_trusted_direct.
        let mut dup = HeaderMap::new();
        dup.append(AUTHORIZATION, HeaderValue::from_static("Bearer tok1"));
        dup.append(AUTHORIZATION, HeaderValue::from_static("Bearer tok2"));
        let dup_reply = poll_ready(server.execute_trusted_direct(
            DirectPing::NAME,
            CONTENT_TYPE_CBOR,
            dup.clone(),
            None,
            false,
            body.clone(),
        ))
        .expect("protocol reply");
        assert_eq!(dup_reply.http_status, RpcStatus::PermissionDenied.http_status());
        assert_eq!(dup_reply.kind, ReplyKind::Protocol);

        // Even with principal_override = Some, duplicate Authorization fails closed (403).
        let dup_override = poll_ready(server.execute_trusted_direct(
            DirectPing::NAME,
            CONTENT_TYPE_CBOR,
            dup,
            Some("preauthed".to_owned()),
            false,
            body.clone(),
        ))
        .expect("protocol reply");
        assert_eq!(
            dup_override.http_status,
            RpcStatus::PermissionDenied.http_status()
        );

        // 2. Bearer + Cookie strips Cookie before AuthResolver (CookieOnlyAuth fails with 401).
        let mut both = HeaderMap::new();
        both.insert(AUTHORIZATION, HeaderValue::from_static("Bearer tok1"));
        both.insert(COOKIE, HeaderValue::from_static("nv_session=stolen"));
        let stripped_reply = poll_ready(server.execute_trusted_direct(
            DirectPing::NAME,
            CONTENT_TYPE_CBOR,
            both,
            None,
            false,
            body,
        ))
        .expect("protocol reply");
        assert_eq!(
            stripped_reply.http_status,
            RpcStatus::Unauthenticated.http_status()
        );
    }
}
