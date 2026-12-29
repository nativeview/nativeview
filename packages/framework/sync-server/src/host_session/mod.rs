//! Dedicated `!Send` `LocalSet` worker pool ([`UiHostPool`]) and unified reactive UI session loop
//! driving ONE `ReactiveSurface` inside `RoomProvider` for BOTH [`crate::NvWireProjection`] and
//! [`crate::HtmlDsdProjection`].

mod runner;

use core::time::Duration;
use std::sync::Arc;

use bytes::Bytes;
use nativeview_http_hyper::{LocalPoolError, LocalPoolJob, LocalSetPool};
use nativeview_sync::{OutboundPacket, RoomPolicy, SessionId};
use tokio::sync::{mpsc, oneshot, watch};

use crate::SyncServerError;
use crate::projection::{ProjectionOutput, UiProjection};

pub use runner::reconcile_surface_quiescent;
use runner::run_ui_host_session_core;
pub(crate) use runner::wait_session_shutdown;
use runner::{SessionAccess, access_lost};

/// Default bounded output queue depth per server-side `UiHostSession`.
pub const DEFAULT_UI_HOST_CHANNEL_CAP: usize = 64;

/// Factory constructing a [`nativeview_view::ReactiveSurface`] wired to the session's in-process
/// [`nativeview_sync_view::RoomHandle`] (typically mounting the application tree inside
/// `RoomProvider::new(room, || ...)`).
pub type UiHostAppFactory =
    Arc<dyn Fn(nativeview_sync_view::RoomHandle) -> nativeview_view::ReactiveSurface + Send + Sync>;

/// Control message sent into a live `UiHostSession` running on [`UiHostPool`].
#[derive(Debug, Clone)]
pub enum UiHostControl {
    /// Upstream `NV0V` v2 event ring from a thin native client (`dispatch_events`).
    EventBatch(Bytes),
    /// Explicit full-snapshot resync request (`KeyframeRequest` from a reconnecting/overflowed peer).
    KeyframeRequest,
    /// Graceful session shutdown.
    Close,
}

/// Configuration for [`UiHostPool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiHostPoolConfig {
    /// Number of dedicated OS threads running Tokio `LocalSet` runtimes (`>= 1`).
    pub worker_count: usize,
    /// Hard upper bound on concurrent UI host sessions per worker thread (`>= 1`).
    pub max_sessions_per_worker: usize,
}

impl Default for UiHostPoolConfig {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 8);
        Self {
            worker_count: cpus,
            max_sessions_per_worker: 256,
        }
    }
}

/// Live handle to one spawned `UiHostSession` running on [`UiHostPool`].
pub struct UiHostSessionHandle {
    /// Bounded control channel carrying client input events and keyframe requests.
    pub control_tx: mpsc::Sender<UiHostControl>,
    /// Bounded projection output stream (`Initial`, `Commit`, `Resync`, `Final`).
    pub output_rx: mpsc::Receiver<ProjectionOutput>,
    /// Dedicated shutdown watch channel guaranteeing close cannot be dropped under backpressure.
    pub shutdown_tx: watch::Sender<bool>,
    access: SessionAccess,
}

impl UiHostSessionHandle {
    /// Waits for the next output. `None` when the session ended, and at once when its person lost
    /// access to the room, whatever is still queued.
    pub async fn next_output(&mut self) -> Option<ProjectionOutput> {
        tokio::select! {
            biased;
            () = access_lost(&mut self.access) => None,
            out = self.output_rx.recv() => out,
        }
    }

    /// Whether the person of this session lost access to the room.
    pub fn is_access_lost(&self) -> bool {
        self.access.borrow().is_none()
    }

    /// Attempts to enqueue a raw `NV0V` v2 event ring without blocking.
    #[inline]
    pub fn try_send_events(&self, raw_event_ring: Bytes) -> bool {
        self.control_tx
            .try_send(UiHostControl::EventBatch(raw_event_ring))
            .is_ok()
    }

    /// Attempts to enqueue a full-snapshot `KeyframeRequest` without blocking.
    #[inline]
    pub fn try_request_keyframe(&self) -> bool {
        self.control_tx
            .try_send(UiHostControl::KeyframeRequest)
            .is_ok()
    }

    /// Signals unconditional session shutdown via the dedicated `watch` channel so close can
    /// NEVER be dropped by a full `control_tx` queue.
    #[inline]
    pub fn close(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

#[inline]
fn map_pool_err(err: LocalPoolError) -> SyncServerError {
    match err {
        LocalPoolError::Init(msg) => SyncServerError::PoolInit(msg),
        LocalPoolError::Overloaded => SyncServerError::PoolOverloaded,
        LocalPoolError::Closed => SyncServerError::PoolClosed,
    }
}

/// Cloneable handle to a fixed pool of dedicated OS threads running single-threaded Tokio
/// `LocalSet` runtimes for `!Send` UI host sessions (`NvWireProjection` and `HtmlDsdProjection`
/// alike), backed by [`LocalSetPool`].
#[derive(Clone)]
pub struct UiHostPool {
    pool: LocalSetPool,
}

impl core::fmt::Debug for UiHostPool {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UiHostPool")
            .field("worker_count", &self.pool.worker_count())
            .field("max_sessions_per_worker", &self.pool.slots_per_worker())
            .finish()
    }
}

impl UiHostPool {
    /// Spawns a [`UiHostPool`] using [`UiHostPoolConfig::default`].
    pub fn new() -> Result<Self, SyncServerError> {
        Self::with_config(UiHostPoolConfig::default())
    }

    /// Spawns a [`UiHostPool`] with explicit worker thread and per-worker session caps.
    pub fn with_config(config: UiHostPoolConfig) -> Result<Self, SyncServerError> {
        let pool = LocalSetPool::new(
            "nv-ui-host",
            config.worker_count,
            config.max_sessions_per_worker,
        )
        .map_err(map_pool_err)?;
        Ok(Self { pool })
    }

    /// Returns the number of dedicated `LocalSet` worker threads in this pool.
    #[inline]
    pub fn worker_count(&self) -> usize {
        self.pool.worker_count()
    }

    /// Total free session slots across all `LocalSet` workers (equals `worker_count *
    /// max_sessions_per_worker` when all sessions have exited cleanly).
    #[inline]
    pub fn available_permits(&self) -> usize {
        self.pool.available_permits()
    }

    /// Spawns one live server-side `ReactiveSurface` `UiHostSession` on a dedicated `LocalSet`
    /// worker, runs initial quiescent reconciliation + `projection.emit_initial(...)`, and returns
    /// `(initial_output, UiHostSessionHandle)`.
    ///
    /// Both [`crate::NvWireProjection`] and [`crate::HtmlDsdProjection`] share this single loop.
    pub async fn spawn_session<P, Pr, MakePr, OnOut>(
        &self,
        sub: crate::registry::UiRoomSubscription<P>,
        factory: UiHostAppFactory,
        make_projection: MakePr,
        output_cap: usize,
        keepalive: Option<(Duration, Bytes)>,
        on_host_outbound: OnOut,
    ) -> Result<(Option<ProjectionOutput>, UiHostSessionHandle), SyncServerError>
    where
        P: RoomPolicy + Send + 'static,
        Pr: UiProjection + 'static,
        MakePr: FnOnce() -> Pr + Send + 'static,
        OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>) + Send + 'static,
    {
        let cap = output_cap.max(2);
        let (control_tx, control_rx) = mpsc::channel::<UiHostControl>(cap);
        let (output_tx, output_rx) = mpsc::channel::<ProjectionOutput>(cap);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (init_tx, init_rx) =
            oneshot::channel::<Result<Option<ProjectionOutput>, SyncServerError>>();

        let access = sub.access.clone();
        let job: LocalPoolJob = Box::new(move |permit| {
            Box::pin(async move {
                let surface = factory(sub.room_handle.clone());
                run_ui_host_session_core(
                    sub,
                    surface,
                    make_projection(),
                    control_rx,
                    output_tx,
                    shutdown_rx,
                    init_tx,
                    keepalive,
                    on_host_outbound,
                    permit,
                )
                .await;
            })
        });

        let worker = self.pool.dispatch(job).map_err(map_pool_err)?;
        let initial = init_rx.await.map_err(|_| {
            if worker.is_closed() {
                SyncServerError::PoolClosed
            } else {
                SyncServerError::Render(
                    "UI host session task exited before initial emit".to_owned(),
                )
            }
        })??;

        Ok((
            initial,
            UiHostSessionHandle {
                control_tx,
                output_rx,
                shutdown_tx,
                access,
            },
        ))
    }
}
