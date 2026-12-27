//! Live multi-room wire server ([`SyncWireServer`]) wiring [`NvWireServer`] + [`RoomRegistry`] +
//! [`UiHostPool`] for CRDT peers, thin `NV02` native clients, 20–30 Hz zero-alloc presence ticks,
//! abrupt disconnect eviction, and O(1)-memory backpressure recovery.

use std::any::Any;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use nativeview_crdt::{CrdtRecord, PeerId, VersionVector};
use nativeview_sync::{
    AllowAllPolicy, DocCompactionStats, OutboundPacket, Person, PersonId, RoomId, RoomPolicy,
    SaveMark, SessionId, SyncDoc, SyncError,
};
use nativeview_wire::{NvWireServer, NvWireServerEvent, NvWireTransportKind};
use nativeview_wire_core::NvWireKind;
use tokio::sync::{mpsc, watch};

use super::dispatch::WireDispatchCtx;
use super::thin_client::attach_thin_client_session;
use super::thin_client::{ThinSessionsState, retry_thin_client_keyframes};
use crate::SyncServerError;
use crate::broker::{RoomBroker, RoomBrokerBridgeGuard};
use crate::host_session::UiHostAppFactory;
use crate::host_session::{DEFAULT_UI_HOST_CHANNEL_CAP, UiHostControl, UiHostPool};
use crate::registry::{
    RoomRegistry, SyncPresenceTickScratch, WireOutboundHookGuard, current_epoch_ms,
};
use crate::ws_policy::UpgradePrincipal;

/// Default presence broadcast tick interval (`33 ms` ≈ 30 Hz).
pub const DEFAULT_PRESENCE_TICK_MS: u64 = 33;

/// Metadata supplied to thin-client selectors when a wire peer completes its handshake.
#[derive(Debug, Clone)]
pub struct PeerConnectInfo {
    /// Server-assigned wire session identifier.
    pub session_id: u32,
    /// Active network transport (`Quic`, `WebTransport`, or `WebSocket`).
    pub transport: NvWireTransportKind,
    /// Bearer token supplied during the `NvWireHello` handshake.
    pub bearer_token: String,
    /// Client capability bitmask advertised in `NvWireHello`.
    pub client_capabilities: u32,
    /// Optional principal context attached by [`crate::SyncWsUpgradePolicy`].
    pub upgrade_context: Option<Arc<dyn Any + Send + Sync>>,
}

impl PeerConnectInfo {
    /// The user [`crate::SyncWsUpgradePolicy`] found during the upgrade of a WebSocket or
    /// WebTransport connection. `None` over plain QUIC, where only [`Self::bearer_token`] is there.
    #[expect(
        clippy::disallowed_methods,
        reason = "one-time per-connection type-erased WebSocket upgrade principal boundary"
    )]
    pub fn user<U: 'static>(&self) -> Option<&U> {
        let context = self.upgrade_context.as_ref()?;
        Some(&context.downcast_ref::<UpgradePrincipal<U>>()?.principal)
    }
}

/// Says which person is behind a connection that passed the handshake, from its verified user or
/// token. `None` means [`Person::anonymous`]; the room policy decides whether that is enough.
pub type PersonResolver = Arc<dyn Fn(&PeerConnectInfo) -> Option<Person> + Send + Sync>;

/// Optional callback deciding whether a newly connected wire peer should receive a live server-side
/// `nativeview-view` `NvWireProjection` thin-client UI session.
pub type ThinClientSelector =
    Arc<dyn Fn(&PeerConnectInfo) -> Option<(RoomId, UiHostAppFactory)> + Send + Sync>;

/// Configuration for [`SyncWireServer`].
#[derive(Clone)]
pub struct SyncWireServerConfig {
    /// Interval between multi-room presence broadcast ticks (`>= 10 ms`).
    pub presence_tick_interval: Duration,
    /// Pre-allocated peer capacity for [`SyncPresenceTickScratch`].
    pub presence_scratch_peers: usize,
    /// Bounded output queue depth per thin-client `UiHostSession`.
    pub ui_session_output_cap: usize,
    /// Says who is behind a connection. Without it everyone is [`Person::anonymous`].
    pub person_resolver: Option<PersonResolver>,
    /// Optional selector spawning server-side `NV02` thin-client sessions on peer connect.
    pub thin_client_selector: Option<ThinClientSelector>,
    /// Optional horizontal multi-node [`RoomBroker`] attached automatically by [`SyncWireServer::attach`].
    pub broker: Option<Arc<dyn RoomBroker>>,
    /// Optional explicit non-zero broker node ID paired with [`Self::broker`].
    pub broker_node_id: Option<u64>,
}

impl Default for SyncWireServerConfig {
    fn default() -> Self {
        Self {
            presence_tick_interval: Duration::from_millis(DEFAULT_PRESENCE_TICK_MS),
            presence_scratch_peers: 256,
            ui_session_output_cap: DEFAULT_UI_HOST_CHANNEL_CAP,
            person_resolver: None,
            thin_client_selector: None,
            broker: None,
            broker_node_id: None,
        }
    }
}

impl core::fmt::Debug for SyncWireServerConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut s = f.debug_struct("SyncWireServerConfig");
        s.field("presence_tick_interval", &self.presence_tick_interval)
            .field("presence_scratch_peers", &self.presence_scratch_peers)
            .field("ui_session_output_cap", &self.ui_session_output_cap);
        s.field("has_person_resolver", &self.person_resolver.is_some());
        s.field(
            "has_view_thin_client_selector",
            &self.thin_client_selector.is_some(),
        )
        .field("has_broker", &self.broker.is_some())
        .field("broker_node_id", &self.broker_node_id);
        s.finish()
    }
}

impl SyncWireServerConfig {
    /// Sets the presence broadcast tick interval (clamped to `>= 10 ms`).
    pub fn with_presence_tick_interval(mut self, interval: Duration) -> Self {
        self.presence_tick_interval = interval.max(Duration::from_millis(10));
        self
    }

    /// Sets who says which person is behind a connection, whatever its transport. Rooms take the
    /// author of every edit and the name of everyone present from there, never from the client.
    pub fn with_person_resolver(mut self, resolver: PersonResolver) -> Self {
        self.person_resolver = Some(resolver);
        self
    }

    /// Configures a [`ThinClientSelector`] to attach `NV02` UI host sessions on peer connect.
    pub fn with_thin_client_selector(mut self, selector: ThinClientSelector) -> Self {
        self.thin_client_selector = Some(selector);
        self
    }

    /// Configures a horizontal multi-node [`RoomBroker`] attached automatically on server start.
    pub fn with_broker(mut self, broker: Arc<dyn RoomBroker>) -> Self {
        self.broker = Some(broker);
        self
    }

    /// Sets an explicit non-zero node ID for [`Self::broker`] self-echo suppression.
    pub fn with_broker_node_id(mut self, node_id: u64) -> Self {
        self.broker_node_id = Some(node_id);
        self
    }

    fn select_thin_client(&self, info: &PeerConnectInfo) -> Option<(RoomId, UiHostAppFactory)> {
        self.thin_client_selector.as_ref().and_then(|sel| sel(info))
    }

    fn has_any_thin_selector(&self) -> bool {
        self.thin_client_selector.is_some()
    }
}

/// Live server binding an [`NvWireServer`], a multi-room [`RoomRegistry`], and an optional
/// [`UiHostPool`] for thin `NV02` clients.
pub struct SyncWireServer<P: RoomPolicy + Send + 'static = AllowAllPolicy> {
    ctx: WireDispatchCtx<P>,
    ui_pool: Option<UiHostPool>,
    shutdown_tx: watch::Sender<bool>,
    _broker_guard: Option<RoomBrokerBridgeGuard>,
    _wire_hook_guard: WireOutboundHookGuard,
}

impl<P: RoomPolicy + Send + 'static> SyncWireServer<P> {
    /// Attaches to `wire`'s unified `take_server_events()` lane and spawns the event/tick driver
    /// on `wire.runtime_handle()`.
    pub fn attach(
        wire: Arc<NvWireServer>,
        registry: RoomRegistry<P>,
        ui_pool: Option<UiHostPool>,
        config: SyncWireServerConfig,
    ) -> Result<Self, SyncServerError> {
        if config.broker.is_some() && config.broker_node_id == Some(0) {
            return Err(SyncServerError::InvalidConfig(
                "room broker node_id must be non-zero",
            ));
        }
        let events_rx = wire
            .take_server_events()
            .ok_or(SyncServerError::LaneAlreadyTaken("server_events"))?;
        let ctx = WireDispatchCtx::new(Arc::clone(&wire), registry);
        let hook_ctx = ctx.clone();
        let wire_hook_guard = ctx
            .registry
            .install_wire_outbound_hook(Arc::new(move |out| {
                hook_ctx.flush_outbound(out);
            }));
        let broker_guard = match (&config.broker, config.broker_node_id) {
            (Some(broker), Some(node_id)) => Some(
                ctx.registry
                    .attach_broker_with_node_id(node_id, Arc::clone(broker))?,
            ),
            (Some(broker), None) => Some(ctx.registry.attach_broker(Arc::clone(broker))),
            (None, _) => None,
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
            _broker_guard: broker_guard,
            _wire_hook_guard: wire_hook_guard,
        })
    }

    /// Attaches a horizontal multi-node [`RoomBroker`] to this server's [`RoomRegistry`] with an
    /// auto-assigned non-zero node ID. Dropping the returned [`RoomBrokerBridgeGuard`] detaches it.
    pub fn attach_broker(&self, broker: Arc<dyn RoomBroker>) -> RoomBrokerBridgeGuard {
        self.ctx.registry.attach_broker(broker)
    }

    /// Attaches a horizontal multi-node [`RoomBroker`] using an explicit non-zero `node_id`.
    pub fn attach_broker_with_node_id(
        &self,
        node_id: u64,
        broker: Arc<dyn RoomBroker>,
    ) -> Result<RoomBrokerBridgeGuard, SyncServerError> {
        self.ctx
            .registry
            .attach_broker_with_node_id(node_id, broker)
    }

    /// Returns a shared handle to the underlying [`NvWireServer`].
    #[inline]
    pub fn wire(&self) -> &Arc<NvWireServer> {
        &self.ctx.wire
    }

    /// Returns a reference to the multi-room [`RoomRegistry`].
    #[inline]
    pub fn registry(&self) -> &RoomRegistry<P> {
        &self.ctx.registry
    }

    /// Returns the optional [`UiHostPool`] used for thin-client sessions.
    #[inline]
    pub fn ui_pool(&self) -> Option<&UiHostPool> {
        self.ui_pool.as_ref()
    }

    /// Mutates `room_id`'s authoritative `SyncDoc` (e.g. from an HTTP `POST` `FormRoute` action),
    /// wakes all `HtmlDsdProjection` / `NvWireProjection` UI sessions, and immediately flushes
    /// the resulting CRDT delta to all connected QUIC / WebTransport / WSS CRDT peers.
    pub fn mutate_room_doc(
        &self,
        room_id: RoomId,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
    ) -> Result<usize, SyncServerError> {
        let mut outbound = Vec::new();
        let count = self
            .ctx
            .registry
            .mutate_room_doc(room_id, f, &mut outbound)?;
        if !outbound.is_empty() {
            self.ctx.flush_outbound(&mut outbound);
        }
        Ok(count)
    }

    /// Applies authenticated user mutations (e.g. from a no-JS HTTP `POST` `FormRoute` action)
    /// under `person`'s identity, enforcing [`RoomPolicy`] admission and record judgment,
    /// announcing `People`, waking UI sessions, and flushing accepted deltas to connected peers.
    pub fn mutate_room_doc_as(
        &self,
        room_id: RoomId,
        person: &Person,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
    ) -> Result<usize, SyncServerError> {
        let mut outbound = Vec::new();
        let count = self.ctx.registry.mutate_room_doc_as(
            room_id,
            person,
            current_epoch_ms(),
            f,
            &mut outbound,
        )?;
        if !outbound.is_empty() {
            self.ctx.flush_outbound(&mut outbound);
        }
        Ok(count)
    }

    /// Permanently retires a departed `peer` in `room_id` and flushes outbound packets.
    pub fn retire_room_peer(&self, room_id: RoomId, peer: PeerId) -> Result<usize, SyncServerError> {
        let mut outbound = Vec::new();
        let closed = self.ctx.registry.retire_room_peer(room_id, peer, current_epoch_ms(), &mut outbound)?;
        if !outbound.is_empty() {
            self.ctx.flush_outbound(&mut outbound);
        }
        Ok(closed)
    }

    /// Compacts causally stable tombstones and delete logs inside `room_id`.
    pub fn compact_room(&self, room_id: RoomId, undo_safe_frontier: &VersionVector) -> Result<DocCompactionStats, SyncServerError> {
        self.ctx.registry.compact_room(room_id, undo_safe_frontier)
    }

    /// Asks the room policy again what people may do, after rights have changed, and tells them.
    /// See [`RoomRegistry::recheck_access`]. When this returns, nothing that was still queued here
    /// goes to anyone who lost access.
    pub fn recheck_access(&self, person: Option<&PersonId>, room: Option<RoomId>) -> usize {
        let mut outbound = Vec::new();
        let now_ms = current_epoch_ms();
        let gone = self
            .ctx
            .registry
            .recheck_access(person, room, now_ms, &mut outbound);
        self.ctx.flush_outbound(&mut outbound);
        gone
    }

    /// Notes that a saved room is stored, and tells the authors that their work is safe. See
    /// [`RoomRegistry::save_room`].
    pub fn confirm_saved(&self, room_id: RoomId, mark: &SaveMark) {
        let mut outbound = Vec::new();
        self.ctx
            .registry
            .confirm_saved(room_id, mark, &mut outbound);
        self.ctx.flush_outbound(&mut outbound);
    }

    /// Shows a new name or picture of a person to everyone. See [`RoomRegistry::describe_person`].
    pub fn describe_person(&self, person: &Person) {
        let mut outbound = Vec::new();
        self.ctx
            .registry
            .describe_person(person, current_epoch_ms(), &mut outbound);
        self.ctx.flush_outbound(&mut outbound);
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
                        {
                            if let Some((room_id, factory)) = config.select_thin_client(&info) {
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
    use super::super::thin_client::ThinSessionEntry;
    use super::*;
    use nativeview_wire::{NvWireClient, NvWireClientConfig, NvWireServerConfig};
    use std::sync::atomic::AtomicBool;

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
