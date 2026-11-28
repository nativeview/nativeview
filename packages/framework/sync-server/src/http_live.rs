//! Zero-JS HTTP/2+ Declarative Shadow DOM live streaming + `nve-server` `FormRoute` HTTP adapter
//! (zero runtime `axum`, zero runtime `serde_json`).

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, LOCATION};
use http::{HeaderName, Method, Request, Response, StatusCode, Version};
use hyper::body::Body;
use nve_backend_web::{
    streaming_http_headers, StreamingMode, WebBackend, NVE_STREAM_KEEPALIVE_COMMENT,
};
use nve_http_hyper::{collect_body_limited_timeout, BodyReadError, HttpBody};
use nve_rpc::{
    CborCodec, CodecFormat, RpcStatus, ERROR_KIND_DOMAIN, ERROR_KIND_FORM_VALIDATION,
    HEADER_ERROR_KIND,
};
use nve_server::{protocol_error_response, AuthResolver, FormOutcome, Server};
use nve_sync::{AllowAllPolicy, RoomId, RoomPolicy};
use tokio::sync::mpsc;

use crate::host_session::{UiHostAppFactory, UiHostControl, UiHostPool, DEFAULT_UI_HOST_CHANNEL_CAP};
use crate::projection::{HtmlDsdConfig, HtmlDsdProjection, ProjectionOutput};
use crate::registry::{current_epoch_ms, PresenceSubscription, RoomRegistry};
use crate::SyncServerError;

const HDR_ERROR_KIND: HeaderName = HeaderName::from_static(HEADER_ERROR_KIND);
const CONTENT_TYPE_TEXT_PLAIN_UTF8: &str = "text/plain; charset=utf-8";
const DEFAULT_LIVE_SESSION_HEADER: &str = "x-nve-live-session";

/// Thread-safe registry tracking active live HTML DSD stream flags (`Arc<AtomicBool>`) so paired
/// `nve-server` `FormRoute` `POST` endpoints return `204 No Content` while live and automatically
/// degrade to `303 See Other` after `max_live_updates` compaction or on HTTP/1.1.
#[derive(Clone, Default)]
pub struct LiveSessionRegistry {
    flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl LiveSessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, key: impl Into<String>, live_active: Arc<AtomicBool>) {
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.into(), live_active);
    }

    pub fn is_live_active(&self, key: &str) -> bool {
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    pub fn unregister(&self, key: &str) {
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    pub fn active_count(&self) -> usize {
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|flag| flag.load(Ordering::Acquire))
            .count()
    }
}

/// Handle returned alongside an opened HTML DSD HTTP response so callers can inspect live status
/// or close the stream deterministically.
pub struct LiveStreamHandle {
    live_active: Arc<AtomicBool>,
    control_tx: mpsc::Sender<UiHostControl>,
}

impl LiveStreamHandle {
    #[inline]
    pub fn is_live_active(&self) -> bool {
        self.live_active.load(Ordering::Acquire)
    }

    #[inline]
    pub fn live_active_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.live_active)
    }

    #[inline]
    pub fn close(&self) {
        let _ = self.control_tx.try_send(UiHostControl::Close);
    }
}

/// Converts a [`nve_server::FormOutcome`] into an HTTP response paired with a live HTML DSD stream:
/// - `Redirect` -> **`204 No Content`** when `live_active == true` (for `target="nve-sink"` forms)
///   or **`303 See Other`** when `live_active == false` (after compaction cap or on HTTP/1.1).
/// - `ValidationFailed` -> `422 Unprocessable Entity` (`Nve-Error-Kind: form_validation`).
/// - `DomainError` -> clamped 4xx/5xx (`Nve-Error-Kind: domain`).
/// - `ProtocolError` -> preserved verbatim (`403` CSRF rejection, `401`, `405`, `413`, etc.).
pub fn live_form_outcome_to_response(outcome: FormOutcome, live_active: bool) -> Response<Bytes> {
    match outcome {
        FormOutcome::Redirect { location, .. } => {
            if live_active {
                Response::builder()
                    .status(StatusCode::NO_CONTENT)
                    .header(CACHE_CONTROL, "no-store")
                    .body(Bytes::new())
                    .unwrap_or_else(|_| {
                        protocol_error_response(RpcStatus::Internal, "failed to build 204 response")
                    })
            } else {
                Response::builder()
                    .status(StatusCode::SEE_OTHER)
                    .header(LOCATION, location)
                    .header(CACHE_CONTROL, "no-store")
                    .body(Bytes::new())
                    .unwrap_or_else(|_| {
                        protocol_error_response(RpcStatus::Internal, "failed to build 303 redirect")
                    })
            }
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
        FormOutcome::DomainError { status, .. } => {
            let raw = status.http_status();
            let http_status = if (400..600).contains(&raw) {
                StatusCode::from_u16(raw).unwrap_or(StatusCode::UNPROCESSABLE_ENTITY)
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            Response::builder()
                .status(http_status)
                .header(CONTENT_TYPE, CONTENT_TYPE_TEXT_PLAIN_UTF8)
                .header(&HDR_ERROR_KIND, ERROR_KIND_DOMAIN)
                .header(CACHE_CONTROL, "no-store")
                .body(Bytes::from_static(status.code_str().as_bytes()))
                .unwrap_or_else(|_| protocol_error_response(status, status.code_str()))
        }
        FormOutcome::ProtocolError(resp) => *resp,
    }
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
    mut config: HtmlDsdConfig,
    channel_cap: usize,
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
        Bytes::from_static(NVE_STREAM_KEEPALIVE_COMMENT.as_bytes()),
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

    let stream_handle = LiveStreamHandle {
        live_active: Arc::clone(&live_active),
        control_tx: session.control_tx.clone(),
    };

    let body = match initial {
        Some(ProjectionOutput::Final(bytes)) => HttpBody::full(bytes),
        Some(ProjectionOutput::Initial(bytes)) => {
            let (tx, rx) = mpsc::channel::<Bytes>(channel_cap.max(2));
            let _ = tx.try_send(bytes);
            tokio::spawn(async move {
                while let Some(out) = session.output_rx.recv().await {
                    let is_final = matches!(out, ProjectionOutput::Final(_));
                    if tx.send(out.into_bytes()).await.is_err() || is_final {
                        break;
                    }
                }
            });
            HttpBody::stream(rx)
        }
        Some(other) => HttpBody::full(other.into_bytes()),
        None => HttpBody::full(Bytes::new()),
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
    pub session_header: &'static str,
    pub default_session_key: String,
}

impl SyncLiveHttpConfig {
    pub fn new(live_path: impl Into<String>, room_id: RoomId) -> Self {
        Self {
            live_path: live_path.into(),
            room_id,
            dsd_config: HtmlDsdConfig::default(),
            channel_cap: DEFAULT_UI_HOST_CHANNEL_CAP,
            body_read_timeout: Duration::from_secs(30),
            session_header: DEFAULT_LIVE_SESSION_HEADER,
            default_session_key: format!("room-{}", room_id.raw()),
        }
    }
}

/// Framework-agnostic HTTP/1.1 & HTTP/2 [`hyper::service::Service`] combining:
/// 1. `GET <live_path>` -> zero-JS [`HtmlDsdProjection`] stream (HTTP/2+ live, HTTP/1.1 PRG fallback).
/// 2. `POST <FormRoute>` -> [`nve_server::Server::execute_form_action`] (`CsrfPolicy` + `AuthResolver`
///    + `FormDecode`) emitting `204 No Content` while live and `303 See Other` after compaction or on HTTP/1.1.
/// 3. All other paths -> delegated directly to [`nve_server::Server`].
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
        Self {
            server,
            registry,
            ui_pool,
            app_factory,
            web_backend_factory,
            live_sessions: LiveSessionRegistry::new(),
            config,
        }
    }

    #[inline]
    pub fn live_sessions(&self) -> &LiveSessionRegistry {
        &self.live_sessions
    }

    fn session_key_from_headers(&self, headers: &http::HeaderMap) -> String {
        headers
            .get(self.config.session_header)
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.config.default_session_key.clone())
    }

    async fn handle_request_inner<B>(&self, req: Request<B>) -> Response<HttpBody>
    where
        B: Body<Data = Bytes> + Unpin + Send + 'static,
        B::Error: core::fmt::Display,
    {
        let path = req.uri().path().to_owned();
        if req.method() == Method::GET && path == self.config.live_path {
            let session_key = self.session_key_from_headers(req.headers());
            let web_factory = Arc::clone(&self.web_backend_factory);
            match open_html_dsd_stream(
                req.version(),
                true,
                self.config.room_id,
                &self.registry,
                &self.ui_pool,
                Arc::clone(&self.app_factory),
                move || web_factory(),
                self.config.dsd_config.clone(),
                self.config.channel_cap,
            )
            .await
            {
                Ok((resp, handle)) => {
                    self.live_sessions
                        .register(session_key, handle.live_active_flag());
                    return resp;
                }
                Err(err) => {
                    return protocol_error_response(RpcStatus::Internal, &err.to_string())
                        .map(HttpBody::full);
                }
            }
        }

        if let Some(route) = self
            .server
            .config()
            .form_routes
            .iter()
            .find(|r| r.path() == path)
            .cloned()
        {
            let session_key = self.session_key_from_headers(req.headers());
            let (parts, body) = req.into_parts();
            let max_bytes = self.server.config().max_body_bytes;
            let bytes = match collect_body_limited_timeout(
                body,
                max_bytes,
                self.config.body_read_timeout,
            )
            .await
            {
                Ok(b) => b,
                Err(BodyReadError::TooLarge { .. }) => {
                    return protocol_error_response(
                        RpcStatus::PayloadTooLarge,
                        "form body exceeds configured max_body_bytes",
                    )
                    .map(HttpBody::full);
                }
                Err(BodyReadError::Timeout { .. }) => {
                    return protocol_error_response(
                        RpcStatus::RequestTimeout,
                        "form body read timed out",
                    )
                    .map(HttpBody::full);
                }
                Err(BodyReadError::Stream(msg)) => {
                    return protocol_error_response(RpcStatus::InvalidArgument, &msg)
                        .map(HttpBody::full);
                }
            };
            let full_req = Request::from_parts(parts, bytes);
            let outcome = self.server.execute_form_action(&route, full_req).await;
            let live_active = self.live_sessions.is_live_active(&session_key);
            return live_form_outcome_to_response(outcome, live_active).map(HttpBody::full);
        }

        let (mut parts, body) = req.into_parts();
        let prepared = match self.server.preflight_request(&mut parts, false).await {
            Ok(p) => p,
            Err(err) => {
                return self.server.preflight_error_response(err).map(HttpBody::full);
            }
        };
        let bytes = if prepared.needs_body() {
            let max_bytes = self.server.config().max_body_bytes;
            match collect_body_limited_timeout(body, max_bytes, self.config.body_read_timeout).await
            {
                Ok(b) => b,
                Err(_) => {
                    return protocol_error_response(
                        RpcStatus::InvalidArgument,
                        "request body read failed",
                    )
                    .map(HttpBody::full);
                }
            }
        } else {
            Bytes::new()
        };
        self.server
            .execute_prepared(prepared, bytes)
            .await
            .map(HttpBody::full)
    }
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
