//! Framework-agnostic HTTP/1.1 & HTTP/2 `hyper::service::Service` ([`SyncLiveHttpService`]) and
//! its configuration ([`SyncLiveHttpConfig`]).

use core::time::Duration;
#[cfg(any(feature = "dioxus", feature = "view"))]
use core::convert::Infallible;
#[cfg(any(feature = "dioxus", feature = "view"))]
use core::future::Future;
#[cfg(any(feature = "dioxus", feature = "view"))]
use core::pin::Pin;
#[cfg(any(feature = "dioxus", feature = "view"))]
use std::sync::Arc;

#[cfg(any(feature = "dioxus", feature = "view"))]
use bytes::Bytes;
#[cfg(any(feature = "dioxus", feature = "view"))]
use http::header::{AUTHORIZATION, SET_COOKIE};
#[cfg(any(feature = "dioxus", feature = "view"))]
use http::{HeaderValue, Method, Request, Response};
#[cfg(any(feature = "dioxus", feature = "view"))]
use hyper::body::Body;
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_backend_web::WebBackend;
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_http_hyper::{body_read_error_response, collect_body_limited_timeout, HttpBody};
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_rpc::{CborCodec, CodecFormat, RpcStatus};
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_server::{extract_cookie_value, protocol_error_response, AuthResolver, Server};
use nativeview_sync::RoomId;
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_sync::{AllowAllPolicy, RoomPolicy};

#[cfg(any(feature = "dioxus", feature = "view"))]
use super::{
    live_form_outcome_to_response, open_html_dsd_stream_with_kind, LiveSessionRegistry,
};
use super::{DEFAULT_LIVE_SESSION_COOKIE, DEFAULT_LIVE_SESSION_QUERY, DEFAULT_MAX_LIVE_SESSIONS};
use crate::host_session::DEFAULT_UI_HOST_CHANNEL_CAP;
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::host_session::{HostAppFactoryKind, UiHostPool};
#[cfg(feature = "dioxus")]
use crate::host_session::UiHostAppFactory;
#[cfg(feature = "view")]
use crate::host_session::ViewUiHostAppFactory;
use crate::projection::HtmlDsdConfig;
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::registry::RoomRegistry;
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::SyncServerError;

/// Configuration for [`SyncLiveHttpService`].
#[derive(Clone)]
pub struct SyncLiveHttpConfig {
    pub live_path: String,
    pub room_id: RoomId,
    pub dsd_config: HtmlDsdConfig,
    pub channel_cap: usize,
    pub body_read_timeout: Duration,
    /// Cookie name minted on HTTP/2 `GET <live_path>` (`HttpOnly; SameSite=Lax`) for zero-JS forms.
    pub live_cookie_name: String,
    /// `Path=` attribute stamped onto the live session cookie (default `"/"`).
    pub cookie_path: String,
    /// Stamp `; Secure` on the live session `Set-Cookie` header (enable under TLS in production).
    pub secure_cookies: bool,
    /// Query parameter name on `<form action="...?nv_live_session=<tok>">` for multi-tab isolation.
    pub live_query_param: &'static str,
    /// Optional explicit request header override (never falls back to a room-global key).
    pub session_header: Option<&'static str>,
    /// Bounded cap on concurrent entries inside [`LiveSessionRegistry`].
    pub max_live_sessions: usize,
}

impl SyncLiveHttpConfig {
    pub fn new(live_path: impl Into<String>, room_id: RoomId) -> Self {
        Self {
            live_path: live_path.into(),
            room_id,
            dsd_config: HtmlDsdConfig::default(),
            channel_cap: DEFAULT_UI_HOST_CHANNEL_CAP,
            body_read_timeout: Duration::from_secs(30),
            live_cookie_name: DEFAULT_LIVE_SESSION_COOKIE.to_owned(),
            cookie_path: "/".to_owned(),
            secure_cookies: false,
            live_query_param: DEFAULT_LIVE_SESSION_QUERY,
            session_header: None,
            max_live_sessions: DEFAULT_MAX_LIVE_SESSIONS,
        }
    }

    pub fn with_secure_cookies(mut self, secure: bool) -> Self {
        self.secure_cookies = secure;
        self
    }

    pub fn with_cookie_path(mut self, path: impl Into<String>) -> Self {
        let p = path.into();
        if p.starts_with('/') && !p.contains([';', '\r', '\n']) {
            self.cookie_path = p;
        }
        self
    }
}

/// Framework-agnostic HTTP/1.1 & HTTP/2 [`hyper::service::Service`] combining:
/// 1. `GET <live_path>` -> `AuthResolver`-authenticated zero-JS [`crate::HtmlDsdProjection`] stream
///    (HTTP/2+ live with per-stream opaque `Set-Cookie`, HTTP/1.1 PRG fallback).
/// 2. `POST <FormRoute>` -> zero-body-read [`nativeview_server::Server::preflight_request`] +
///    [`nativeview_server::Server::execute_prepared_form`] emitting `204 No Content` ONLY when that
///    exact stream's opaque token is currently live, otherwise `303 See Other`.
/// 3. All other paths -> zero-body-read preflight + [`nativeview_server::Server::execute_prepared`]
///    with accurate `413` / `408` / `400` + CORS headers on body read errors.
#[cfg(any(feature = "dioxus", feature = "view"))]
pub struct SyncLiveHttpService<S, U, A, P = AllowAllPolicy, C = CborCodec>
where
    P: RoomPolicy + Send + 'static,
{
    server: Server<S, U, A, C>,
    registry: RoomRegistry<P>,
    ui_pool: UiHostPool,
    app_factory: HostAppFactoryKind,
    web_backend_factory: Arc<dyn Fn() -> WebBackend + Send + Sync>,
    live_sessions: LiveSessionRegistry,
    config: SyncLiveHttpConfig,
}

#[cfg(any(feature = "dioxus", feature = "view"))]
impl<S, U, A, P, C> Clone for SyncLiveHttpService<S, U, A, P, C>
where
    P: RoomPolicy + Send + 'static,
{
    fn clone(&self) -> Self {
        Self {
            server: self.server.clone(),
            registry: self.registry.clone(),
            ui_pool: self.ui_pool.clone(),
            app_factory: self.app_factory.clone(),
            web_backend_factory: Arc::clone(&self.web_backend_factory),
            live_sessions: self.live_sessions.clone(),
            config: self.config.clone(),
        }
    }
}

#[cfg(any(feature = "dioxus", feature = "view"))]
impl<S, U, A, P, C> SyncLiveHttpService<S, U, A, P, C>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U> + Send + Sync + 'static,
    P: RoomPolicy + Send + 'static,
    C: CodecFormat,
{
    fn from_factory_kind(
        server: Server<S, U, A, C>,
        registry: RoomRegistry<P>,
        ui_pool: UiHostPool,
        app_factory: HostAppFactoryKind,
        web_backend_factory: Arc<dyn Fn() -> WebBackend + Send + Sync>,
        config: SyncLiveHttpConfig,
    ) -> Self {
        let live_sessions = LiveSessionRegistry::with_capacity(config.max_live_sessions);
        Self {
            server,
            registry,
            ui_pool,
            app_factory,
            web_backend_factory,
            live_sessions,
            config,
        }
    }

    /// Constructs a [`SyncLiveHttpService`] backed by a Dioxus [`UiHostAppFactory`].
    #[cfg(feature = "dioxus")]
    pub fn new(
        server: Server<S, U, A, C>,
        registry: RoomRegistry<P>,
        ui_pool: UiHostPool,
        app_factory: UiHostAppFactory,
        web_backend_factory: Arc<dyn Fn() -> WebBackend + Send + Sync>,
        config: SyncLiveHttpConfig,
    ) -> Self {
        Self::from_factory_kind(
            server,
            registry,
            ui_pool,
            HostAppFactoryKind::Dioxus(app_factory),
            web_backend_factory,
            config,
        )
    }

    /// Constructs a [`SyncLiveHttpService`] backed by a zero-Dioxus `nativeview-view`
    /// [`ViewUiHostAppFactory`].
    #[cfg(feature = "view")]
    pub fn new_view(
        server: Server<S, U, A, C>,
        registry: RoomRegistry<P>,
        ui_pool: UiHostPool,
        app_factory: ViewUiHostAppFactory,
        web_backend_factory: Arc<dyn Fn() -> WebBackend + Send + Sync>,
        config: SyncLiveHttpConfig,
    ) -> Self {
        Self::from_factory_kind(
            server,
            registry,
            ui_pool,
            HostAppFactoryKind::View(app_factory),
            web_backend_factory,
            config,
        )
    }

    #[inline]
    pub fn live_sessions(&self) -> &LiveSessionRegistry {
        &self.live_sessions
    }

    fn format_live_cookie(&self, value: &str, clear: bool) -> Option<HeaderValue> {
        if self.config.live_cookie_name.is_empty() {
            return None;
        }
        let mut s = format!(
            "{}={}; Path={}; HttpOnly; SameSite=Lax",
            self.config.live_cookie_name, value, self.config.cookie_path
        );
        if self.config.secure_cookies {
            s.push_str("; Secure");
        }
        if clear {
            s.push_str("; Max-Age=0");
        }
        HeaderValue::from_str(&s).ok()
    }

    fn extract_live_session_token(&self, parts: &http::request::Parts) -> Option<String> {
        if let Some(query) = parts.uri.query()
            && let Some(tok) = extract_query_param(query, self.config.live_query_param)
        {
            return Some(tok.to_owned());
        }
        if !parts.headers.contains_key(AUTHORIZATION)
            && !self.config.live_cookie_name.is_empty()
            && let Some(tok) = extract_cookie_value(&parts.headers, &self.config.live_cookie_name)
        {
            return Some(tok.to_owned());
        }
        if let Some(hdr) = self.config.session_header
            && let Some(tok) = parts
                .headers
                .get(hdr)
                .and_then(|v| v.to_str().ok())
                .filter(|s| !s.is_empty())
        {
            return Some(tok.to_owned());
        }
        None
    }

    async fn handle_request_inner<B>(&self, req: Request<B>) -> Response<HttpBody>
    where
        B: Body<Data = Bytes> + Unpin + Send + 'static,
        B::Error: core::fmt::Display,
    {
        let path = req.uri().path().to_owned();
        if req.method() == Method::GET && path == self.config.live_path {
            // Authenticate via `Server`'s `AuthResolver` BEFORE allocating any `UiHostPool` session!
            if let Err(err) = self.server.authenticate_headers(req.headers()).await {
                return self.server.preflight_error_response(err).map(HttpBody::full);
            }
            let web_factory = Arc::clone(&self.web_backend_factory);
            match open_html_dsd_stream_with_kind(
                req.version(),
                true,
                self.config.room_id,
                &self.registry,
                &self.ui_pool,
                self.app_factory.clone(),
                move || web_factory(),
                self.config.dsd_config.clone(),
                self.config.channel_cap,
                Some(&self.live_sessions),
            )
            .await
            {
                Ok((mut resp, handle)) => {
                    if let Some(token) = handle.session_token() {
                        if let Some(cookie) = self.format_live_cookie(token, false) {
                            resp.headers_mut().append(SET_COOKIE, cookie);
                        }
                    } else if let Some(clear_cookie) = self.format_live_cookie("", true) {
                        resp.headers_mut().append(SET_COOKIE, clear_cookie);
                    }
                    return resp;
                }
                Err(SyncServerError::PoolOverloaded) => {
                    return protocol_error_response(
                        RpcStatus::Unavailable,
                        "live UI session pool overloaded",
                    )
                    .map(HttpBody::full);
                }
                Err(err) => {
                    return protocol_error_response(RpcStatus::Internal, &err.to_string())
                        .map(HttpBody::full);
                }
            }
        }

        let (mut parts, body) = req.into_parts();
        let live_token = self.extract_live_session_token(&parts);

        // Zero-body-read preflight for BOTH `FormRoute` and RPC (enforcing method, CSRF/CORS,
        // `Content-Type`, and `AuthResolver` before polling a single byte from `body`).
        let prepared = match self.server.preflight_request(&mut parts, false).await {
            Ok(p) => p,
            Err(err) => {
                return self.server.preflight_error_response(err).map(HttpBody::full);
            }
        };
        let cors = prepared.cors_token();
        let is_form = prepared.is_form();

        let bytes = if prepared.needs_body() {
            let max_bytes = self.server.config().max_body_bytes;
            match collect_body_limited_timeout(body, max_bytes, self.config.body_read_timeout).await
            {
                Ok(b) => b,
                Err(err) => {
                    return body_read_error_response(&self.server, cors, err).map(HttpBody::full);
                }
            }
        } else {
            Bytes::new()
        };

        if is_form {
            let outcome = self.server.execute_prepared_form(prepared, bytes).await;
            let live_active = live_token
                .as_deref()
                .is_some_and(|tok| self.live_sessions.is_live_active(tok));
            return live_form_outcome_to_response(outcome, live_active).map(HttpBody::full);
        }

        self.server
            .execute_prepared(prepared, bytes)
            .await
            .map(HttpBody::full)
    }
}

#[cfg(any(feature = "dioxus", feature = "view"))]
fn extract_query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    if key.is_empty() {
        return None;
    }
    let mut found = None;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k == key {
            if found.is_some() || v.is_empty() {
                return None;
            }
            found = Some(v);
        }
    }
    found
}

#[cfg(any(feature = "dioxus", feature = "view"))]
impl<S, U, A, P, C, B> hyper::service::Service<Request<B>> for SyncLiveHttpService<S, U, A, P, C>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U> + Send + Sync + 'static,
    P: RoomPolicy + Send + 'static,
    C: CodecFormat,
    B: Body<Data = Bytes> + Unpin + Send + 'static,
    B::Error: core::fmt::Display,
{
    type Response = Response<HttpBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, req: Request<B>) -> Self::Future {
        let this = self.clone();
        Box::pin(async move { Ok(this.handle_request_inner(req).await) })
    }
}
