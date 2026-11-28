//! Live multi-room wire server ([`SyncWireServer`]) wiring [`NveWireServer`] + [`RoomRegistry`] +
//! [`UiHostPool`] for CRDT peers, thin `NVE2` native clients, 20–30 Hz zero-alloc presence ticks,
//! abrupt disconnect eviction, and O(1)-memory backpressure recovery.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use nve_interop::crdt::CrdtRecord;
use nve_sync::{
    AllowAllPolicy, OutboundChannel, OutboundPacket, RoomId, RoomPolicy, SessionId, SyncDoc,
    SyncError,
};
use nve_wire::{
    NveWireServer, NveWireServerEvent, NveWireTransportError, NveWireTransportKind,
};
use nve_wire_core::{
    encode_wire_frame_into_vec, NveWireChannel, NveWireHeader, NveWireKind,
    NVE_WIRE_FLAG_DATAGRAM,
};
use tokio::sync::{mpsc, watch};

use crate::host_session::{UiHostAppFactory, UiHostControl, UiHostPool, DEFAULT_UI_HOST_CHANNEL_CAP};
use crate::projection::{NveWireProjection, ProjectionOutput};
use crate::registry::{
    current_epoch_ms, PresenceSubscription, RoomRegistry, SyncPresenceTickScratch,
};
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

struct WireDispatchCtx<P: RoomPolicy + Send + 'static> {
    wire: Arc<NveWireServer>,
    registry: RoomRegistry<P>,
    next_seq: Arc<AtomicU32>,
    pending_digests: Arc<Mutex<HashSet<u32>>>,
}

impl<P: RoomPolicy + Send + 'static> Clone for WireDispatchCtx<P> {
    fn clone(&self) -> Self {
        Self {
            wire: Arc::clone(&self.wire),
            registry: self.registry.clone(),
            next_seq: Arc::clone(&self.next_seq),
            pending_digests: Arc::clone(&self.pending_digests),
        }
    }
}

impl<P: RoomPolicy + Send + 'static> WireDispatchCtx<P> {
    fn flush_outbound(&self, outbound: &mut Vec<(SessionId, OutboundPacket)>) {
        let mut encode_buf = Vec::new();
        for (sid, pkt) in outbound.drain(..) {
            let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
            let (channel, kind, flags) = match pkt.channel {
                OutboundChannel::ReliableSync => {
                    (NveWireChannel::StateSync, NveWireKind::CrdtDelta, 0)
                }
                OutboundChannel::ReliablePresence => {
                    (NveWireChannel::Presence, NveWireKind::Presence, 0)
                }
                OutboundChannel::PresenceDatagram => (
                    NveWireChannel::Presence,
                    NveWireKind::Presence,
                    NVE_WIRE_FLAG_DATAGRAM,
                ),
            };
            let header = NveWireHeader {
                channel,
                kind,
                flags,
                sequence: seq,
                payload_len: pkt.payload.len() as u32,
            };
            if encode_wire_frame_into_vec(header, &pkt.payload, &mut encode_buf).is_err() {
                continue;
            }
            let encoded = Bytes::copy_from_slice(&encode_buf);
            if pkt.channel == OutboundChannel::PresenceDatagram {
                let _ = self.wire.send_raw_datagram_to_peer(sid.raw(), encoded);
                continue;
            }
            if let Err(NveWireTransportError::Backpressure(_)) =
                self.wire.send_raw_reliable_to_peer(sid.raw(), kind, encoded)
                && self.wire.take_peer_needs_digest(sid.raw())
            {
                self.pending_digests
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(sid.raw());
            }
        }
    }

    fn retry_pending_digests(&self) {
        let peers: Vec<u32> = {
            let mut guard = self.pending_digests.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_empty() {
                return;
            }
            guard.drain().collect()
        };
        let mut outbound = Vec::new();
        let mut encode_buf = Vec::new();
        for sid in peers {
            let Some(sync_sid) = SessionId::new(sid) else {
                continue;
            };
            outbound.clear();
            self.registry
                .mark_peer_needs_digest_and_drain(sync_sid, &mut outbound);
            for (_, pkt) in outbound.drain(..) {
                let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
                let header = NveWireHeader {
                    channel: NveWireChannel::StateSync,
                    kind: NveWireKind::CrdtDelta,
                    flags: 0,
                    sequence: seq,
                    payload_len: pkt.payload.len() as u32,
                };
                if encode_wire_frame_into_vec(header, &pkt.payload, &mut encode_buf).is_err() {
                    continue;
                }
                let encoded = Bytes::copy_from_slice(&encode_buf);
                if let Err(NveWireTransportError::Backpressure(_)) = self
                    .wire
                    .send_raw_reliable_to_peer(sid, NveWireKind::CrdtDelta, encoded)
                {
                    // Queue is still saturated — retry on the next tick until peer drains or is evicted.
                    self.pending_digests
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(sid);
                }
            }
        }
    }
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
        let ctx = WireDispatchCtx {
            wire: Arc::clone(&wire),
            registry,
            next_seq: Arc::new(AtomicU32::new(1)),
            pending_digests: Arc::new(Mutex::new(HashSet::new())),
        };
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
    let mut thin_sessions: HashMap<u32, mpsc::Sender<UiHostControl>> = HashMap::new();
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
                                attach_thin_client_session(
                                    &ctx,
                                    pool,
                                    session_id,
                                    room_id,
                                    factory,
                                    config.ui_session_output_cap,
                                    &mut thin_sessions,
                                )
                                .await;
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
                                if let Some(ctrl_tx) = thin_sessions.get(&session_id) {
                                    let _ = ctrl_tx.try_send(UiHostControl::EventBatch(
                                        Bytes::from(frame.payload),
                                    ));
                                }
                            }
                            NveWireKind::KeyframeRequest => {
                                if let Some(ctrl_tx) = thin_sessions.get(&session_id) {
                                    let _ = ctrl_tx.try_send(UiHostControl::KeyframeRequest);
                                }
                            }
                            _ => {}
                        }
                    }
                    NveWireServerEvent::PeerDisconnected { session_id } => {
                        if let Some(ctrl_tx) = thin_sessions.remove(&session_id) {
                            let _ = ctrl_tx.try_send(UiHostControl::Close);
                        }
                        ctx.pending_digests
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&session_id);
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
                ctx.retry_pending_digests();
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

    for (_, ctrl_tx) in thin_sessions.drain() {
        let _ = ctrl_tx.try_send(UiHostControl::Close);
    }
}

async fn attach_thin_client_session<P: RoomPolicy + Send + 'static>(
    ctx: &WireDispatchCtx<P>,
    pool: &UiHostPool,
    session_id: u32,
    room_id: RoomId,
    factory: UiHostAppFactory,
    output_cap: usize,
    thin_sessions: &mut HashMap<u32, mpsc::Sender<UiHostControl>>,
) {
    let Ok(sub) = ctx.registry.open_ui_subscription(
        room_id,
        PresenceSubscription::Full,
        current_epoch_ms(),
    ) else {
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
        return;
    };

    if let Some(init_out) = initial {
        let seq = ctx.next_seq.fetch_add(1, Ordering::Relaxed);
        let _ = ctx
            .wire
            .send_scene_keyframe_to_peer(session_id, seq, init_out.as_bytes());
    }

    let ctrl_clone = handle.control_tx.clone();
    thin_sessions.insert(session_id, handle.control_tx);

    let wire = Arc::clone(&ctx.wire);
    let next_seq = Arc::clone(&ctx.next_seq);
    ctx.wire.runtime_handle().spawn(async move {
        let mut encode_buf = Vec::new();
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
            let header = NveWireHeader {
                channel: NveWireChannel::UiScene,
                kind,
                flags: 0,
                sequence: seq,
                payload_len: payload.len() as u32,
            };
            if encode_wire_frame_into_vec(header, &payload, &mut encode_buf).is_err() {
                continue;
            }
            let encoded = Bytes::copy_from_slice(&encode_buf);
            match wire.send_raw_reliable_to_peer(session_id, kind, encoded) {
                Ok(true) => {}
                Ok(false) => break,
                Err(NveWireTransportError::Backpressure(_)) => {
                    if wire.peer_needs_keyframe(session_id) {
                        let _ = ctrl_clone.try_send(UiHostControl::KeyframeRequest);
                    }
                }
                Err(_) => break,
            }
        }
    });
}
