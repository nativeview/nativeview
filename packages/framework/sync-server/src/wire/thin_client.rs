//! Thin-client `NvWireProjection` session attachment & keyframe retry bookkeeping for
//! [`super::server::SyncWireServer`].

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(any(feature = "dioxus", feature = "view"))]
use bytes::BytesMut;
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_sync::{RoomId, RoomPolicy};
use nativeview_wire::NvWireServer;
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_wire::NvWireTransportError;
#[cfg(any(feature = "dioxus", feature = "view"))]
use nativeview_wire_core::{NvWireChannel, NvWireHeader, NvWireKind};
use tokio::sync::{mpsc, watch};

#[cfg(any(feature = "dioxus", feature = "view"))]
use super::dispatch::{encode_into_bytes, WireDispatchCtx};
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::host_session::{HostAppFactoryKind, UiHostPool};
use crate::host_session::UiHostControl;
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::projection::{NvWireProjection, ProjectionOutput};
#[cfg(any(feature = "dioxus", feature = "view"))]
use crate::registry::{current_epoch_ms, PresenceSubscription};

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

#[cfg(any(feature = "dioxus", feature = "view"))]
pub(super) async fn attach_thin_client_session<P: RoomPolicy + Send + 'static>(
    ctx: WireDispatchCtx<P>,
    pool: UiHostPool,
    session_id: u32,
    room_id: RoomId,
    factory: HostAppFactoryKind,
    output_cap: usize,
    thin_state: Arc<Mutex<ThinSessionsState>>,
) {
    let out_ctx = ctx.clone();
    let spawn_res = match factory {
        #[cfg(feature = "dioxus")]
        HostAppFactoryKind::Dioxus(dioxus_factory) => {
            let Ok(sub) = ctx.registry.open_ui_subscription(
                room_id,
                PresenceSubscription::Full,
                current_epoch_ms(),
            ) else {
                ctx.wire.evict_peer(session_id);
                return;
            };
            pool.spawn_session(
                sub,
                dioxus_factory,
                NvWireProjection::new,
                output_cap,
                None,
                move |packets| out_ctx.flush_outbound(packets),
            )
            .await
        }
        #[cfg(feature = "view")]
        HostAppFactoryKind::View(view_factory) => {
            let Ok(sub) = ctx.registry.open_view_ui_subscription(
                room_id,
                PresenceSubscription::Full,
                current_epoch_ms(),
            ) else {
                ctx.wire.evict_peer(session_id);
                return;
            };
            pool.spawn_view_session(
                sub,
                view_factory,
                NvWireProjection::new,
                output_cap,
                None,
                move |packets| out_ctx.flush_outbound(packets),
            )
            .await
        }
    };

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
    while let Some(out) = handle.output_rx.recv().await {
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
            payload_len,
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
}
