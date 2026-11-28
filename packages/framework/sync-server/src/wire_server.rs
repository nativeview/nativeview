//! Live multi-room wire server ([`SyncWireServer`]) wiring [`NveWireServer`] + [`RoomRegistry`] +
//! [`UiHostPool`] for CRDT peers, thin `NVE2` native clients, 20–30 Hz zero-alloc presence ticks,
//! abrupt disconnect eviction, and O(1)-memory backpressure recovery.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use nve_interop::crdt::CrdtRecord;
use nve_sync::{AllowAllPolicy, OutboundPacket, RoomId, RoomPolicy, SessionId, SyncDoc, SyncError};
use nve_wire::{
    NveWireServer, NveWireServerEvent, NveWireTransportError, NveWireTransportKind,
};
use nve_wire_core::{NveWireChannel, NveWireHeader, NveWireKind};
use tokio::sync::{mpsc, watch};

use crate::host_session::{UiHostAppFactory, UiHostControl, UiHostPool, DEFAULT_UI_HOST_CHANNEL_CAP};
use crate::projection::{NveWireProjection, ProjectionOutput};
use crate::registry::{
    current_epoch_ms, PresenceSubscription, RoomRegistry, SyncPresenceTickScratch,
};
use crate::wire_dispatch::{encode_into_bytes, WireDispatchCtx};
use crate::SyncServerError;

/// Default presence broadcast tick interval (`33 ms` ≈ 30 Hz).
pub const DEFAULT_PRESENCE_TICK_MS: u64 = 33;

/// Metadata supplied to [`ThinClientSelector`] when a wire peer completes its handshake.
#[derive(Debug, Clone)]
pub struct PeerConnectInfo {
    pub session_id: u32,
    pub transport: NveWireTransportKind,
    pub bearer_token: String,
    pub client_capabilities: u32,
    pub upgrade_context: Option<Arc<dyn Any + Send + Sync>>,
}

/// Optional callback deciding whether a newly connected wire peer should receive a live server-side
/// `NveWireProjection` thin-client UI session (returning `Some((room_id, app_factory))`).
pub type ThinClientSelector =
    Arc<dyn Fn(&PeerConnectInfo) -> Option<(RoomId, UiHostAppFactory)> + Send + Sync>;

/// Configuration for [`SyncWireServer`].
#[derive(Clone)]
pub struct SyncWireServerConfig {
    pub presence_tick_interval: Duration,
    pub presence_scratch_peers: usize,
    pub ui_session_output_cap: usize,
    pub thin_client_selector: Option<ThinClientSelector>,
}

impl Default for SyncWireServerConfig {
    fn default() -> Self {
        Self {
            presence_tick_interval: Duration::from_millis(DEFAULT_PRESENCE_TICK_MS),
            presence_scratch_peers: 256,
            ui_session_output_cap: DEFAULT_UI_HOST_CHANNEL_CAP,
            thin_client_selector: None,
        }
    }
}

impl core::fmt::Debug for SyncWireServerConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SyncWireServerConfig")
            .field("presence_tick_interval", &self.presence_tick_interval)
            .field("presence_scratch_peers", &self.presence_scratch_peers)
            .field("ui_session_output_cap", &self.ui_session_output_cap)
            .field("has_thin_client_selector", &self.thin_client_selector.is_some())
            .finish()
    }
}

impl SyncWireServerConfig {
    pub fn with_presence_tick_interval(mut self, interval: Duration) -> Self {
        self.presence_tick_interval = interval.max(Duration::from_millis(10));
        self
    }

    pub fn with_thin_client_selector(mut self, selector: ThinClientSelector) -> Self {
        self.thin_client_selector = Some(selector);
        self
    }
}

struct ThinSessionEntry {
    control_tx: mpsc::Sender<UiHostControl>,
    shutdown_tx: watch::Sender<bool>,
    needs_keyframe_retry: Arc<AtomicBool>,
}

#[derive(Default)]
struct ThinSessionsState {
    connected: HashSet<u32>,
    sessions: HashMap<u32, ThinSessionEntry>,
}

/// Live server binding an [`NveWireServer`], a multi-room [`RoomRegistry`], and an optional
/// [`UiHostPool`] for thin `NVE2` clients.
pub struct SyncWireServer<P: RoomPolicy + Send + 'static = AllowAllPolicy> {
    ctx: WireDispatchCtx<P>,
    ui_pool: Option<UiHostPool>,
    shutdown_tx: watch::Sender<bool>,
}

impl<P: RoomPolicy + Send + 'static> SyncWireServer<P> {
    /// Attaches to `wire`'s unified `take_server_events()` lane and spawns the event/tick driver
    /// on `wire.runtime_handle()`.
    pub fn attach(
        wire: Arc<NveWireServer>,
        registry: RoomRegistry<P>,
        ui_pool: Option<UiHostPool>,
        config: SyncWireServerConfig,
    ) -> Result<Self, SyncServerError> {
        let events_rx = wire
            .take_server_events()
            .ok_or(SyncServerError::LaneAlreadyTaken("server_events"))?;
        let ctx = WireDispatchCtx::new(Arc::clone(&wire), registry);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let loop_ctx = ctx.clone();
        let loop_pool = ui_pool.clone();
        wire.runtime_handle().spawn(async move {
            run_sync_wire_loop(loop_ctx, loop_pool, config, events_rx, shutdown_rx).await;
        });

        Ok(Self {
            ctx,
            ui_pool,
            shutdown_tx,
        })
    }

    #[inline]
    pub fn wire(&self) -> &Arc<NveWireServer> {
        &self.ctx.wire
    }

    #[inline]
    pub fn registry(&self) -> &RoomRegistry<P> {
        &self.ctx.registry
    }

    #[inline]
    pub fn ui_pool(&self) -> Option<&UiHostPool> {
        self.ui_pool.as_ref()
    }

    /// Mutates `room_id`'s authoritative `SyncDoc` (e.g. from an HTTP `POST` `FormRoute` action),
    /// wakes all `HtmlDsdProjection` / `NveWireProjection` UI sessions, and immediately flushes
    /// the resulting CRDT delta to all connected QUIC / WebTransport / WSS CRDT peers.
    pub fn mutate_room_doc(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
    ) -> Result<usize, SyncServerError> {
        let mut outbound = Vec::new();
        let count = self.ctx.registry.mutate_room_doc(room_id, f, &mut outbound)?;
        if !outbound.is_empty() {
            self.ctx.flush_outbound(&mut outbound);
        }
        Ok(count)
    }

    /// Flushes externally drained room outbound packets onto the wire transport.
    pub fn flush_outbound_packets(&self, outbound: &mut Vec<(SessionId, OutboundPacket)>) {
        self.ctx.flush_outbound(outbound);
    }

    /// Stops the background event/presence loop (dropping all active thin-client UI sessions).
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

impl<P: RoomPolicy + Send + 'static> Drop for SyncWireServer<P> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn run_sync_wire_loop<P: RoomPolicy + Send + 'static>(
    ctx: WireDispatchCtx<P>,
    ui_pool: Option<UiHostPool>,
    config: SyncWireServerConfig,
    mut events_rx: mpsc::Receiver<NveWireServerEvent>,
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
                    NveWireServerEvent::PeerConnected {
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
                        if let (Some(selector), Some(pool)) =
                            (&config.thin_client_selector, &ui_pool)
                        {
                            let info = PeerConnectInfo {
                                session_id,
                                transport,
                                bearer_token,
                                client_capabilities,
                                upgrade_context,
                            };
                            if let Some((room_id, factory)) = selector(&info) {
                                // Spawn off the main loop so thin-client mount/pool setup never
                                // head-of-line blocks CRDT sync or presence across other rooms.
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
                                        factory,
                                        output_cap,
                                        spawn_thin,
                                    )
                                    .await;
                                });
                            }
                        }
                    }
                    NveWireServerEvent::Frame { session_id, frame, .. } => {
                        let now_ms = current_epoch_ms();
                        match frame.kind {
                            NveWireKind::CrdtDelta => {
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
                            NveWireKind::Presence => {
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
                            NveWireKind::EventBatch => {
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
                            NveWireKind::KeyframeRequest => {
                                let target = thin_state
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .sessions
                                    .get(&session_id)
                                    .map(|e| {
                                        (e.control_tx.clone(), Arc::clone(&e.needs_keyframe_retry))
                                    });
                                if let Some((ctrl_tx, retry_flag)) = target {
                                    // Coalesce while outbound queue is saturated to prevent CPU spin.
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
                    NveWireServerEvent::PeerDisconnected { session_id } => {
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
                ) && any_expired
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

/// Retries at most one coalesced `KeyframeRequest` per tick for thin clients whose reliable queue
/// previously overflowed and has now regained free capacity (zero spin when stalled).
fn retry_thin_client_keyframes(wire: &NveWireServer, thin_state: &Mutex<ThinSessionsState>) {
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

async fn attach_thin_client_session<P: RoomPolicy + Send + 'static>(
    ctx: WireDispatchCtx<P>,
    pool: UiHostPool,
    session_id: u32,
    room_id: RoomId,
    factory: UiHostAppFactory,
    output_cap: usize,
    thin_state: Arc<Mutex<ThinSessionsState>>,
) {
    let Ok(sub) = ctx.registry.open_ui_subscription(
        room_id,
        PresenceSubscription::Full,
        current_epoch_ms(),
    ) else {
        ctx.wire.evict_peer(session_id);
        return;
    };

    let out_ctx = ctx.clone();
    let Ok((initial, mut handle)) = pool
        .spawn_session(
            sub,
            factory,
            NveWireProjection::new,
            output_cap,
            None,
            move |packets| out_ctx.flush_outbound(packets),
        )
        .await
    else {
        ctx.wire.evict_peer(session_id);
        return;
    };

    let needs_keyframe_retry = Arc::new(AtomicBool::new(false));
    {
        let mut st = thin_state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.connected.contains(&session_id) {
            // Peer disconnected while `spawn_session` was in flight: tear down immediately.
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
            Err(NveWireTransportError::Backpressure(_)) => {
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
                (NveWireKind::SceneKeyframe, b)
            }
            ProjectionOutput::Commit(b) | ProjectionOutput::Final(b) => {
                (NveWireKind::CommandDelta, b)
            }
        };
        let seq = next_seq.fetch_add(1, Ordering::Relaxed);
        let Ok(payload_len) = u32::try_from(payload.len()) else {
            continue;
        };
        let header = NveWireHeader {
            channel: NveWireChannel::UiScene,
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
                if kind == NveWireKind::SceneKeyframe {
                    needs_keyframe_retry.store(false, Ordering::Release);
                }
            }
            Ok(false) => break,
            Err(NveWireTransportError::Backpressure(_)) => {
                // Coalesce keyframe retry onto the 33ms tick once queue capacity recovers
                // (never immediately emit `KeyframeRequest` in response to backpressure!).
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

#[cfg(test)]
mod tests {
    use super::*;
    use nve_wire::{NveWireClient, NveWireClientConfig, NveWireServerConfig};

    #[tokio::test]
    async fn retry_thin_client_keyframes_preserves_flag_when_control_tx_is_full() {
        let server = NveWireServer::bind_async(NveWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic"),
            "127.0.0.1:0".parse().expect("wss"),
            "retry-tok",
        ))
        .await
        .expect("bind");
        let mut events_rx = server.take_server_events().expect("events");
        let ws_url = format!("ws://{}/nve-wire", server.wss_addr());
        let _client = NveWireClient::connect_ws(
            &ws_url,
            &NveWireClientConfig::new("retry-tok", "retry-client"),
        )
        .await
        .expect("connect ws");
        let sid = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
            .await
            .expect("connected timeout")
            .expect("connected")
        {
            NveWireServerEvent::PeerConnected { session_id, .. } => session_id,
            other => unreachable!("expected PeerConnected, got {other:?}"),
        };
        assert!(server.peer_has_reliable_capacity(sid));

        let (ctrl_tx, mut ctrl_rx) = mpsc::channel(1);
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let retry_flag = Arc::new(AtomicBool::new(true));
        // Saturate control_tx so try_send returns Full.
        ctrl_tx
            .try_send(UiHostControl::KeyframeRequest)
            .expect("fill control_tx");

        let thin_state = Mutex::new(ThinSessionsState::default());
        thin_state.lock().unwrap_or_else(|e| e.into_inner()).sessions.insert(
            sid,
            ThinSessionEntry {
                control_tx: ctrl_tx,
                shutdown_tx,
                needs_keyframe_retry: Arc::clone(&retry_flag),
            },
        );

        // Full control_tx MUST re-store needs_keyframe_retry = true!
        retry_thin_client_keyframes(&server, &thin_state);
        assert!(
            retry_flag.load(Ordering::Acquire),
            "needs_keyframe_retry must stay true when control_tx is Full"
        );

        // Drain control_rx -> next retry delivers KeyframeRequest and clears flag.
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
