//! Zero-JS HTTP/2+ Declarative Shadow DOM live streaming + `nativeview-server` `FormRoute` HTTP adapter
//! (zero runtime `axum`, zero runtime `serde_json`).

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::{AUTHORIZATION, CACHE_CONTROL, SET_COOKIE};
use http::{HeaderValue, Method, Request, Response, StatusCode, Version};
use hyper::body::Body;
use nativeview_backend_web::{
    streaming_http_headers, StreamingMode, WebBackend, NV_STREAM_KEEPALIVE_COMMENT,
};
use nativeview_http_hyper::{body_read_error_response, collect_body_limited_timeout, HttpBody};
use nativeview_rpc::{CborCodec, CodecFormat, RpcStatus};
use nativeview_server::{
    extract_cookie_value, form_outcome_to_response, protocol_error_response, AuthResolver,
    FormOutcome, Server,
};
use nativeview_sync::{AllowAllPolicy, RoomId, RoomPolicy};
use nativeview_wire::generate_bearer_token;
use tokio::sync::{mpsc, watch};

use crate::host_session::{
    wait_session_shutdown, UiHostAppFactory, UiHostPool, DEFAULT_UI_HOST_CHANNEL_CAP,
};
use crate::projection::{HtmlDsdConfig, HtmlDsdProjection, ProjectionOutput};
use crate::registry::{current_epoch_ms, PresenceSubscription, RoomRegistry};
use crate::SyncServerError;

/// Default `Set-Cookie` / `Cookie` name binding a 0-JS HTTP/2+ live stream to its paired `FormRoute`.
pub const DEFAULT_LIVE_SESSION_COOKIE: &str = "nv_live_session";

/// Default form action query parameter name for multi-tab per-stream 0-JS isolation
/// (e.g. `<form method="post" action="/rooms/update-title?nv_live_session=<token>">`).
pub const DEFAULT_LIVE_SESSION_QUERY: &str = "nv_live_session";

/// Default hard upper bound on tracked entries inside [`LiveSessionRegistry`].
pub const DEFAULT_MAX_LIVE_SESSIONS: usize = 16_384;

/// RAII drop guard automatically clearing `live_active` and removing the opaque stream token from
/// [`LiveSessionRegistry`] when an HTTP/2 live response stream closes or drops.
pub struct LiveSessionGuard {
    registry: LiveSessionRegistry,
    token: String,
    live_active: Arc<AtomicBool>,
}

impl LiveSessionGuard {
    #[inline]
    pub fn token(&self) -> &str {
        &self.token
    }
}

impl Drop for LiveSessionGuard {
    fn drop(&mut self) {
        self.live_active.store(false, Ordering::Release);
        self.registry.unregister(&self.token);
    }
}

/// Bounded thread-safe registry mapping unique opaque per-stream tokens to live stream flags
/// (`Arc<AtomicBool>`) so concurrent HTTP/2 and HTTP/1.1 0-JS browsers remain strictly isolated
/// and closed/compacted streams never leak entries.
#[derive(Clone)]
pub struct LiveSessionRegistry {
    flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    max_entries: usize,
}

impl Default for LiveSessionRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveSessionRegistry {
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_MAX_LIVE_SESSIONS)
    }

    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            flags: Arc::new(Mutex::new(HashMap::new())),
            max_entries: max_entries.max(1),
        }
    }

    /// Registers `token -> live_active`, pruning inactive entries if at capacity. Returns `false`
    /// only if all `max_entries` slots are occupied by currently active streams.
    pub fn register(&self, token: impl Into<String>, live_active: Arc<AtomicBool>) -> bool {
        let mut guard = self.flags.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= self.max_entries {
            guard.retain(|_, flag| flag.load(Ordering::Acquire));
        }
        if guard.len() >= self.max_entries {
            return false;
        }
        guard.insert(token.into(), live_active);
        true
    }

    /// Mints a fresh CSPRNG per-stream token, registers it with bounded pruning, and returns an
    /// RAII [`LiveSessionGuard`] that unregisters the token automatically on drop.
    pub fn register_guarded(&self, live_active: Arc<AtomicBool>) -> Option<LiveSessionGuard> {
        let token = generate_bearer_token();
        if !self.register(token.clone(), Arc::clone(&live_active)) {
            return None;
        }
        Some(LiveSessionGuard {
            registry: self.clone(),
            token,
            live_active,
        })
    }

    pub fn is_live_active(&self, token: &str) -> bool {
        if token.is_empty() {
            return false;
        }
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(token)
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    pub fn unregister(&self, token: &str) {
        self.flags.lock().unwrap_or_else(|e| e.into_inner()).remove(token);
    }

    pub fn len(&self) -> usize {
        self.flags.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn active_count(&self) -> usize {
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|f| f.load(Ordering::Acquire))
            .count()
    }
}

/// Handle returned alongside an opened HTML DSD HTTP response so callers can inspect live status,
/// read the minted per-stream token (if registered), or close the stream deterministically.
pub struct LiveStreamHandle {
    live_active: Arc<AtomicBool>,
    shutdown_tx: watch::Sender<bool>,
    session_token: Option<String>,
}

impl LiveStreamHandle {
    #[inline]
    pub fn is_live_active(&self) -> bool { self.live_active.load(Ordering::Acquire) }
    #[inline]
    pub fn live_active_flag(&self) -> Arc<AtomicBool> { Arc::clone(&self.live_active) }
    #[inline]
    pub fn session_token(&self) -> Option<&str> { self.session_token.as_deref() }
    /// Signals unconditional stream shutdown via the dedicated `watch` channel.
    #[inline]
    pub fn close(&self) { let _ = self.shutdown_tx.send(true); }
}

/// Converts a [`nativeview_server::FormOutcome`] into an HTTP response paired with a live HTML DSD stream:
/// - `Redirect` -> **`204 No Content`** when `live_active == true` (for `target="nv-sink"` forms)
///   or **`303 See Other`** via [`nativeview_server::form_outcome_to_response`] when `live_active == false`.
/// - `ValidationFailed` / `DomainError` / `ProtocolError` -> delegated directly to
///   [`nativeview_server::form_outcome_to_response`] (zero duplicated mapping).
pub fn live_form_outcome_to_response(outcome: FormOutcome, live_active: bool) -> Response<Bytes> {
    if live_active && matches!(outcome, FormOutcome::Redirect { .. }) {
        return Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(CACHE_CONTROL, "no-store")
            .body(Bytes::new())
            .unwrap_or_else(|_| {
                protocol_error_response(RpcStatus::Internal, "failed to build 204 response")
            });
    }
    form_outcome_to_response(outcome)
}

/// Opens a zero-JS HTML Declarative Shadow DOM response (`HttpBody::Stream` on HTTP/2+ live, or
/// closed `HttpBody::Full` PRG fallback on HTTP/1.1) subscribed ONLY to `SyncDoc` mutations and
/// coarse presence metadata (**`PresenceSubscription::MetaOnly` — NEVER 30 Hz cursor ticks!**).
#[allow(clippy::too_many_arguments)]
pub async fn open_html_dsd_stream<P, MakeWeb>(
    http_version: Version,
    requested_live: bool,
    room_id: RoomId,
    registry: &RoomRegistry<P>,
    ui_pool: &UiHostPool,
    factory: UiHostAppFactory,
    make_web_backend: MakeWeb,
    config: HtmlDsdConfig,
    channel_cap: usize,
) -> Result<(Response<HttpBody>, LiveStreamHandle), SyncServerError>
where
    P: RoomPolicy + Send + 'static,
    MakeWeb: FnOnce() -> WebBackend + Send + 'static,
{
    open_html_dsd_stream_inner(
        http_version,
        requested_live,
        room_id,
        registry,
        ui_pool,
        factory,
        make_web_backend,
        config,
        channel_cap,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn open_html_dsd_stream_inner<P, MakeWeb>(
    http_version: Version,
    requested_live: bool,
    room_id: RoomId,
    registry: &RoomRegistry<P>,
    ui_pool: &UiHostPool,
    factory: UiHostAppFactory,
    make_web_backend: MakeWeb,
    mut config: HtmlDsdConfig,
    channel_cap: usize,
    live_registry: Option<&LiveSessionRegistry>,
) -> Result<(Response<HttpBody>, LiveStreamHandle), SyncServerError>
where
    P: RoomPolicy + Send + 'static,
    MakeWeb: FnOnce() -> WebBackend + Send + 'static,
{
    let is_h2 = http_version >= Version::HTTP_2;
    config.mode = StreamingMode::negotiate(is_h2, requested_live);
    let keepalive = (config.mode == StreamingMode::ZeroJsLiveStream
        && !config.keepalive_interval.is_zero())
    .then_some((
        config.keepalive_interval,
        Bytes::from_static(NV_STREAM_KEEPALIVE_COMMENT.as_bytes()),
    ));

    // Critical 0-JS Guard: never wake HTML DSD sessions on 20–30 Hz cursor-only ticks.
    let sub =
        registry.open_ui_subscription(room_id, PresenceSubscription::MetaOnly, current_epoch_ms())?;
    let live_active = Arc::new(AtomicBool::new(false));
    let proj_flag = Arc::clone(&live_active);

    let (initial, mut session) = ui_pool
        .spawn_session(
            sub,
            factory,
            move || HtmlDsdProjection::with_live_flag(make_web_backend(), config, proj_flag),
            channel_cap.max(2),
            keepalive,
            |_| {},
        )
        .await?;

    let shutdown_tx = session.shutdown_tx.clone();
    let mut session_token = None;

    let body = match initial {
        Some(ProjectionOutput::Final(bytes)) => {
            session.close();
            HttpBody::full(bytes)
        }
        Some(ProjectionOutput::Initial(bytes)) => {
            let guard = if let Some(reg) = live_registry {
                let Some(g) = reg.register_guarded(Arc::clone(&live_active)) else {
                    session.close();
                    return Err(SyncServerError::PoolOverloaded);
                };
                session_token = Some(g.token().to_owned());
                Some(g)
            } else {
                None
            };
            let (tx, rx) = mpsc::channel::<Bytes>(channel_cap.max(2));
            let _ = tx.try_send(bytes);
            let mut shutdown_rx = session.shutdown_tx.subscribe();
            tokio::spawn(async move {
                let _guard = guard;
                loop {
                    tokio::select! {
                        biased;
                        _ = wait_session_shutdown(&mut shutdown_rx) => {
                            session.close();
                            break;
                        }
                        _ = tx.closed() => {
                            session.close();
                            break;
                        }
                        out = session.output_rx.recv() => {
                            let Some(out) = out else {
                                session.close();
                                break;
                            };
                            let is_final = matches!(out, ProjectionOutput::Final(_));
                            let send_ok = tokio::select! {
                                biased;
                                _ = wait_session_shutdown(&mut shutdown_rx) => false,
                                _ = tx.closed() => false,
                                res = tx.send(out.into_bytes()) => res.is_ok(),
                            };
                            if !send_ok || is_final {
                                session.close();
                                break;
                            }
                        }
                    }
                }
            });
            HttpBody::stream(rx)
        }
        Some(other) => {
            session.close();
            HttpBody::full(other.into_bytes())
        }
        None => {
            session.close();
            HttpBody::full(Bytes::new())
        }
    };

    let stream_handle = LiveStreamHandle {
        live_active,
        shutdown_tx,
        session_token,
    };

    let mut builder = Response::builder().status(StatusCode::OK);
    for &(name, value) in &streaming_http_headers() {
        builder = builder.header(name, value);
    }
    let resp = builder
        .body(body)
        .map_err(|e| SyncServerError::Http(e.to_string()))?;

    Ok((resp, stream_handle))
}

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
/// 1. `GET <live_path>` -> `AuthResolver`-authenticated zero-JS [`HtmlDsdProjection`] stream
///    (HTTP/2+ live with per-stream opaque `Set-Cookie`, HTTP/1.1 PRG fallback).
/// 2. `POST <FormRoute>` -> zero-body-read [`nativeview_server::Server::preflight_request`] +
///    [`nativeview_server::Server::execute_prepared_form`] emitting `204 No Content` ONLY when that
///    exact stream's opaque token is currently live, otherwise `303 See Other`.
/// 3. All other paths -> zero-body-read preflight + [`nativeview_server::Server::execute_prepared`] with
///    accurate `413` / `408` / `400` + CORS headers on body read errors.
pub struct SyncLiveHttpService<S, U, A, P = AllowAllPolicy, C = CborCodec>
where
    P: RoomPolicy + Send + 'static,
{
    server: Server<S, U, A, C>,
    registry: RoomRegistry<P>,
    ui_pool: UiHostPool,
    app_factory: UiHostAppFactory,
    web_backend_factory: Arc<dyn Fn() -> WebBackend + Send + Sync>,
    live_sessions: LiveSessionRegistry,
    config: SyncLiveHttpConfig,
}

impl<S, U, A, P, C> Clone for SyncLiveHttpService<S, U, A, P, C>
where
    P: RoomPolicy + Send + 'static,
{
    fn clone(&self) -> Self {
        Self {
            server: self.server.clone(),
            registry: self.registry.clone(),
            ui_pool: self.ui_pool.clone(),
            app_factory: Arc::clone(&self.app_factory),
            web_backend_factory: Arc::clone(&self.web_backend_factory),
            live_sessions: self.live_sessions.clone(),
            config: self.config.clone(),
        }
    }
}

impl<S, U, A, P, C> SyncLiveHttpService<S, U, A, P, C>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U> + Send + Sync + 'static,
    P: RoomPolicy + Send + 'static,
    C: CodecFormat,
{
    pub fn new(
        server: Server<S, U, A, C>,
        registry: RoomRegistry<P>,
        ui_pool: UiHostPool,
        app_factory: UiHostAppFactory,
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
            match open_html_dsd_stream_inner(
                req.version(),
                true,
                self.config.room_id,
                &self.registry,
                &self.ui_pool,
                Arc::clone(&self.app_factory),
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
