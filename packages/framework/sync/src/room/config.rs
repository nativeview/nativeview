//! Room configuration, authorization/validation policy trait, outbound packet routing channels,
//! and per-peer lane-separated bounded outboxes.

use std::collections::VecDeque;

use bytes::Bytes;
use nativeview_crdt::{CrdtRecord, MAX_WIRE_BYTES, PeerId};

use crate::doc::{DEFAULT_MAX_OUT_OF_ORDER_GAPS_PER_PEER, DEFAULT_MAX_SYNC_SLOTS, SyncDoc};
use crate::handles::{RoomId, SessionId};
use crate::people::{People, Person};
use crate::presence::{DEFAULT_MAX_PRESENCE_PEERS, DEFAULT_PRESENCE_TTL_MS};
use crate::wire::{AuthorityMode, MAX_PRESENCE_PAYLOAD_BYTES, PeerRole, SyncRejectReason};

/// Default HLC future clock drift tolerance (`60_000 ms` = 60 seconds).
pub const DEFAULT_MAX_CLOCK_DRIFT_MS: u64 = 60_000;

/// Default bounded reliable delta outbound queue depth per connected peer.
pub const DEFAULT_PER_PEER_OUTBOX_CAP: usize = 256;

/// Hard cap on the dedicated reliable control lane per connected peer (`JoinAck`, `PeerLeft`,
/// `SyncReject`, authoritative overrides, initial `BatchSnapshot` — never evicted by delta floods).
pub const MAX_PER_PEER_CONTROL_QUEUE: usize = 256;

/// Hard cap on queued rejections for unjoined sessions (bounded FIFO ring preventing DoS OOM).
pub const MAX_UNJOINED_OUTBOX: usize = 256;

/// Hard bounded presence datagram queue per peer (retains multi-datagram chunks of one tick
/// while evicting stale older ticks on slow transports).
pub const MAX_PER_PEER_PRESENCE_QUEUE: usize = 16;

/// Lowest `PeerId` reserved for server and server-side UI host sessions
/// (`0xFFFF_FFFF_0000_0000..=u64::MAX`). Client `JoinRoom` frames claiming any ID in this range
/// are rejected as `SyncRejectReason::Unauthorized`.
///
/// The reserved range is partitioned into two strictly disjoint sub-ranges:
/// - `RESERVED_SERVER_PEER_MIN..RESERVED_SERVER_NODE_PEER_MIN`: per-registry CSPRNG-prefixed
///   server-side UI host sessions (`UiRoomSubscription::host_peer`).
/// - `RESERVED_SERVER_NODE_PEER_MIN..=u64::MAX`: per-node authoritative `RoomConfig::server_peer_id`
///   values (default `u64::MAX`).
pub const RESERVED_SERVER_PEER_MIN: u64 = 0xFFFF_FFFF_0000_0000;

/// Lowest `PeerId` reserved specifically for node-level authoritative [`RoomConfig::server_peer_id`]
/// identities (`0xFFFF_FFFF_FFFF_0000..=u64::MAX`, 65,536 distinct node IDs strictly disjoint from
/// server-side UI host session IDs below this threshold).
pub const RESERVED_SERVER_NODE_PEER_MIN: u64 = 0xFFFF_FFFF_FFFF_0000;

/// Returns `true` iff `peer_id` falls inside the server/UI-host reserved peer-ID range.
#[inline]
pub const fn is_reserved_server_peer(peer_id: PeerId) -> bool {
    peer_id.as_u64() >= RESERVED_SERVER_PEER_MIN
}

/// Who keeps a room when the server stops, and so when a room may tell an author that something is
/// safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoomStorage {
    /// Nobody. The room is gone when the server stops, and confirms at once whatever it judged.
    /// Clients that stay open bring back what they wrote themselves, nothing more.
    #[default]
    None,
    /// The app. **The room confirms only what the app has stored:** take the bytes from
    /// [`super::Room::save`], write them so that they survive a crash, then call
    /// [`super::Room::confirm_saved`]. Until then authors see their work as pending
    /// ([`crate::SyncClient::pending_ack_count`]) and send it again after a restart. Others get it
    /// right away in any case.
    App,
}

/// Configuration for a sans-I/O [`super::Room`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomConfig {
    /// Unique 64-bit room identifier.
    pub room_id: RoomId,
    /// Reserved [`PeerId`] attributed to server-originated mutations and overrides.
    pub server_peer_id: PeerId,
    /// Write-authority mode negotiated with clients in `JoinAck`.
    pub authority_mode: AuthorityMode,
    /// Maximum simultaneous peers admitted to the room and its presence table.
    pub max_peers: usize,
    /// Maximum CRDT slots allocated in the room's [`crate::SyncDoc`].
    pub max_slots: usize,
    /// Maximum buffered out-of-order sequence gaps tracked per peer.
    pub max_out_of_order_gaps: usize,
    /// Target presence broadcast frequency in Hz (`1..=60`).
    pub presence_hz: u8,
    /// Maximum per-peer custom presence metadata length in bytes (`<= 256`).
    pub max_presence_bytes: u16,
    /// Presence entry expiration TTL in milliseconds.
    pub presence_ttl_ms: u64,
    /// Maximum tolerated HLC physical timestamp drift ahead of server time (ms).
    pub max_clock_drift_ms: u64,
    /// Maximum accepted `SyncDelta` payload size in bytes.
    pub max_delta_bytes: usize,
    /// Bounded reliable delta outbox queue depth per connected peer.
    pub per_peer_outbox_cap: usize,
    /// Who keeps the room when the server stops.
    pub storage: RoomStorage,
}

impl RoomConfig {
    /// Creates a [`RoomConfig`] for `room_id` with safe default resource bounds.
    #[inline]
    pub const fn new(room_id: RoomId) -> Self {
        Self {
            room_id,
            server_peer_id: PeerId::new(u64::MAX),
            authority_mode: AuthorityMode::CrdtPeer,
            max_peers: DEFAULT_MAX_PRESENCE_PEERS,
            max_slots: DEFAULT_MAX_SYNC_SLOTS,
            max_out_of_order_gaps: DEFAULT_MAX_OUT_OF_ORDER_GAPS_PER_PEER,
            presence_hz: 30,
            max_presence_bytes: MAX_PRESENCE_PAYLOAD_BYTES as u16,
            presence_ttl_ms: DEFAULT_PRESENCE_TTL_MS,
            max_clock_drift_ms: DEFAULT_MAX_CLOCK_DRIFT_MS,
            max_delta_bytes: MAX_WIRE_BYTES,
            per_peer_outbox_cap: DEFAULT_PER_PEER_OUTBOX_CAP,
            storage: RoomStorage::None,
        }
    }

    /// Sets who keeps the room when the server stops.
    #[inline]
    pub const fn with_storage(mut self, storage: RoomStorage) -> Self {
        self.storage = storage;
        self
    }

    /// Sets the room's [`AuthorityMode`] (`CrdtPeer` or `ServerValidated`).
    #[inline]
    pub const fn with_authority_mode(mut self, mode: AuthorityMode) -> Self {
        self.authority_mode = mode;
        self
    }

    /// Sets the reserved server [`PeerId`] attributed to server-originated mutations on this node.
    ///
    /// Multi-node deployments sharing a room broker should assign each node a distinct reserved
    /// `server_peer_id` inside `RESERVED_SERVER_NODE_PEER_MIN..=u64::MAX` so concurrent server-side
    /// CRDT mutations produce globally unique `OpId`s strictly disjoint from UI host sessions.
    #[inline]
    pub const fn with_server_peer_id(mut self, server_peer_id: PeerId) -> Self {
        self.server_peer_id = server_peer_id;
        self
    }

    /// Sets the maximum peer capacity (clamped to `1..=HARD_MAX_PRESENCE_PEERS`).
    #[inline]
    pub const fn with_max_peers(mut self, max_peers: usize) -> Self {
        self.max_peers = max_peers;
        self
    }

    /// Sets the bounded per-peer reliable delta outbox queue depth.
    #[inline]
    pub const fn with_outbox_cap(mut self, cap: usize) -> Self {
        self.per_peer_outbox_cap = cap;
        self
    }

    /// Sets the presence entry expiration TTL in milliseconds.
    #[inline]
    pub const fn with_presence_ttl_ms(mut self, ttl_ms: u64) -> Self {
        self.presence_ttl_ms = ttl_ms;
        self
    }

    /// Sets the HLC future clock-drift tolerance in milliseconds.
    #[inline]
    pub const fn with_max_clock_drift_ms(mut self, drift_ms: u64) -> Self {
        self.max_clock_drift_ms = drift_ms;
        self
    }

    /// Sets the maximum CRDT slot count for the room's [`crate::SyncDoc`].
    #[inline]
    pub const fn with_max_slots(mut self, max_slots: usize) -> Self {
        self.max_slots = max_slots;
        self
    }

    /// Sets the maximum buffered out-of-order sequence gaps per peer.
    #[inline]
    pub const fn with_max_out_of_order_gaps(mut self, max_gaps: usize) -> Self {
        self.max_out_of_order_gaps = max_gaps;
        self
    }

    /// Sets the maximum custom presence metadata payload length in bytes (`<= 256`).
    #[inline]
    pub const fn with_max_presence_bytes(mut self, max_bytes: u16) -> Self {
        self.max_presence_bytes = max_bytes;
        self
    }
}

/// Who takes part in a [`super::Room`], as the room established it. Nothing in here can be set by
/// the client, except which free `peer_id` and which role it asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerPrincipal {
    /// Transport session. `None` for a session the server hosts itself.
    pub session_id: Option<SessionId>,
    /// Peer, and author of everything this session writes.
    pub peer_id: PeerId,
    /// What the room lets it do.
    pub role: PeerRole,
    /// What it asked for.
    pub requested: PeerRole,
    /// Who the server found behind the connection.
    pub person: Person,
}

/// Decides who may take part in a room and what they may write.
pub trait RoomPolicy {
    /// Decides what a person may do in the room, or why nothing at all.
    ///
    /// Asked when a peer joins, and again whenever the server has access checked anew
    /// ([`super::Room::recheck_access`]). So it has to look up the current rights and must not
    /// remember earlier answers. `person` can be [`Person::anonymous`].
    fn authorize(
        &self,
        _room_id: RoomId,
        _person: &Person,
        _peer_id: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        Ok(requested)
    }

    /// Decides about one record before it reaches the document. Records of a
    /// [`PeerRole::ReadOnly`] peer are refused without asking.
    ///
    /// `doc` is the document before it. Ask it what a record does instead of matching kinds of
    /// records: text can disappear through a delete and through a statement about one
    /// ([`SyncDoc::hides_text`]), and new text can arrive in more than an insert
    /// ([`TextOp::added_text`]).
    ///
    /// Who may switch what others did, by undoing, restoring, choosing, or accepting, is up to this
    /// rule. A statement names the operations, and their peers are their authors
    /// ([`SyncDoc::statement`], [`SyncDoc::concerns_others`]). One person has many peers, so ask
    /// `people` who that is ([`People::is_same_person`]).
    ///
    /// [`TextOp::added_text`]: nativeview_crdt::text::TextOp::added_text
    fn validate_record(
        &self,
        _principal: &PeerPrincipal,
        _doc: &SyncDoc,
        _record: &CrdtRecord,
        _people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        Ok(())
    }

    /// Decides about what a user did in one go: one record, or several that count together or not at
    /// all ([`crate::SyncClient::unit`]). `doc` is the document before it. A refusal takes back all
    /// of it.
    ///
    /// By default every record is judged by itself, and one refusal refuses all. Implement this
    /// for a rule about how records belong together, for example that whoever takes a card out of
    /// one list has to put it into another.
    fn validate_unit(
        &self,
        principal: &PeerPrincipal,
        doc: &SyncDoc,
        records: &[CrdtRecord],
        people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        records
            .iter()
            .try_for_each(|record| self.validate_record(principal, doc, record, people))
    }

    /// Decides about a record that `principal` offers in the name of someone else, after the server
    /// went on from an older copy and lost it.
    ///
    /// The room cannot tell whether the named author really wrote it. Whoever may offer can put
    /// words into the mouth of others, so by default nobody may.
    fn accept_offer(
        &self,
        _principal: &PeerPrincipal,
        _record: &CrdtRecord,
        _people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        Err((
            SyncRejectReason::Unauthorized,
            "only the author can bring this back",
        ))
    }
}

/// Default [`RoomPolicy`]: everyone gets the role they ask for.
#[derive(Debug, Default, Clone, Copy)]
pub struct AllowAllPolicy;

impl RoomPolicy for AllowAllPolicy {}

/// Transport delivery class for outbound room packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundChannel {
    /// Reliable `NvWireChannel::StateSync` payload (`SyncFrame`).
    ReliableSync,
    /// Reliable `NvWireChannel::Presence` payload (`BatchSnapshot`, `PeerLeft`).
    ReliablePresence,
    /// Ephemeral RFC 9221 datagram `NvWireChannel::Presence` payload (`Update`).
    PresenceDatagram,
}

/// Ref-counted encoded packet queued for delivery to a peer session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundPacket {
    /// Transport delivery lane (`ReliableSync`, `ReliablePresence`, or `PresenceDatagram`).
    pub channel: OutboundChannel,
    /// Pre-encoded ref-counted payload bytes for zero-copy multi-peer fan-out.
    pub payload: Bytes,
}

pub(crate) struct PeerSession {
    pub(crate) principal: PeerPrincipal,
    pub(crate) control_outbox: VecDeque<OutboundPacket>,
    pub(crate) delta_outbox: VecDeque<Bytes>,
    pub(crate) presence_outbox: VecDeque<Bytes>,
    pub(crate) latest_ack_seq: Option<u64>,
    pub(crate) needs_digest: bool,
    pub(crate) dropped_deltas: u64,
    /// Revision of the room's people this peer was told about.
    pub(crate) people_sent: u64,
    /// The peer has to be told its role.
    pub(crate) role_changed: bool,
}

impl PeerSession {
    pub(crate) fn new(principal: PeerPrincipal, outbox_cap: usize) -> Self {
        Self {
            principal,
            control_outbox: VecDeque::with_capacity(8),
            delta_outbox: VecDeque::with_capacity(outbox_cap.min(64)),
            presence_outbox: VecDeque::with_capacity(4),
            latest_ack_seq: None,
            needs_digest: false,
            dropped_deltas: 0,
            people_sent: 0,
            role_changed: false,
        }
    }

    pub(crate) fn push_reliable_delta(&mut self, payload: Bytes, cap: usize) {
        if self.delta_outbox.len() >= cap {
            self.needs_digest = true;
            self.dropped_deltas = self.dropped_deltas.saturating_add(1);
            return;
        }
        self.delta_outbox.push_back(payload);
    }

    pub(crate) fn push_reliable_control(&mut self, channel: OutboundChannel, payload: Bytes) {
        if self.control_outbox.len() >= MAX_PER_PEER_CONTROL_QUEUE {
            let _ = self.control_outbox.pop_front();
            self.needs_digest = true;
        }
        self.control_outbox
            .push_back(OutboundPacket { channel, payload });
    }

    #[inline]
    pub(crate) fn note_ack(&mut self, acked_seq: u64) {
        if acked_seq > 0 {
            self.latest_ack_seq = Some(self.latest_ack_seq.map_or(acked_seq, |c| c.max(acked_seq)));
        }
    }

    pub(crate) fn push_presence_datagram(&mut self, payload: Bytes) {
        if self.presence_outbox.len() >= MAX_PER_PEER_PRESENCE_QUEUE {
            let _ = self.presence_outbox.pop_front();
        }
        self.presence_outbox.push_back(payload);
    }
}
