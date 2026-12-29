//! Live multi-room wire server ([`SyncWireServer`]) wiring [`NvWireServer`] + [`RoomRegistry`] +
//! [`UiHostPool`] for CRDT peers, thin `NV02` native clients, 20–30 Hz zero-alloc presence ticks,
//! abrupt disconnect eviction, and O(1)-memory backpressure recovery.

mod driver;

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use nativeview_crdt::{CrdtRecord, PeerId, VersionVector};
use nativeview_sync::{
    AllowAllPolicy, DocCompactionStats, OutboundPacket, Person, PersonId, RoomId, RoomPolicy,
    SaveMark, SessionId, SyncDoc, SyncError,
};
use nativeview_wire::{NvWireServer, NvWireTransportKind};
use tokio::sync::watch;

use super::dispatch::WireDispatchCtx;
use crate::SyncServerError;
use crate::broker::{RoomBroker, RoomBrokerBridgeGuard};
use crate::host_session::{DEFAULT_UI_HOST_CHANNEL_CAP, UiHostAppFactory, UiHostPool};
use crate::registry::{RoomRegistry, WireOutboundHookGuard, current_epoch_ms};
use crate::ws_policy::UpgradePrincipal;
use driver::run_sync_wire_loop;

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
    /// Pre-allocated peer capacity for [`crate::SyncPresenceTickScratch`].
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

    pub(super) fn select_thin_client(
        &self,
        info: &PeerConnectInfo,
    ) -> Option<(RoomId, UiHostAppFactory)> {
        self.thin_client_selector.as_ref().and_then(|sel| sel(info))
    }

    pub(super) fn has_any_thin_selector(&self) -> bool {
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
        let closed = self.ctx.registry.retire_room_peer(
            room_id,
            peer,
            current_epoch_ms(),
            &mut outbound,
        )?;
        if !outbound.is_empty() {
            self.ctx.flush_outbound(&mut outbound);
        }
        Ok(closed)
    }

    /// Compacts causally stable tombstones and delete logs inside `room_id`.
    pub fn compact_room(
        &self,
        room_id: RoomId,
        undo_safe_frontier: &VersionVector,
    ) -> Result<DocCompactionStats, SyncServerError> {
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
