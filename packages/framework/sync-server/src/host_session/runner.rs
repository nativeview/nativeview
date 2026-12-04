//! Shared `!Send` `LocalSet` UI host session runner driving any [`HostSurface`] (either
//! [`nativeview_dioxus::DioxusSurface`] or [`nativeview_view::ReactiveSurface`]) against any
//! [`HostRoomSub`] for BOTH [`crate::NvWireProjection`] and [`crate::HtmlDsdProjection`].

use core::future::Future;
use core::task::Waker;
use core::time::Duration;

use bytes::Bytes;
use nativeview_abi::{EventBatchBuf, ValidatedEvents};
use nativeview_interop::crdt::{CrdtRecord, MAX_WIRE_BYTES};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_sync::{OutboundPacket, RoomPolicy, SessionId, SyncFrame};
use tokio::sync::{mpsc, oneshot, watch, OwnedSemaphorePermit};

use crate::host_session::UiHostControl;
use crate::projection::{ProjectionOutput, UiProjection};
use crate::registry::{current_epoch_ms, RoomUiEvent};
use crate::SyncServerError;

/// Maximum synchronous follow-up `poll_work` + `reconcile` passes per reactive wake.
const MAX_SYNC_FOLLOWUP_PASSES: usize = 16;

/// Abstraction unifying server-side reactive surfaces (`DioxusSurface` and `ReactiveSurface`)
/// inside the single `UiHostPool` session loop.
pub(crate) trait HostSurface {
    fn poll_work(&mut self, waker: &Waker) -> bool;
    fn reconcile_frame(&mut self, frame_id: u64);
    fn last_changes(&self) -> &ChangeSet;
    fn store(&self) -> &NodeStore;
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;
    fn wait_for_work(&mut self) -> impl Future<Output = ()> + '_;
}

#[cfg(feature = "dioxus")]
impl HostSurface for nativeview_dioxus::DioxusSurface {
    #[inline]
    fn poll_work(&mut self, waker: &Waker) -> bool {
        nativeview_dioxus::DioxusSurface::poll_work(self, waker)
    }

    #[inline]
    fn reconcile_frame(&mut self, frame_id: u64) {
        let _ = nativeview_dioxus::DioxusSurface::reconcile(self, nativeview_abi::FrameId(frame_id));
    }

    #[inline]
    fn last_changes(&self) -> &ChangeSet {
        nativeview_dioxus::DioxusSurface::last_changes(self)
    }

    #[inline]
    fn store(&self) -> &NodeStore {
        nativeview_dioxus::DioxusSurface::store(self)
    }

    #[inline]
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        nativeview_dioxus::DioxusSurface::dispatch_events(self, events)
    }

    #[inline]
    fn wait_for_work(&mut self) -> impl Future<Output = ()> + '_ {
        nativeview_dioxus::DioxusSurface::wait_for_work(self)
    }
}

#[cfg(feature = "view")]
impl HostSurface for nativeview_view::ReactiveSurface {
    #[inline]
    fn poll_work(&mut self, waker: &Waker) -> bool {
        nativeview_view::ReactiveSurface::poll_work(self, waker)
    }

    #[inline]
    fn reconcile_frame(&mut self, frame_id: u64) {
        let _ = nativeview_view::ReactiveSurface::reconcile(self, nativeview_abi::FrameId(frame_id));
    }

    #[inline]
    fn last_changes(&self) -> &ChangeSet {
        nativeview_view::ReactiveSurface::last_changes(self)
    }

    #[inline]
    fn store(&self) -> &NodeStore {
        nativeview_view::ReactiveSurface::store(self)
    }

    #[inline]
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        nativeview_view::ReactiveSurface::dispatch_events(self, events)
    }

    #[inline]
    fn wait_for_work(&mut self) -> impl Future<Output = ()> + '_ {
        nativeview_view::ReactiveSurface::wait_for_work(self)
    }
}

/// Abstraction unifying room UI subscriptions (`UiRoomSubscription` and `ViewUiRoomSubscription`).
pub(crate) trait HostRoomSub {
    fn ingest_sync_frame(&self, frame: SyncFrame, now_ms: u64);
    fn ingest_presence_bytes(&self, bytes: &[u8], now_ms: u64);
    fn take_host_records(&self, out: &mut Vec<CrdtRecord>) -> usize;
    fn commit_host_records(
        &self,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError>;
    fn resync_if_needed(&self, now_ms: u64) -> Result<bool, SyncServerError>;
    fn rx_mut(&mut self) -> &mut mpsc::Receiver<RoomUiEvent>;
}

#[cfg(feature = "dioxus")]
impl<P: RoomPolicy + Send + 'static> HostRoomSub for crate::registry::UiRoomSubscription<P> {
    fn ingest_sync_frame(&self, frame: SyncFrame, now_ms: u64) {
        let _ = self.room_handle.ingest_sync_frame(frame, now_ms);
    }

    fn ingest_presence_bytes(&self, bytes: &[u8], now_ms: u64) {
        let _ = self.room_handle.ingest_presence_bytes(bytes, now_ms);
    }

    fn take_host_records(&self, out: &mut Vec<CrdtRecord>) -> usize {
        self.room_handle.take_host_records(out)
    }

    fn commit_host_records(
        &self,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        crate::registry::UiRoomSubscription::commit_host_records(self, records, now_ms, outbound)
    }

    fn resync_if_needed(&self, now_ms: u64) -> Result<bool, SyncServerError> {
        crate::registry::UiRoomSubscription::resync_if_needed(self, now_ms)
    }

    fn rx_mut(&mut self) -> &mut mpsc::Receiver<RoomUiEvent> {
        &mut self.rx
    }
}

#[cfg(feature = "view")]
impl<P: RoomPolicy + Send + 'static> HostRoomSub for crate::registry::ViewUiRoomSubscription<P> {
    fn ingest_sync_frame(&self, frame: SyncFrame, now_ms: u64) {
        let _ = self.room_handle.ingest_sync_frame(frame, now_ms);
    }

    fn ingest_presence_bytes(&self, bytes: &[u8], now_ms: u64) {
        let _ = self.room_handle.ingest_presence_bytes(bytes, now_ms);
    }

    fn take_host_records(&self, out: &mut Vec<CrdtRecord>) -> usize {
        self.room_handle.take_host_records(out)
    }

    fn commit_host_records(
        &self,
        records: Vec<CrdtRecord>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        crate::registry::ViewUiRoomSubscription::commit_host_records(
            self, records, now_ms, outbound,
        )
    }

    fn resync_if_needed(&self, now_ms: u64) -> Result<bool, SyncServerError> {
        crate::registry::ViewUiRoomSubscription::resync_if_needed(self, now_ms)
    }

    fn rx_mut(&mut self) -> &mut mpsc::Receiver<RoomUiEvent> {
        &mut self.rx
    }
}

pub(crate) fn reconcile_host_surface_quiescent<S: HostSurface>(
    surface: &mut S,
    frame_id: &mut u64,
    merged: &mut ChangeSet,
) -> bool {
    let noop = Waker::noop();
    let _ = surface.poll_work(noop);
    surface.reconcile_frame(*frame_id);
    merged.copy_from(surface.last_changes());
    for _ in 0..MAX_SYNC_FOLLOWUP_PASSES {
        if !surface.poll_work(noop) {
            break;
        }
        *frame_id = frame_id.saturating_add(1);
        surface.reconcile_frame(*frame_id);
        if !surface.last_changes().is_empty() {
            merged.merge_from(surface.last_changes());
        }
    }
    !merged.is_empty()
}

/// Reconciles a [`nativeview_dioxus::DioxusSurface`] until synchronous reactive follow-ups (such as
/// `<RoomProvider>`'s `WakeNotifier` flushing `Signal<u32>` updates) are quiescent, merging every
/// pass's [`ChangeSet`] into caller-owned `merged`.
#[cfg(feature = "dioxus")]
pub fn reconcile_surface_quiescent(
    surface: &mut nativeview_dioxus::DioxusSurface,
    frame_id: &mut u64,
    merged: &mut ChangeSet,
) -> bool {
    reconcile_host_surface_quiescent(surface, frame_id, merged)
}

/// Reconciles a [`nativeview_view::ReactiveSurface`] until synchronous reactive follow-ups (such as
/// `RoomProvider`'s `SyncBridge` drain hook flushing detached triggers) are quiescent, merging every
/// pass's [`ChangeSet`] into caller-owned `merged`.
#[cfg(feature = "view")]
pub fn reconcile_reactive_surface_quiescent(
    surface: &mut nativeview_view::ReactiveSurface,
    frame_id: &mut u64,
    merged: &mut ChangeSet,
) -> bool {
    reconcile_host_surface_quiescent(surface, frame_id, merged)
}

fn ingest_ui_event<Sub: HostRoomSub>(sub: &Sub, ev: RoomUiEvent, now_ms: u64) {
    match ev {
        RoomUiEvent::SyncDelta(bytes) => {
            if let Ok(frame) = SyncFrame::decode(&bytes, MAX_WIRE_BYTES) {
                sub.ingest_sync_frame(frame, now_ms);
            }
        }
        RoomUiEvent::Presence(bytes) => {
            sub.ingest_presence_bytes(&bytes, now_ms);
        }
    }
}

fn flush_host_records<Sub, OnOut>(
    sub: &Sub,
    host_records: &mut Vec<CrdtRecord>,
    outbound: &mut Vec<(SessionId, OutboundPacket)>,
    on_host_outbound: &mut OnOut,
) where
    Sub: HostRoomSub,
    OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>),
{
    host_records.clear();
    if sub.take_host_records(host_records) == 0 {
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
pub(crate) async fn run_ui_host_session_core<S, Sub, Pr, OnOut>(
    mut sub: Sub,
    mut surface: S,
    mut projection: Pr,
    control_rx: mpsc::Receiver<UiHostControl>,
    output_tx: mpsc::Sender<ProjectionOutput>,
    mut shutdown_rx: watch::Receiver<bool>,
    init_tx: oneshot::Sender<Result<Option<ProjectionOutput>, SyncServerError>>,
    keepalive: Option<(Duration, Bytes)>,
    mut on_host_outbound: OnOut,
    _permit: OwnedSemaphorePermit,
) where
    S: HostSurface,
    Sub: HostRoomSub,
    Pr: UiProjection,
    OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>),
{
    let mut frame_id = 1u64;
    let mut merged = ChangeSet::default();
    let mut host_records = Vec::new();
    let mut outbound = Vec::new();

    let _ = reconcile_host_surface_quiescent(&mut surface, &mut frame_id, &mut merged);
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
                            let changed = reconcile_host_surface_quiescent(
                                &mut surface,
                                &mut frame_id,
                                &mut merged,
                            );
                            flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                            if changed
                                && let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                                && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, out).await
                            {
                                break;
                            }
                        }
                    }
                }
            }
            ev = sub.rx_mut().recv() => {
                let Some(first) = ev else { break };
                let now_ms = current_epoch_ms();
                ingest_ui_event(&sub, first, now_ms);
                // Coalesce burst arrivals before running a single quiescent reconcile pass.
                for _ in 0..32 {
                    match sub.rx_mut().try_recv() {
                        Ok(next) => ingest_ui_event(&sub, next, now_ms),
                        Err(_) => break,
                    }
                }
                let _ = sub.resync_if_needed(now_ms);
                frame_id = frame_id.saturating_add(1);
                let changed = reconcile_host_surface_quiescent(&mut surface, &mut frame_id, &mut merged);
                flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                if changed
                    && let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                    && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, out).await
                {
                    break;
                }
            }
            _ = surface.wait_for_work() => {
                frame_id = frame_id.saturating_add(1);
                let changed = reconcile_host_surface_quiescent(&mut surface, &mut frame_id, &mut merged);
                flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                if changed
                    && let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                    && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, out).await
                {
                    break;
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
