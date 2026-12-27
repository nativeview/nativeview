//! Shared `!Send` `LocalSet` UI host session runner driving one [`ReactiveSurface`] against its
//! [`UiRoomSubscription`] for BOTH [`crate::NvWireProjection`] and [`crate::HtmlDsdProjection`].

use core::task::Waker;
use core::time::Duration;

use bytes::Bytes;
use nativeview_abi::{EventBatchBuf, FrameId};
use nativeview_crdt::CrdtRecord;
use nativeview_store::ChangeSet;
use nativeview_sync::{
    DEFAULT_MAX_SNAPSHOT_BYTES, OutboundPacket, PeerRole, RoomPolicy, SessionId, SyncFrame,
};
use nativeview_view::ReactiveSurface;
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot, watch};

use crate::SyncServerError;
use crate::host_session::UiHostControl;
use crate::projection::{ProjectionOutput, UiProjection};
use crate::registry::{RoomUiEvent, UiRoomSubscription, current_epoch_ms};

/// Maximum synchronous follow-up `poll_work` + `reconcile` passes per reactive wake.
const MAX_SYNC_FOLLOWUP_PASSES: usize = 16;

/// Reconciles a [`ReactiveSurface`] until synchronous reactive follow-ups (such as
/// `RoomProvider`'s `SyncBridge` drain hook flushing detached triggers) are quiescent, merging every
/// pass's [`ChangeSet`] into caller-owned `merged`.
pub fn reconcile_surface_quiescent(
    surface: &mut ReactiveSurface,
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
            if let Ok(frame) = SyncFrame::decode_snapshot(&bytes, DEFAULT_MAX_SNAPSHOT_BYTES) {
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
    host_records: &mut Vec<CrdtRecord>,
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
    let now_ms = current_epoch_ms();
    let _ = sub.commit_host_records(recs, now_ms, outbound);
    if !outbound.is_empty() {
        on_host_outbound(outbound);
    }
    // What the room refused may hang below what it accepted.
    let _ = sub.resync_if_needed(now_ms);
}

/// Role of a hosted session, `None` once its person lost access.
pub(crate) type SessionAccess = watch::Receiver<Option<PeerRole>>;

/// Waits until the person of this session loses access.
pub(crate) async fn access_lost(access: &mut SessionAccess) {
    if access.wait_for(Option::is_none).await.is_err() {
        // The session ended in another way, which its channels tell.
        core::future::pending::<()>().await;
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
    access: &mut SessionAccess,
    out: ProjectionOutput,
) -> bool {
    let is_final = matches!(out, ProjectionOutput::Final(_));
    tokio::select! {
        biased;
        _ = wait_session_shutdown(shutdown_rx) => false,
        _ = access_lost(access) => false,
        res = output_tx.send(out) => res.is_ok() && !is_final,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_ui_host_session_core<P, Pr, OnOut>(
    mut sub: UiRoomSubscription<P>,
    mut surface: ReactiveSurface,
    mut projection: Pr,
    control_rx: mpsc::Receiver<UiHostControl>,
    output_tx: mpsc::Sender<ProjectionOutput>,
    mut shutdown_rx: watch::Receiver<bool>,
    init_tx: oneshot::Sender<Result<Option<ProjectionOutput>, SyncServerError>>,
    keepalive: Option<(Duration, Bytes)>,
    mut on_host_outbound: OnOut,
    _permit: OwnedSemaphorePermit,
) where
    P: RoomPolicy + Send + 'static,
    Pr: UiProjection,
    OnOut: FnMut(&mut Vec<(SessionId, OutboundPacket)>),
{
    let mut frame_id = 1u64;
    let mut merged = ChangeSet::default();
    let mut host_records = Vec::new();
    let mut outbound = Vec::new();

    let _ = reconcile_surface_quiescent(&mut surface, &mut frame_id, &mut merged);
    flush_host_records(
        &sub,
        &mut host_records,
        &mut outbound,
        &mut on_host_outbound,
    );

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
    let mut access = sub.access.clone();
    let mut role = sub.access.clone();
    loop {
        if projection.is_closed() || *shutdown_rx.borrow() {
            break;
        }
        tokio::select! {
            biased;
            _ = wait_session_shutdown(&mut shutdown_rx) => break,
            _ = access_lost(&mut access) => break,
            // The surface wakes up from this by itself.
            Ok(()) = role.changed() => {
                let now = *role.borrow_and_update();
                if let Some(now) = now {
                    sub.room_handle.set_in_process_role(now);
                }
            }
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
                            && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, &mut access, out).await
                        {
                            break;
                        }
                    }
                    UiHostControl::EventBatch(raw) => {
                        if let Ok(buf) = EventBatchBuf::decode_wire(&raw) {
                            let _ = surface.dispatch_events(buf.as_validated());
                            flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                            frame_id = frame_id.saturating_add(1);
                            let changed = reconcile_surface_quiescent(
                                &mut surface,
                                &mut frame_id,
                                &mut merged,
                            );
                            flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                            if changed
                                && let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                                && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, &mut access, out).await
                            {
                                break;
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
                let changed = reconcile_surface_quiescent(&mut surface, &mut frame_id, &mut merged);
                flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                if changed
                    && let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                    && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, &mut access, out).await
                {
                    break;
                }
            }
            _ = surface.wait_for_work() => {
                frame_id = frame_id.saturating_add(1);
                let changed = reconcile_surface_quiescent(&mut surface, &mut frame_id, &mut merged);
                flush_host_records(&sub, &mut host_records, &mut outbound, &mut on_host_outbound);
                if changed
                    && let Ok(Some(out)) = projection.emit_commit(surface.store(), &merged)
                    && !send_output_or_shutdown(&output_tx, &mut shutdown_rx, &mut access, out).await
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
                        &mut access,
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
