//! Zero-JS HTTP/2+ Declarative Shadow DOM live streaming + `nativeview-server` `FormRoute` HTTP
//! adapter (zero runtime `axum`, zero runtime `serde_json`).

mod service;

use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::CACHE_CONTROL;
use http::{Response, StatusCode, Version};
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_backend_web::{
    streaming_http_headers, StreamingMode, WebBackend, NV_STREAM_KEEPALIVE_COMMENT,
};
use nativeview_http_hyper::HttpBody;
use nativeview_rpc::RpcStatus;
use nativeview_server::{form_outcome_to_response, protocol_error_response, FormOutcome};
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_sync::{RoomId, RoomPolicy};
use nativeview_wire::generate_bearer_token;
use tokio::sync::{mpsc, watch};

#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::host_session::{wait_session_shutdown, HostAppFactoryKind, UiHostPool};
#[cfg(feature = "dioxus")]
use crate::host_session::UiHostAppFactory;
#[cfg(feature = "view")]
use crate::host_session::ViewUiHostAppFactory;
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::projection::{HtmlDsdConfig, HtmlDsdProjection, ProjectionOutput};
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::registry::{current_epoch_ms, PresenceSubscription, RoomRegistry};
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::SyncServerError;

pub use service::SyncLiveHttpConfig;
#[cfg(any(feature = "dioxus", feature = "view"))]
pub use service::SyncLiveHttpService;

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
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(token);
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
    pub fn is_live_active(&self) -> bool {
        self.live_active.load(Ordering::Acquire)
    }
    #[inline]
    pub fn live_active_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.live_active)
    }
    #[inline]
    pub fn session_token(&self) -> Option<&str> {
        self.session_token.as_deref()
    }
    /// Signals unconditional stream shutdown via the dedicated `watch` channel.
    #[inline]
    pub fn close(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// Converts a [`nativeview_server::FormOutcome`] into an HTTP response paired with a live HTML DSD
/// stream:
/// - `Redirect` -> **`204 No Content`** when `live_active == true` (for `target="nv-sink"` forms)
///   or **`303 See Other`** via [`nativeview_server::form_outcome_to_response`] when
///   `live_active == false`.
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
/// closed `HttpBody::Full` PRG fallback on HTTP/1.1) backed by a Dioxus `UiHostAppFactory`,
/// subscribed ONLY to `SyncDoc` mutations and coarse presence metadata
/// (**`PresenceSubscription::MetaOnly` — NEVER 30 Hz cursor ticks!**).
#[cfg(feature = "dioxus")]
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
    open_html_dsd_stream_with_kind(
        http_version,
        requested_live,
        room_id,
        registry,
        ui_pool,
        HostAppFactoryKind::Dioxus(factory),
        make_web_backend,
        config,
        channel_cap,
        None,
    )
    .await
}

/// Opens a zero-JS HTML Declarative Shadow DOM response (`HttpBody::Stream` on HTTP/2+ live, or
/// closed `HttpBody::Full` PRG fallback on HTTP/1.1) backed by a `nativeview-view`
/// [`ViewUiHostAppFactory`], subscribed ONLY to `SyncDoc` mutations and coarse presence metadata
/// (**`PresenceSubscription::MetaOnly` — NEVER 30 Hz cursor ticks!**).
#[cfg(feature = "view")]
#[allow(clippy::too_many_arguments)]
pub async fn open_html_dsd_stream_view<P, MakeWeb>(
    http_version: Version,
    requested_live: bool,
    room_id: RoomId,
    registry: &RoomRegistry<P>,
    ui_pool: &UiHostPool,
    factory: ViewUiHostAppFactory,
    make_web_backend: MakeWeb,
    config: HtmlDsdConfig,
    channel_cap: usize,
) -> Result<(Response<HttpBody>, LiveStreamHandle), SyncServerError>
where
    P: RoomPolicy + Send + 'static,
    MakeWeb: FnOnce() -> WebBackend + Send + 'static,
{
    open_html_dsd_stream_with_kind(
        http_version,
        requested_live,
        room_id,
        registry,
        ui_pool,
        HostAppFactoryKind::View(factory),
        make_web_backend,
        config,
        channel_cap,
        None,
    )
    .await
}

#[cfg(any(feature = "dioxus", feature = "view"))]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn open_html_dsd_stream_with_kind<P, MakeWeb>(
    http_version: Version,
    requested_live: bool,
    room_id: RoomId,
    registry: &RoomRegistry<P>,
    ui_pool: &UiHostPool,
    factory: HostAppFactoryKind,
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

    let live_active = Arc::new(AtomicBool::new(false));
    let proj_flag = Arc::clone(&live_active);
    let make_proj =
        move || HtmlDsdProjection::with_live_flag(make_web_backend(), config, proj_flag);

    // Critical 0-JS Guard: never wake HTML DSD sessions on 20–30 Hz cursor-only ticks.
    let (initial, mut session) = match factory {
        #[cfg(feature = "dioxus")]
        HostAppFactoryKind::Dioxus(dioxus_factory) => {
            let sub = registry.open_ui_subscription(
                room_id,
                PresenceSubscription::MetaOnly,
                current_epoch_ms(),
            )?;
            ui_pool
                .spawn_session(
                    sub,
                    dioxus_factory,
                    make_proj,
                    channel_cap.max(2),
                    keepalive,
                    |_| {},
                )
                .await?
        }
        #[cfg(feature = "view")]
        HostAppFactoryKind::View(view_factory) => {
            let sub = registry.open_view_ui_subscription(
                room_id,
                PresenceSubscription::MetaOnly,
                current_epoch_ms(),
            )?;
            ui_pool
                .spawn_view_session(
                    sub,
                    view_factory,
                    make_proj,
                    channel_cap.max(2),
                    keepalive,
                    |_| {},
                )
                .await?
        }
    };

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
