//! Dedicated `!Send` `LocalSet` worker pool ([`UiHostPool`]) and unified reactive UI session loop
//! driving ONE [`DioxusSurface`] inside `<RoomProvider>` for BOTH [`crate::NvWireProjection`] and
//! [`crate::HtmlDsdProjection`].

use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::Waker;
use core::time::Duration;
use std::sync::Arc;

use bytes::Bytes;
use nativeview_abi::{EventBatchBuf, FrameId};
use nativeview_dioxus::DioxusSurface;
use nativeview_interop::crdt::MAX_WIRE_BYTES;
use nativeview_store::ChangeSet;
use nativeview_sync::{OutboundPacket, RoomPolicy, SessionId, SyncFrame};
use nativeview_sync_dioxus::RoomHandle;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot, watch, OwnedSemaphorePermit, Semaphore};

use crate::projection::{ProjectionOutput, UiProjection};
use crate::registry::{current_epoch_ms, RoomUiEvent, UiRoomSubscription};
use crate::SyncServerError;

/// Default bounded output queue depth per server-side `UiHostSession`.
pub const DEFAULT_UI_HOST_CHANNEL_CAP: usize = 64;

/// Maximum synchronous follow-up `poll_work` + `reconcile` passes per reactive wake.
const MAX_SYNC_FOLLOWUP_PASSES: usize = 16;

/// Factory constructing a [`DioxusSurface`] wired to the session's in-process [`RoomHandle`]
/// (typically mounting the application tree inside `<RoomProvider room={room}>`).
pub type UiHostAppFactory = Arc<dyn Fn(RoomHandle) -> DioxusSurface + Send + Sync>;

/// Control message sent into a live `UiHostSession` running on [`UiHostPool`].
#[derive(Debug, Clone)]
pub enum UiHostControl {
    /// Upstream `NV0V` v2 event ring from a thin native client (`DioxusSurface::dispatch_events`).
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
/// `LocalSet` runtimes for `!Send` [`DioxusSurface`] host sessions (`NvWireProjection` and
/// `HtmlDsdProjection` alike).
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

    /// Spawns one live server-side `UiHostSession` on a dedicated `LocalSet` worker, runs initial
    /// quiescent reconciliation + `projection.emit_initial(...)`, and returns
    /// `(initial_output, UiHostSessionHandle)`.
    ///
    /// Both [`crate::NvWireProjection`] and [`crate::HtmlDsdProjection`] share this single loop.
    pub async fn spawn_session<Pr, P, MakePr, OnOut>(
        &self,
        sub: UiRoomSubscription<P>,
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
        let cap = output_cap.max(2);
        let (control_tx, control_rx) = mpsc::channel::<UiHostControl>(cap);
        let (output_tx, output_rx) = mpsc::channel::<ProjectionOutput>(cap);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (init_tx, init_rx) =
            oneshot::channel::<Result<Option<ProjectionOutput>, SyncServerError>>();

        let job: UiHostJob = Box::new(move |permit| {
            Box::pin(async move {
                run_ui_host_session(
                    sub,
                    factory,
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
}

/// Reconciles `surface` until synchronous reactive follow-ups (such as `<RoomProvider>`'s
/// `WakeNotifier` flushing `Signal<u32>` updates) are quiescent, merging every pass's
/// [`ChangeSet`] into caller-owned `merged` (0 allocs on clean frames when warm).
pub fn reconcile_surface_quiescent(
    surface: &mut DioxusSurface,
    frame_id: &mut u64,
    merged: &mut ChangeSet,
) -> bool {
    let noop = Waker::noop();
    let _ = surface.poll_work(noop);
    let _ = surface.reconcile(FrameId(*frame_id));
    merged.copy_from(surface.last_changes());
    for _ in 0..MAX_SYNC_FOLLOWUP_PASSES {
        if !surface.poll_work(noop) {
            break;
        }
        *frame_id = frame_id.saturating_add(1);
        let _ = surface.reconcile(FrameId(*frame_id));
        if !surface.last_changes().is_empty() {
            merged.merge_from(surface.last_changes());
        }
    }
    !merged.is_empty()
}

fn ingest_ui_event<P: RoomPolicy + Send + 'static>(
    sub: &UiRoomSubscription<P>,
    ev: RoomUiEvent,
    now_ms: u64,
) {
    match ev {
        RoomUiEvent::SyncDelta(bytes) => {
            if let Ok(frame) = SyncFrame::decode(&bytes, MAX_WIRE_BYTES) {
                let _ = sub.room_handle.ingest_sync_frame(frame, now_ms);
            }
        }
        RoomUiEvent::Presence(bytes) => {
            let _ = sub.room_handle.ingest_presence_bytes(&bytes, now_ms);
        }
    }
}

fn flush_host_records<P, OnOut>(
    sub: &UiRoomSubscription<P>,
    host_records: &mut Vec<nativeview_interop::crdt::CrdtRecord>,
    outbound: &mut Vec<(SessionId, OutboundPacket)>,
    on_host_outbound: &mut OnOut,
) where
    P: RoomPolicy + Send + 'static,
    OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>),
{
    host_records.clear();
    if sub.room_handle.take_host_records(host_records) == 0 {
        return;
    }
    let recs = core::mem::take(host_records);
    outbound.clear();
    if sub
        .commit_host_records(recs, current_epoch_ms(), outbound)
        .is_ok()
        && !outbound.is_empty()
    {
        on_host_outbound(outbound);
    }
}

pub(crate) async fn wait_session_shutdown(rx: &mut watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            core::future::pending::<()>().await;
        }
    }
}

/// Sends `out` onto `output_tx` unless `shutdown_rx` fires first (preventing deadlock when
/// `output_tx` is saturated). Returns `true` to continue driving the session, or `false` to exit.
async fn send_output_or_shutdown(
    output_tx: &mpsc::Sender<ProjectionOutput>,
    shutdown_rx: &mut watch::Receiver<bool>,
    out: ProjectionOutput,
) -> bool {
    let is_final = matches!(out, ProjectionOutput::Final(_));
    tokio::select! {
        biased;
        _ = wait_session_shutdown(shutdown_rx) => false,
        res = output_tx.send(out) => res.is_ok() && !is_final,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_ui_host_session<Pr, P, OnOut>(
    mut sub: UiRoomSubscription<P>,
    factory: UiHostAppFactory,
    mut projection: Pr,
    control_rx: mpsc::Receiver<UiHostControl>,
    output_tx: mpsc::Sender<ProjectionOutput>,
    mut shutdown_rx: watch::Receiver<bool>,
    init_tx: oneshot::Sender<Result<Option<ProjectionOutput>, SyncServerError>>,
    keepalive: Option<(Duration, Bytes)>,
    mut on_host_outbound: OnOut,
    _permit: OwnedSemaphorePermit,
) where
    Pr: UiProjection,
    P: RoomPolicy + Send + 'static,
    OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>),
{
    let mut surface = factory(sub.room_handle.clone());
    let mut frame_id = 1u64;
    let mut merged = ChangeSet::default();
    let mut host_records = Vec::new();
    let mut outbound = Vec::new();

    let _ = reconcile_surface_quiescent(&mut surface, &mut frame_id, &mut merged);
    flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);

    let initial = match projection.emit_initial(surface.store()) {
        Ok(out) => out,
        Err(err) => {
            let _ = init_tx.send(Err(SyncServerError::Render(err.to_string())));
            return;
        }
    };
    let initially_closed = projection.is_closed();
    if init_tx.send(Ok(initial)).is_err() || initially_closed {
        return;
    }

    let mut keepalive_state = keepalive.and_then(|(interval, bytes)| {
        (!interval.is_zero()).then(|| {
            let mut iv = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            (iv, bytes)
        })
    });

    let mut control_rx = Some(control_rx);
    loop {
        if projection.is_closed() || *shutdown_rx.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = wait_session_shutdown(&mut shutdown_rx) => break,
            _ = output_tx.closed() => break,
            ctrl = async {
                match control_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => core::future::pending::<Option<UiHostControl>>().await,
                }
            } => {
                let Some(ctrl) = ctrl else {
                    control_rx = None;
                    continue;
                };
                match ctrl {
                    UiHostControl::Close => break,
                    UiHostControl::KeyframeRequest => {
                        if let Ok(Some(out)) = projection.emit_resync(surface.store())
                            && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, out).await
                        {
                            break;
                        }
                    }
                    UiHostControl::EventBatch(raw) => {
                        if let Ok(buf) = EventBatchBuf::decode_wire(&raw) {
                            let _ = surface.dispatch_events(buf.as_validated());
                            flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                            frame_id = frame_id.saturating_add(1);
                            if reconcile_surface_quiescent(&mut surface, &mut frame_id, &mut merged) {
                                flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                                if let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                                    && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, out).await
                                {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            ev = sub.rx.recv() => {
                let Some(first) = ev else { break };
                let now_ms = current_epoch_ms();
                ingest_ui_event(&sub, first, now_ms);
                // Coalesce burst arrivals before running a single quiescent reconcile pass.
                for _ in 0..32 {
                    match sub.rx.try_recv() {
                        Ok(next) => ingest_ui_event(&sub, next, now_ms),
                        Err(_) => break,
                    }
                }
                let _ = sub.resync_if_needed(now_ms);
                frame_id = frame_id.saturating_add(1);
                if reconcile_surface_quiescent(&mut surface, &mut frame_id, &mut merged) {
                    flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                    if let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                        && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, out).await
                    {
                        break;
                    }
                }
            }
            _ = surface.wait_for_work() => {
                frame_id = frame_id.saturating_add(1);
                if reconcile_surface_quiescent(&mut surface, &mut frame_id, &mut merged) {
                    flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                    if let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                        && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, out).await
                    {
                        break;
                    }
                }
            }
            _ = async {
                match keepalive_state.as_mut() {
                    Some((iv, _)) => {
                        iv.tick().await;
                    }
                    None => core::future::pending::<()>().await,
                }
            } => {
                if let Some((_, ref ka_bytes)) = keepalive_state
                    && !send_output_or_shutdown(
                        &output_tx,
                        &mut shutdown_rx,
                        ProjectionOutput::Commit(ka_bytes.clone()),
                    )
                    .await
                {
                    break;
                }
            }
        }
    }
}
