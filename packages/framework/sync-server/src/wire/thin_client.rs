//! Thin-client `NvWireProjection` session attachment & keyframe retry bookkeeping for
//! [`super::server::SyncWireServer`].

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bytes::BytesMut;
use nativeview_sync::{Person, RoomId, RoomPolicy, SyncError};
use nativeview_wire::NvWireServer;
use nativeview_wire::NvWireTransportError;
use nativeview_wire_core::{
    NvWireChannel, NvWireFrame, NvWireHeader, NvWireKind, NvWireRejectReason,
};
use tokio::sync::{mpsc, watch};

use super::dispatch::{WireDispatchCtx, encode_into_bytes};
use crate::SyncServerError;
use crate::host_session::UiHostControl;
use crate::host_session::{UiHostAppFactory, UiHostPool};
use crate::projection::{NvWireProjection, ProjectionOutput};
use crate::registry::{PresenceSubscription, current_epoch_ms};

pub(super) struct ThinSessionEntry {
    pub(super) control_tx: mpsc::Sender<UiHostControl>,
    pub(super) shutdown_tx: watch::Sender<bool>,
    pub(super) needs_keyframe_retry: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct ThinSessionsState {
    pub(super) connected: HashSet<u32>,
    pub(super) sessions: HashMap<u32, ThinSessionEntry>,
}

/// Retries at most one coalesced `KeyframeRequest` per tick for thin clients whose reliable queue
/// previously overflowed and has now regained free capacity (zero spin when stalled).
pub(super) fn retry_thin_client_keyframes(
    wire: &NvWireServer,
    thin_state: &Mutex<ThinSessionsState>,
) {
    let mut ready: Vec<(mpsc::Sender<UiHostControl>, Arc<AtomicBool>)> = Vec::new();
    {
        let st = thin_state.lock().unwrap_or_else(|e| e.into_inner());
        for (&sid, entry) in &st.sessions {
            if entry.needs_keyframe_retry.load(Ordering::Acquire)
                && wire.peer_has_reliable_capacity(sid)
            {
                entry.needs_keyframe_retry.store(false, Ordering::Release);
                ready.push((
                    entry.control_tx.clone(),
                    Arc::clone(&entry.needs_keyframe_retry),
                ));
            }
        }
    }
    for (ctrl_tx, retry_flag) in ready {
        if matches!(
            ctrl_tx.try_send(UiHostControl::KeyframeRequest),
            Err(mpsc::error::TrySendError::Full(_))
        ) {
            retry_flag.store(true, Ordering::Release);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn attach_thin_client_session<P: RoomPolicy + Send + 'static>(
    ctx: WireDispatchCtx<P>,
    pool: UiHostPool,
    session_id: u32,
    room_id: RoomId,
    person: Person,
    factory: UiHostAppFactory,
    output_cap: usize,
    thin_state: Arc<Mutex<ThinSessionsState>>,
) {
    let out_ctx = ctx.clone();
    let sub = match ctx.registry.open_ui_subscription(
        room_id,
        &person,
        PresenceSubscription::Full,
        current_epoch_ms(),
    ) {
        Ok(sub) => sub,
        // Closing the connection would only make the client connect again and again.
        Err(SyncServerError::Sync(SyncError::Unauthorized(_))) => {
            end_without_access(&ctx.wire, session_id);
            return;
        }
        Err(_) => {
            ctx.wire.evict_peer(session_id);
            return;
        }
    };
    let spawn_res = pool
        .spawn_session(
            sub,
            factory,
            NvWireProjection::new,
            output_cap,
            None,
            move |packets| out_ctx.flush_outbound(packets),
        )
        .await;

    let Ok((initial, mut handle)) = spawn_res else {
        ctx.wire.evict_peer(session_id);
        return;
    };

    let needs_keyframe_retry = Arc::new(AtomicBool::new(false));
    {
        let mut st = thin_state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.connected.contains(&session_id) {
            handle.close();
            return;
        }
        st.sessions.insert(
            session_id,
            ThinSessionEntry {
                control_tx: handle.control_tx.clone(),
                shutdown_tx: handle.shutdown_tx.clone(),
                needs_keyframe_retry: Arc::clone(&needs_keyframe_retry),
            },
        );
    }

    if let Some(init_out) = initial {
        let seq = ctx.next_seq.fetch_add(1, Ordering::Relaxed);
        match ctx
            .wire
            .send_scene_keyframe_to_peer(session_id, seq, init_out.as_bytes())
        {
            Ok(true) => {}
            Err(NvWireTransportError::Backpressure(_)) => {
                needs_keyframe_retry.store(true, Ordering::Release);
            }
            Ok(false) | Err(_) => {
                handle.close();
                thin_state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .sessions
                    .remove(&session_id);
                return;
            }
        }
    }

    let wire = Arc::clone(&ctx.wire);
    let next_seq = Arc::clone(&ctx.next_seq);
    let shutdown_tx = handle.shutdown_tx.clone();
    let mut encode_buf = BytesMut::with_capacity(4096);
    while let Some(out) = handle.next_output().await {
        let (kind, payload) = match out {
            ProjectionOutput::Initial(b) | ProjectionOutput::Resync(b) => {
                (NvWireKind::SceneKeyframe, b)
            }
            ProjectionOutput::Commit(b) | ProjectionOutput::Final(b) => {
                (NvWireKind::CommandDelta, b)
            }
        };
        let seq = next_seq.fetch_add(1, Ordering::Relaxed);
        let Ok(payload_len) = u32::try_from(payload.len()) else {
            continue;
        };
        let header = NvWireHeader {
            channel: NvWireChannel::UiScene,
            kind,
            flags: 0,
            sequence: seq,
            payload_len: nativeview_wire_core::ByteLen(payload_len),
        };
        let Some(encoded) = encode_into_bytes(&mut encode_buf, header, &payload) else {
            continue;
        };
        match wire.send_raw_reliable_to_peer(session_id, kind, encoded) {
            Ok(true) => {
                if kind == NvWireKind::SceneKeyframe {
                    needs_keyframe_retry.store(false, Ordering::Release);
                }
            }
            Ok(false) => break,
            Err(NvWireTransportError::Backpressure(_)) => {
                if wire.peer_needs_keyframe(session_id) {
                    needs_keyframe_retry.store(true, Ordering::Release);
                }
            }
            Err(_) => break,
        }
    }
    thin_state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sessions
        .remove(&session_id);
    let _ = shutdown_tx.send(true);
    if handle.is_access_lost() {
        end_without_access(&ctx.wire, session_id);
    }
}

/// Withdraws what a thin client has not received yet, and tells it why nothing follows.
fn end_without_access(wire: &NvWireServer, session_id: u32) {
    wire.withdraw_queued(session_id, NvWireChannel::UiScene);
    let reason = NvWireRejectReason::Unauthorized.encode("no access to this room");
    let _ = wire.send_frame_to_peer(session_id, &NvWireFrame::new(NvWireKind::Reject, 0, reason));
}
