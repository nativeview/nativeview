//! Background wire event and presence-tick driver loop for [`super::SyncWireServer`].

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_sync::{OutboundPacket, Person, RoomPolicy, SessionId};
use nativeview_wire::NvWireServerEvent;
use nativeview_wire_core::NvWireKind;
use tokio::sync::{mpsc, watch};

use super::{PeerConnectInfo, SyncWireServerConfig};
use crate::host_session::{UiHostControl, UiHostPool};
use crate::registry::{SyncPresenceTickScratch, current_epoch_ms};
use crate::wire::dispatch::WireDispatchCtx;
use crate::wire::thin_client::{
    ThinSessionsState, attach_thin_client_session, retry_thin_client_keyframes,
};

pub(super) async fn run_sync_wire_loop<P: RoomPolicy + Send + 'static>(
    ctx: WireDispatchCtx<P>,
    ui_pool: Option<UiHostPool>,
    config: SyncWireServerConfig,
    mut events_rx: mpsc::Receiver<NvWireServerEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let thin_state = Arc::new(Mutex::new(ThinSessionsState::default()));
    let mut outbound: Vec<(SessionId, OutboundPacket)> = Vec::with_capacity(64);
    let mut tick_scratch = SyncPresenceTickScratch::with_capacity(config.presence_scratch_peers);

    let mut tick_iv = tokio::time::interval(config.presence_tick_interval);
    tick_iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            biased;
            _ = shutdown_rx.changed() => break,
            ev = events_rx.recv() => {
                let Some(ev) = ev else { break };
                match ev {
                    NvWireServerEvent::PeerConnected {
                        session_id,
                        transport,
                        bearer_token,
                        client_capabilities,
                        upgrade_context,
                    } => {
                        thin_state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .connected
                            .insert(session_id);
                        let info = PeerConnectInfo {
                            session_id,
                            transport,
                            bearer_token,
                            client_capabilities,
                            upgrade_context,
                        };
                        let resolver = config.person_resolver.as_ref();
                        let person = resolver
                            .and_then(|resolve| resolve(&info))
                            .unwrap_or_else(Person::anonymous);
                        if let Some(sync_sid) = SessionId::new(session_id) {
                            ctx.registry
                                .connect(sync_sid, person.clone(), current_epoch_ms());
                        }
                        if config.has_any_thin_selector()
                            && let Some(pool) = &ui_pool
                            && let Some((room_id, factory)) = config.select_thin_client(&info)
                        {
                            let spawn_ctx = ctx.clone();
                            let spawn_pool = pool.clone();
                            let spawn_thin = Arc::clone(&thin_state);
                            let output_cap = config.ui_session_output_cap;
                            ctx.wire.runtime_handle().spawn(async move {
                                attach_thin_client_session(
                                    spawn_ctx,
                                    spawn_pool,
                                    session_id,
                                    room_id,
                                    person,
                                    factory,
                                    output_cap,
                                    spawn_thin,
                                )
                                .await;
                            });
                        }
                    }
                    NvWireServerEvent::Frame { session_id, frame, .. } => {
                        let now_ms = current_epoch_ms();
                        match frame.kind {
                            NvWireKind::CrdtDelta => {
                                if let Some(sync_sid) = SessionId::new(session_id) {
                                    outbound.clear();
                                    let _ = ctx.registry.handle_sync_frame_bytes(
                                        sync_sid,
                                        &frame.payload,
                                        now_ms,
                                        &mut outbound,
                                    );
                                    if !outbound.is_empty() {
                                        ctx.flush_outbound(&mut outbound);
                                    }
                                }
                            }
                            NvWireKind::Presence => {
                                if let Some(sync_sid) = SessionId::new(session_id) {
                                    outbound.clear();
                                    let _ = ctx.registry.handle_presence_bytes(
                                        sync_sid,
                                        &frame.payload,
                                        now_ms,
                                        &mut outbound,
                                    );
                                    if !outbound.is_empty() {
                                        ctx.flush_outbound(&mut outbound);
                                    }
                                }
                            }
                            NvWireKind::EventBatch => {
                                let ctrl = thin_state
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .sessions
                                    .get(&session_id)
                                    .map(|e| e.control_tx.clone());
                                if let Some(ctrl_tx) = ctrl {
                                    let _ = ctrl_tx.try_send(UiHostControl::EventBatch(
                                        Bytes::from(frame.payload),
                                    ));
                                }
                            }
                            NvWireKind::KeyframeRequest => {
                                let target = thin_state
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .sessions
                                    .get(&session_id)
                                    .map(|e| {
                                        (e.control_tx.clone(), Arc::clone(&e.needs_keyframe_retry))
                                    });
                                if let Some((ctrl_tx, retry_flag)) = target {
                                    if ctx.wire.peer_has_reliable_capacity(session_id) {
                                        retry_flag.store(false, Ordering::Release);
                                        if matches!(
                                            ctrl_tx.try_send(UiHostControl::KeyframeRequest),
                                            Err(mpsc::error::TrySendError::Full(_))
                                        ) {
                                            retry_flag.store(true, Ordering::Release);
                                        }
                                    } else {
                                        retry_flag.store(true, Ordering::Release);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    NvWireServerEvent::PeerDisconnected { session_id } => {
                        let removed = {
                            let mut st = thin_state.lock().unwrap_or_else(|e| e.into_inner());
                            st.connected.remove(&session_id);
                            st.sessions.remove(&session_id)
                        };
                        if let Some(entry) = removed {
                            let _ = entry.shutdown_tx.send(true);
                        }
                        ctx.pending
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove_peer(session_id);
                        if let Some(sync_sid) = SessionId::new(session_id) {
                            outbound.clear();
                            let _ = ctx.registry.on_peer_disconnected(
                                sync_sid,
                                current_epoch_ms(),
                                &mut outbound,
                            );
                            if !outbound.is_empty() {
                                ctx.flush_outbound(&mut outbound);
                            }
                        }
                    }
                }
            }
            _ = tick_iv.tick() => {
                ctx.wire.evict_stalled_peers_if_expired();
                ctx.retry_pending_recovery();
                retry_thin_client_keyframes(&ctx.wire, &thin_state);
                let now_ms = current_epoch_ms();
                if let Ok((_, any_expired)) = ctx.registry.tick_presence_into(
                    now_ms,
                    &mut tick_scratch,
                    |_room_id, sessions, raw_wire_frame| {
                        if sessions.is_empty() {
                            return;
                        }
                        let shared = Bytes::copy_from_slice(raw_wire_frame);
                        for &sid in sessions {
                            let _ = ctx.wire.send_raw_datagram_to_peer(sid.raw(), shared.clone());
                        }
                    },
                ) && (any_expired || ctx.registry.has_any_pending_outbound())
                {
                    outbound.clear();
                    ctx.registry.drain_all_rooms_outbound(&mut outbound);
                    if !outbound.is_empty() {
                        ctx.flush_outbound(&mut outbound);
                    }
                }
            }
        }
    }

    let mut st = thin_state.lock().unwrap_or_else(|e| e.into_inner());
    st.connected.clear();
    for (_, entry) in st.sessions.drain() {
        let _ = entry.shutdown_tx.send(true);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use nativeview_wire::{NvWireClient, NvWireClientConfig, NvWireServer, NvWireServerConfig, NvWireServerEvent};
    use tokio::sync::{mpsc, watch};

    use crate::host_session::UiHostControl;
    use crate::wire::thin_client::{
        ThinSessionEntry, ThinSessionsState, retry_thin_client_keyframes,
    };

    #[tokio::test]
    async fn retry_thin_client_keyframes_preserves_flag_when_control_tx_is_full() {
        let server = NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic"),
            "127.0.0.1:0".parse().expect("wss"),
            "retry-tok",
        ))
        .await
        .expect("bind");
        let mut events_rx = server.take_server_events().expect("events");
        let ws_url = format!("ws://{}/nativeview-wire", server.wss_addr());
        let _client = NvWireClient::connect_ws(
            &ws_url,
            &NvWireClientConfig::new("retry-tok", "retry-client"),
        )
        .await
        .expect("connect ws");
        let sid = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
            .await
            .expect("connected timeout")
            .expect("connected")
        {
            NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
            other => unreachable!("expected PeerConnected, got {other:?}"),
        };
        assert!(server.peer_has_reliable_capacity(sid));

        let (ctrl_tx, mut ctrl_rx) = mpsc::channel(1);
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let retry_flag = Arc::new(AtomicBool::new(true));
        ctrl_tx
            .try_send(UiHostControl::KeyframeRequest)
            .expect("fill control_tx");

        let thin_state = Mutex::new(ThinSessionsState::default());
        thin_state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .insert(
                sid,
                ThinSessionEntry {
                    control_tx: ctrl_tx,
                    shutdown_tx,
                    needs_keyframe_retry: Arc::clone(&retry_flag),
                },
            );

        retry_thin_client_keyframes(&server, &thin_state);
        assert!(
            retry_flag.load(Ordering::Acquire),
            "needs_keyframe_retry must stay true when control_tx is Full"
        );

        let _ = ctrl_rx.try_recv().expect("drain prefill");
        retry_thin_client_keyframes(&server, &thin_state);
        assert!(!retry_flag.load(Ordering::Acquire));
        assert!(matches!(
            ctrl_rx.try_recv(),
            Ok(UiHostControl::KeyframeRequest)
        ));

        server.shutdown();
    }
}
