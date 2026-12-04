//! Dedicated `!Send` `LocalSet` worker pool ([`UiHostPool`]) and unified reactive UI session loop
//! driving ONE surface (`DioxusSurface` under `feature = "dioxus"` or `ReactiveSurface` under
//! `feature = "view"`) inside `RoomProvider` for BOTH [`crate::NvWireProjection`] and
//! [`crate::HtmlDsdProjection`].

mod runner;

use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::sync::Arc;

use bytes::Bytes;
use nativeview_sync::{OutboundPacket, RoomPolicy, SessionId};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot, watch, OwnedSemaphorePermit, Semaphore};

use crate::projection::{ProjectionOutput, UiProjection};
use crate::SyncServerError;

#[cfg(feature = "view")]
pub use runner::reconcile_reactive_surface_quiescent;
#[cfg(feature = "dioxus")]
pub use runner::reconcile_surface_quiescent;
#[cfg(any(feature = "dioxus", feature = "view"))]
pub(crate) use runner::wait_session_shutdown;
#[cfg(any(feature = "dioxus", feature = "view"))]
use runner::{run_ui_host_session_core, HostRoomSub, HostSurface};

/// Default bounded output queue depth per server-side `UiHostSession`.
pub const DEFAULT_UI_HOST_CHANNEL_CAP: usize = 64;

/// Factory constructing a [`nativeview_dioxus::DioxusSurface`] wired to the session's in-process
/// [`nativeview_sync_dioxus::RoomHandle`] (typically mounting the application tree inside
/// `<RoomProvider room={room}>`).
#[cfg(feature = "dioxus")]
pub type UiHostAppFactory =
    Arc<dyn Fn(nativeview_sync_dioxus::RoomHandle) -> nativeview_dioxus::DioxusSurface + Send + Sync>;

/// Factory constructing a [`nativeview_view::ReactiveSurface`] wired to the session's in-process
/// [`nativeview_sync_view::RoomHandle`] (typically mounting the application tree inside
/// `RoomProvider::new(room, || ...)`).
#[cfg(feature = "view")]
pub type ViewUiHostAppFactory =
    Arc<dyn Fn(nativeview_sync_view::RoomHandle) -> nativeview_view::ReactiveSurface + Send + Sync>;

/// Internal dispatch enum allowing `SyncLiveHttpService` and `SyncWireServer` to host both Dioxus
/// and `nativeview-view` surfaces through the exact same streaming / wire plumbing.
#[cfg(any(feature = "dioxus", feature = "view"))]
#[derive(Clone)]
pub(crate) enum HostAppFactoryKind {
    #[cfg(feature = "dioxus")]
    Dioxus(UiHostAppFactory),
    #[cfg(feature = "view")]
    View(ViewUiHostAppFactory),
}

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
    pub worker_count: usize,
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
    pub control_tx: mpsc::Sender<UiHostControl>,
    pub output_rx: mpsc::Receiver<ProjectionOutput>,
    pub shutdown_tx: watch::Sender<bool>,
}

impl UiHostSessionHandle {
    #[inline]
    pub fn try_send_events(&self, raw_event_ring: Bytes) -> bool {
        self.control_tx
            .try_send(UiHostControl::EventBatch(raw_event_ring))
            .is_ok()
    }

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

type LocalBoxFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;
type UiHostJob = Box<dyn FnOnce(OwnedSemaphorePermit) -> LocalBoxFuture + Send + 'static>;

struct Worker {
    jobs: mpsc::Sender<(UiHostJob, OwnedSemaphorePermit)>,
    session_slots: Arc<Semaphore>,
}

struct UiHostPoolInner {
    workers: Vec<Worker>,
    next_worker: AtomicUsize,
    max_sessions_per_worker: usize,
}

/// Cloneable handle to a fixed pool of dedicated OS threads running single-threaded Tokio
/// `LocalSet` runtimes for `!Send` UI host sessions (`NvWireProjection` and `HtmlDsdProjection`
/// alike).
#[derive(Clone)]
pub struct UiHostPool {
    inner: Arc<UiHostPoolInner>,
}

impl core::fmt::Debug for UiHostPool {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UiHostPool")
            .field("worker_count", &self.inner.workers.len())
            .field(
                "max_sessions_per_worker",
                &self.inner.max_sessions_per_worker,
            )
            .finish()
    }
}

impl UiHostPool {
    pub fn new() -> Result<Self, SyncServerError> {
        Self::with_config(UiHostPoolConfig::default())
    }

    pub fn with_config(config: UiHostPoolConfig) -> Result<Self, SyncServerError> {
        let worker_count = config.worker_count.max(1);
        let max_sessions = config.max_sessions_per_worker.max(1);
        let mut workers = Vec::with_capacity(worker_count);

        for idx in 0..worker_count {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| SyncServerError::PoolInit(format!("worker {idx} runtime: {e}")))?;
            let (tx, mut rx) = mpsc::channel::<(UiHostJob, OwnedSemaphorePermit)>(max_sessions);

            std::thread::Builder::new()
                .name(format!("nv-ui-host-{idx}"))
                .spawn(move || {
                    let local = tokio::task::LocalSet::new();
                    rt.block_on(async move {
                        local
                            .run_until(async move {
                                while let Some((job, permit)) = rx.recv().await {
                                    tokio::task::spawn_local(job(permit));
                                }
                            })
                            .await;
                        local.await;
                    });
                })
                .map_err(|e| SyncServerError::PoolInit(format!("worker {idx} thread: {e}")))?;

            workers.push(Worker {
                jobs: tx,
                session_slots: Arc::new(Semaphore::new(max_sessions)),
            });
        }

        Ok(Self {
            inner: Arc::new(UiHostPoolInner {
                workers,
                next_worker: AtomicUsize::new(0),
                max_sessions_per_worker: max_sessions,
            }),
        })
    }

    #[inline]
    pub fn worker_count(&self) -> usize {
        self.inner.workers.len()
    }

    /// Total free session slots across all `LocalSet` workers (equals `worker_count *
    /// max_sessions_per_worker` when all sessions have exited cleanly).
    #[inline]
    pub fn available_permits(&self) -> usize {
        self.inner
            .workers
            .iter()
            .map(|w| w.session_slots.available_permits())
            .sum()
    }

    #[cfg(any(feature = "dioxus", feature = "view"))]
    fn dispatch(&self, mut job: UiHostJob) -> Result<&Worker, SyncServerError> {
        let workers = &self.inner.workers;
        let len = workers.len();
        let start = self.inner.next_worker.fetch_add(1, Ordering::Relaxed) % len;
        let mut saw_full = false;

        for offset in 0..len {
            let worker = &workers[(start + offset) % len];
            if worker.jobs.is_closed() {
                continue;
            }
            let Ok(permit) = Arc::clone(&worker.session_slots).try_acquire_owned() else {
                saw_full = true;
                continue;
            };
            match worker.jobs.try_send((job, permit)) {
                Ok(()) => return Ok(worker),
                Err(TrySendError::Full((returned, _permit))) => {
                    saw_full = true;
                    job = returned;
                }
                Err(TrySendError::Closed((returned, _permit))) => {
                    job = returned;
                }
            }
        }

        if saw_full {
            Err(SyncServerError::PoolOverloaded)
        } else {
            Err(SyncServerError::PoolClosed)
        }
    }

    #[cfg(any(feature = "dioxus", feature = "view"))]
    async fn spawn_host_session_core<S, Sub, Pr, MakeS, MakePr, OnOut>(
        &self,
        sub: Sub,
        make_surface: MakeS,
        make_projection: MakePr,
        output_cap: usize,
        keepalive: Option<(Duration, Bytes)>,
        on_host_outbound: OnOut,
    ) -> Result<(Option<ProjectionOutput>, UiHostSessionHandle), SyncServerError>
    where
        S: HostSurface + 'static,
        Sub: HostRoomSub + Send + 'static,
        Pr: UiProjection + 'static,
        MakeS: FnOnce(&Sub) -> S + Send + 'static,
        MakePr: FnOnce() -> Pr + Send + 'static,
        OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>) + Send + 'static,
    {
        let cap = output_cap.max(2);
        let (control_tx, control_rx) = mpsc::channel::<UiHostControl>(cap);
        let (output_tx, output_rx) = mpsc::channel::<ProjectionOutput>(cap);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (init_tx, init_rx) =
            oneshot::channel::<Result<Option<ProjectionOutput>, SyncServerError>>();

        let job: UiHostJob = Box::new(move |permit| {
            Box::pin(async move {
                let surface = make_surface(&sub);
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

        let worker = self.dispatch(job)?;
        let initial = init_rx.await.map_err(|_| {
            if worker.jobs.is_closed() {
                SyncServerError::PoolClosed
            } else {
                SyncServerError::Render("UI host session task exited before initial emit".to_owned())
            }
        })??;

        Ok((
            initial,
            UiHostSessionHandle {
                control_tx,
                output_rx,
                shutdown_tx,
            },
        ))
    }

    /// Spawns one live server-side Dioxus `UiHostSession` on a dedicated `LocalSet` worker, runs
    /// initial quiescent reconciliation + `projection.emit_initial(...)`, and returns
    /// `(initial_output, UiHostSessionHandle)`.
    #[cfg(feature = "dioxus")]
    pub async fn spawn_session<Pr, P, MakePr, OnOut>(
        &self,
        sub: crate::registry::UiRoomSubscription<P>,
        factory: UiHostAppFactory,
        make_projection: MakePr,
        output_cap: usize,
        keepalive: Option<(Duration, Bytes)>,
        on_host_outbound: OnOut,
    ) -> Result<(Option<ProjectionOutput>, UiHostSessionHandle), SyncServerError>
    where
        Pr: UiProjection + 'static,
        P: RoomPolicy + Send + 'static,
        MakePr: FnOnce() -> Pr + Send + 'static,
        OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>) + Send + 'static,
    {
        self.spawn_host_session_core(
            sub,
            move |sub| factory(sub.room_handle.clone()),
            make_projection,
            output_cap,
            keepalive,
            on_host_outbound,
        )
        .await
    }

    /// Spawns one live server-side `nativeview-view` (`ReactiveSurface`) `UiHostSession` on a
    /// dedicated `LocalSet` worker, runs initial quiescent reconciliation +
    /// `projection.emit_initial(...)`, and returns `(initial_output, UiHostSessionHandle)`.
    ///
    /// Both [`crate::NvWireProjection`] and [`crate::HtmlDsdProjection`] share this single loop.
    #[cfg(feature = "view")]
    pub async fn spawn_view_session<Pr, P, MakePr, OnOut>(
        &self,
        sub: crate::registry::ViewUiRoomSubscription<P>,
        factory: ViewUiHostAppFactory,
        make_projection: MakePr,
        output_cap: usize,
        keepalive: Option<(Duration, Bytes)>,
        on_host_outbound: OnOut,
    ) -> Result<(Option<ProjectionOutput>, UiHostSessionHandle), SyncServerError>
    where
        Pr: UiProjection + 'static,
        P: RoomPolicy + Send + 'static,
        MakePr: FnOnce() -> Pr + Send + 'static,
        OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>) + Send + 'static,
    {
        self.spawn_host_session_core(
            sub,
            move |sub| factory(sub.room_handle.clone()),
            make_projection,
            output_cap,
            keepalive,
            on_host_outbound,
        )
        .await
    }
}
