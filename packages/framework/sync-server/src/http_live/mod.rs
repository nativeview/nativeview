//! Zero-JS HTTP/2+ Declarative Shadow DOM live streaming + `nativeview-server` `FormRoute` HTTP
//! adapter (zero runtime `axum`, zero runtime `serde_json`).

mod service;

use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::CACHE_CONTROL;
use http::{Response, StatusCode, Version};
use nativeview_backend_web::{
    NV_STREAM_KEEPALIVE_COMMENT, StreamingMode, WebBackend, streaming_http_headers,
};
use nativeview_http_hyper::HttpBody;
use nativeview_rpc::RpcStatus;
use nativeview_server::{FormOutcome, form_outcome_to_response, protocol_error_response};
use nativeview_sync::{Person, RoomId, RoomPolicy};
use nativeview_wire::generate_bearer_token;
use tokio::sync::{mpsc, watch};

use crate::SyncServerError;
use crate::host_session::{UiHostAppFactory, UiHostPool, wait_session_shutdown};
use crate::projection::{HtmlDsdConfig, HtmlDsdProjection, ProjectionOutput};
use crate::registry::{PresenceSubscription, RoomRegistry, current_epoch_ms};

pub use service::SyncLiveHttpConfig;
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
    /// Returns the opaque per-stream token guarded by this handle.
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
    /// Creates a registry capped at [`DEFAULT_MAX_LIVE_SESSIONS`] concurrent entries.
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_MAX_LIVE_SESSIONS)
    }

    /// Creates a registry bounded to at most `max_entries` active stream tokens (`>= 1`).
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

    /// Returns `true` if `token` corresponds to an active, open HTTP/2+ live stream.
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

    /// Removes `token` from the registry.
    pub fn unregister(&self, token: &str) {
        self.flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(token);
    }

    /// Returns the total number of tracked entries (including closed entries not yet pruned).
    pub fn len(&self) -> usize {
        self.flags.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Returns `true` when the registry contains zero entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the number of entries whose `live_active` flag is currently `true`.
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
    /// Returns `true` while the paired HTTP/2+ Declarative Shadow DOM stream is open.
    #[inline]
    pub fn is_live_active(&self) -> bool {
        self.live_active.load(Ordering::Acquire)
    }

    /// Clones the shared `AtomicBool` tracking whether the stream is currently live.
    #[inline]
    pub fn live_active_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.live_active)
    }

    /// Returns the minted opaque per-stream token when registered with a [`LiveSessionRegistry`].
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
/// closed `HttpBody::Full` PRG fallback on HTTP/1.1) backed by a `nativeview-view`
/// [`UiHostAppFactory`], subscribed ONLY to `SyncDoc` mutations and coarse presence metadata
/// (**`PresenceSubscription::MetaOnly` — NEVER 30 Hz cursor ticks!**).
///
/// The stream works for `person`: the room policy decides whether it opens, and it ends when the
/// person loses access.
#[allow(clippy::too_many_arguments)]
pub async fn open_html_dsd_stream<P, MakeWeb>(
    http_version: Version,
    requested_live: bool,
    room_id: RoomId,
    person: &Person,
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
        person,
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
pub(crate) async fn open_html_dsd_stream_inner<P, MakeWeb>(
    http_version: Version,
    requested_live: bool,
    room_id: RoomId,
    person: &Person,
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

    let live_active = Arc::new(AtomicBool::new(false));
    let proj_flag = Arc::clone(&live_active);
    let make_proj =
        move || HtmlDsdProjection::with_live_flag(make_web_backend(), config, proj_flag);

    // Critical 0-JS Guard: never wake HTML DSD sessions on 20–30 Hz cursor-only ticks.
    let sub = registry.open_ui_subscription(
        room_id,
        person,
        PresenceSubscription::MetaOnly,
        current_epoch_ms(),
    )?;
    let (initial, mut session) = ui_pool
        .spawn_session(
            sub,
            factory,
            make_proj,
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
                        out = session.next_output() => {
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
