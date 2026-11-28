//! Sans-I/O authoritative `Room` state machine: one CRDT [`SyncDoc`] + one hard-bounded
//! [`PresenceTable`], pluggable [`RoomPolicy`], peer-identity & HLC-drift enforcement,
//! [`AuthorityMode::ServerValidated`] monotone compensating CRDT records, bounded per-peer
//! outbound queues with `SyncDigest` anti-entropy recovery, and reliable `PeerLeft` cleanup.

mod handlers;
mod security;

use std::collections::{HashMap, VecDeque};

use bytes::Bytes;
use nve_interop::crdt::{CrdtRecord, MAX_WIRE_BYTES, NveCrdtDelta, OpId, PeerId, VersionVector};

use crate::doc::SyncDoc;
use crate::error::SyncError;
use crate::handles::{IdentityBuildHasher, RoomId, SessionId};
use crate::presence::{
    PresenceIngestOutcome, PresenceTable, PresenceTickScratch, DEFAULT_MAX_PRESENCE_PEERS,
    DEFAULT_PRESENCE_TTL_MS, HARD_MAX_PRESENCE_PEERS,
};
use crate::wire::{
    AuthorityMode, PeerRole, PresenceFrameView, SyncBody, SyncFrame, SyncRejectReason,
    MAX_PRESENCE_PAYLOAD_BYTES,
};

/// Default HLC future clock drift tolerance (`60_000 ms` = 60 seconds).
pub const DEFAULT_MAX_CLOCK_DRIFT_MS: u64 = 60_000;

/// Default bounded reliable outbound queue depth per connected peer.
pub const DEFAULT_PER_PEER_OUTBOX_CAP: usize = 256;

/// Hard bounded presence datagram queue per peer (retains multi-datagram chunks of one tick
/// while evicting stale older ticks on slow transports).
pub const MAX_PER_PEER_PRESENCE_QUEUE: usize = 16;

/// Configuration for a sans-I/O [`Room`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomConfig {
    pub room_id: RoomId,
    pub server_peer_id: PeerId,
    pub authority_mode: AuthorityMode,
    pub max_peers: usize,
    pub presence_hz: u8,
    pub max_presence_bytes: u16,
    pub presence_ttl_ms: u64,
    pub max_clock_drift_ms: u64,
    pub max_delta_bytes: usize,
    pub per_peer_outbox_cap: usize,
}

impl RoomConfig {
    #[inline]
    pub const fn new(room_id: RoomId) -> Self {
        Self {
            room_id,
            server_peer_id: PeerId::new(u64::MAX),
            authority_mode: AuthorityMode::CrdtPeer,
            max_peers: DEFAULT_MAX_PRESENCE_PEERS,
            presence_hz: 30,
            max_presence_bytes: MAX_PRESENCE_PAYLOAD_BYTES as u16,
            presence_ttl_ms: DEFAULT_PRESENCE_TTL_MS,
            max_clock_drift_ms: DEFAULT_MAX_CLOCK_DRIFT_MS,
            max_delta_bytes: MAX_WIRE_BYTES,
            per_peer_outbox_cap: DEFAULT_PER_PEER_OUTBOX_CAP,
        }
    }

    #[inline]
    pub const fn with_authority_mode(mut self, mode: AuthorityMode) -> Self {
        self.authority_mode = mode;
        self
    }

    #[inline]
    pub const fn with_max_peers(mut self, max_peers: usize) -> Self {
        self.max_peers = max_peers;
        self
    }

    #[inline]
    pub const fn with_outbox_cap(mut self, cap: usize) -> Self {
        self.per_peer_outbox_cap = cap;
        self
    }

    #[inline]
    pub const fn with_presence_ttl_ms(mut self, ttl_ms: u64) -> Self {
        self.presence_ttl_ms = ttl_ms;
        self
    }

    #[inline]
    pub const fn with_max_clock_drift_ms(mut self, drift_ms: u64) -> Self {
        self.max_clock_drift_ms = drift_ms;
        self
    }
}

/// Authenticated peer metadata bound to a live [`SessionId`] inside a [`Room`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerPrincipal {
    pub session_id: SessionId,
    pub peer_id: PeerId,
    pub role: PeerRole,
    pub token: String,
}

/// Pluggable room authorization and record validation policy.
pub trait RoomPolicy {
    /// Authorizes a joining peer before admitting it into the room.
    fn authorize_join(
        &self,
        _room_id: RoomId,
        _peer_id: PeerId,
        _role: PeerRole,
        _token: &str,
    ) -> Result<(), SyncRejectReason> {
        Ok(())
    }

    /// Validates an incoming CRDT record before merging into `Room::doc`.
    ///
    /// Default policy denies all state mutations from [`PeerRole::ReadOnly`] sessions.
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        _record: &CrdtRecord,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if principal.role == PeerRole::ReadOnly {
            return Err((SyncRejectReason::Unauthorized, "read-only peer cannot mutate room"));
        }
        Ok(())
    }
}

/// Default [`RoomPolicy`] allowing joins and enforcing [`PeerRole::ReadOnly`] write restrictions.
#[derive(Debug, Default, Clone, Copy)]
pub struct AllowAllPolicy;

impl RoomPolicy for AllowAllPolicy {}

/// Transport delivery class for outbound room packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundChannel {
    /// Reliable `NveWireChannel::StateSync` payload (`SyncFrame`).
    ReliableSync,
    /// Reliable `NveWireChannel::Presence` payload (`BatchSnapshot`, `PeerLeft`).
    ReliablePresence,
    /// Ephemeral RFC 9221 datagram `NveWireChannel::Presence` payload (`Update`).
    PresenceDatagram,
}

/// Ref-counted encoded packet queued for delivery to a peer session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundPacket {
    pub channel: OutboundChannel,
    pub payload: Bytes,
}

pub(crate) struct PeerSession {
    pub(crate) principal: PeerPrincipal,
    pub(crate) known_vv: VersionVector,
    pub(crate) reliable_outbox: VecDeque<OutboundPacket>,
    pub(crate) presence_outbox: VecDeque<Bytes>,
    pub(crate) needs_digest: bool,
    pub(crate) dropped_deltas: u64,
}

impl PeerSession {
    pub(crate) fn new(principal: PeerPrincipal, outbox_cap: usize) -> Self {
        Self {
            principal,
            known_vv: VersionVector::new(),
            reliable_outbox: VecDeque::with_capacity(outbox_cap.min(64)),
            presence_outbox: VecDeque::with_capacity(4),
            needs_digest: false,
            dropped_deltas: 0,
        }
    }

    pub(crate) fn push_reliable_delta(&mut self, payload: Bytes, cap: usize) {
        if self.reliable_outbox.len() >= cap {
            self.needs_digest = true;
            self.dropped_deltas = self.dropped_deltas.saturating_add(1);
            return;
        }
        self.reliable_outbox.push_back(OutboundPacket {
            channel: OutboundChannel::ReliableSync,
            payload,
        });
    }

    pub(crate) fn push_reliable_control(
        &mut self,
        channel: OutboundChannel,
        payload: Bytes,
        cap: usize,
    ) {
        if self.reliable_outbox.len() >= cap {
            let _ = self.reliable_outbox.pop_front();
            self.needs_digest = true;
            self.dropped_deltas = self.dropped_deltas.saturating_add(1);
        }
        if cap > 0 {
            self.reliable_outbox
                .push_back(OutboundPacket { channel, payload });
        }
    }

    pub(crate) fn push_presence_datagram(&mut self, payload: Bytes) {
        if self.presence_outbox.len() >= MAX_PER_PEER_PRESENCE_QUEUE {
            let _ = self.presence_outbox.pop_front();
        }
        self.presence_outbox.push_back(payload);
    }
}

/// Sans-I/O room engine coordinating CRDT state synchronization and bounded presence across peers.
pub struct Room<P: RoomPolicy = AllowAllPolicy> {
    pub(crate) config: RoomConfig,
    pub(crate) policy: P,
    pub(crate) doc: SyncDoc,
    pub(crate) presence: PresenceTable,
    pub(crate) peers: HashMap<SessionId, PeerSession, IdentityBuildHasher>,
    pub(crate) peer_id_to_session: HashMap<PeerId, SessionId, IdentityBuildHasher>,
    pub(crate) unjoined_outbox: Vec<(SessionId, OutboundPacket)>,
    pub(crate) room_epoch: u32,
}

impl Room<AllowAllPolicy> {
    pub fn new(config: RoomConfig) -> Self {
        Self::with_policy(config, AllowAllPolicy)
    }
}

impl<P: RoomPolicy> Room<P> {
    /// Creates a new sans-I/O `Room` with a custom [`RoomPolicy`].
    pub fn with_policy(mut config: RoomConfig, policy: P) -> Self {
        config.max_peers = config.max_peers.clamp(1, HARD_MAX_PRESENCE_PEERS);
        config.presence_hz = config.presence_hz.clamp(1, 60);
        config.max_presence_bytes = config
            .max_presence_bytes
            .min(MAX_PRESENCE_PAYLOAD_BYTES as u16);
        config.max_delta_bytes = config.max_delta_bytes.min(MAX_WIRE_BYTES);
        config.per_peer_outbox_cap = config.per_peer_outbox_cap.max(1);

        let cap = config.max_peers;
        let mut doc = SyncDoc::new(config.server_peer_id);
        doc.set_room_epoch(1);
        Self {
            presence: PresenceTable::new(cap, config.presence_ttl_ms),
            peers: HashMap::with_capacity_and_hasher(cap, IdentityBuildHasher),
            peer_id_to_session: HashMap::with_capacity_and_hasher(cap, IdentityBuildHasher),
            unjoined_outbox: Vec::new(),
            doc,
            config,
            policy,
            room_epoch: 1,
        }
    }

    #[inline]
    pub const fn config(&self) -> &RoomConfig {
        &self.config
    }

    #[inline]
    pub const fn room_id(&self) -> RoomId {
        self.config.room_id
    }

    #[inline]
    pub const fn room_epoch(&self) -> u32 {
        self.room_epoch
    }

    #[inline]
    pub const fn doc(&self) -> &SyncDoc {
        &self.doc
    }

    #[inline]
    pub fn doc_mut(&mut self) -> &mut SyncDoc {
        &mut self.doc
    }

    #[inline]
    pub const fn presence(&self) -> &PresenceTable {
        &self.presence
    }

    #[inline]
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    #[inline]
    pub fn peer_dropped_deltas(&self, session_id: SessionId) -> u64 {
        self.peers
            .get(&session_id)
            .map_or(0, |s| s.dropped_deltas)
    }

    #[inline]
    pub fn peer_outbox_len(&self, session_id: SessionId) -> usize {
        self.peers
            .get(&session_id)
            .map_or(0, |s| s.reliable_outbox.len())
    }

    /// Processes an incoming decoded [`SyncFrame`] from `session_id` at server time `now_ms`.
    pub fn handle_sync_frame(
        &mut self,
        session_id: SessionId,
        frame: SyncFrame,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        if frame.room_id != self.config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.config.room_id,
                actual: frame.room_id,
            });
        }
        match frame.body {
            SyncBody::JoinRoom {
                peer_id,
                role,
                token,
                version_vector,
            } => self.handle_join(session_id, peer_id, role, token, version_vector, now_ms),
            SyncBody::LeaveRoom { peer_id } => {
                let Some(session) = self.peers.get(&session_id) else {
                    return Err(SyncError::SessionNotFound(session_id));
                };
                if session.principal.peer_id != peer_id {
                    let session_peer = session.principal.peer_id;
                    self.enqueue_reject_to_session(
                        session_id,
                        OpId::new(peer_id, 0),
                        SyncRejectReason::Unauthorized,
                        "leave peer_id mismatch",
                    )?;
                    return Err(SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: peer_id,
                    });
                }
                self.on_peer_disconnected(session_id, now_ms);
                Ok(())
            }
            SyncBody::SyncDigest {
                sender,
                version_vector,
                ..
            } => self.handle_digest(session_id, sender, version_vector),
            SyncBody::SyncDelta { delta, .. } => {
                self.handle_delta(session_id, frame.flags, delta, now_ms)
            }
            SyncBody::SyncAck { .. } | SyncBody::JoinAck { .. } | SyncBody::SyncReject { .. } => {
                Ok(())
            }
        }
    }

    /// Processes raw `PresenceFrame` bytes from `session_id` (enforcing room & peer binding).
    pub fn handle_presence_bytes(
        &mut self,
        session_id: SessionId,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<usize, SyncError> {
        let Some(session) = self.peers.get(&session_id) else {
            return Err(SyncError::SessionNotFound(session_id));
        };
        let session_peer = session.principal.peer_id;
        let view = PresenceFrameView::decode(bytes)?;
        if view.header.room_id != self.config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.config.room_id,
                actual: view.header.room_id,
            });
        }

        let mut accepted = 0usize;
        let mut leaving_peer = None;
        for entry in view.entries() {
            if entry.header.peer_id != session_peer {
                return Err(SyncError::PeerSpoofing {
                    session_peer,
                    record_peer: entry.header.peer_id,
                });
            }
            if entry.meta.len() > usize::from(self.config.max_presence_bytes) {
                return Err(SyncError::PayloadTooLarge {
                    kind: "presence_meta",
                    len: entry.meta.len(),
                    max: usize::from(self.config.max_presence_bytes),
                });
            }
            match self
                .presence
                .ingest_update(Some(session_id), entry, now_ms)?
            {
                PresenceIngestOutcome::Joined | PresenceIngestOutcome::Updated { .. } => {
                    accepted += 1;
                }
                PresenceIngestOutcome::PeerLeft => {
                    accepted += 1;
                    leaving_peer = Some(session_peer);
                }
                PresenceIngestOutcome::StaleIgnored => {}
            }
        }
        if let Some(peer_id) = leaving_peer {
            self.broadcast_peer_left(peer_id, Some(session_id), now_ms);
        }
        Ok(accepted)
    }

    /// Sweeps expired peers (broadcasting reliable `PeerLeft`) and packs all dirty presence
    /// entries into MTU-bounded (`<= 1,180 B`) datagrams pushed to every connected peer.
    pub fn flush_presence_tick(
        &mut self,
        now_ms: u64,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        self.presence
            .sweep_expired(now_ms, &mut scratch.expired_peers);
        for i in 0..scratch.expired_peers.len() {
            let expired_peer = scratch.expired_peers[i];
            self.broadcast_peer_left(expired_peer, None, now_ms);
        }

        let frame_count =
            self.presence
                .flush_dirty_frames_into(self.config.room_id, now_ms as u32, scratch)?;
        if frame_count == 0 || self.peers.is_empty() {
            return Ok(frame_count);
        }
        for i in 0..frame_count {
            if let Some(slice) = scratch.frame_slice(i) {
                let shared = Bytes::copy_from_slice(slice);
                for session in self.peers.values_mut() {
                    session.push_presence_datagram(shared.clone());
                }
            }
        }
        Ok(frame_count)
    }

    /// Evicts `session_id` cleanly on disconnect, frees its `PresenceTable` slot in O(1),
    /// and broadcasts reliable `PresenceOp::PeerLeft` to all remaining peers.
    pub fn on_peer_disconnected(&mut self, session_id: SessionId, now_ms: u64) -> Option<PeerId> {
        let removed_session = self.peers.remove(&session_id);
        let presence_peer = self.presence.remove_by_session(session_id);
        let peer_id = removed_session
            .as_ref()
            .map(|s| s.principal.peer_id)
            .or(presence_peer)?;

        if self.peer_id_to_session.get(&peer_id) == Some(&session_id) {
            self.peer_id_to_session.remove(&peer_id);
        }
        let _ = self.presence.remove_peer(peer_id);
        self.broadcast_peer_left(peer_id, Some(session_id), now_ms);
        Some(peer_id)
    }

    /// Broadcasts server-originated mutations to all connected peers via one ref-counted `Bytes`.
    pub fn broadcast_server_records(&mut self, records: Vec<CrdtRecord>) -> Result<(), SyncError> {
        if records.is_empty() || self.peers.is_empty() {
            return Ok(());
        }
        let delta = NveCrdtDelta::new(
            self.doc.local_peer(),
            self.doc.version_vector().clone(),
            records,
        );
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta,
            },
        );
        let bytes = frame.encode_bytes()?;
        let cap = self.config.per_peer_outbox_cap;
        for session in self.peers.values_mut() {
            session.push_reliable_delta(bytes.clone(), cap);
        }
        Ok(())
    }

    /// Drains all queued outbound packets for `session_id`, appending a catch-up `SyncDigest`
    /// if the peer previously shed deltas under backpressure.
    pub fn drain_peer_outbound(
        &mut self,
        session_id: SessionId,
        out: &mut Vec<OutboundPacket>,
    ) -> usize {
        let before = out.len();

        let mut idx = 0;
        while idx < self.unjoined_outbox.len() {
            if self.unjoined_outbox[idx].0 == session_id {
                let (_, pkt) = self.unjoined_outbox.swap_remove(idx);
                out.push(pkt);
            } else {
                idx += 1;
            }
        }

        let mut emit_digest = false;
        if let Some(session) = self.peers.get_mut(&session_id) {
            while let Some(pkt) = session.reliable_outbox.pop_front() {
                out.push(pkt);
            }
            while let Some(dgram) = session.presence_outbox.pop_front() {
                out.push(OutboundPacket {
                    channel: OutboundChannel::PresenceDatagram,
                    payload: dgram,
                });
            }
            if session.needs_digest {
                session.needs_digest = false;
                emit_digest = true;
            }
        }

        if emit_digest {
            let digest = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDigest {
                    sender: self.doc.local_peer(),
                    room_epoch: self.room_epoch,
                    version_vector: self.doc.version_vector().clone(),
                },
            );
            if let Ok(payload) = digest.encode_bytes() {
                out.push(OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload,
                });
            }
        }

        out.len() - before
    }

    /// Drains outbound packets for all sessions (including unjoined rejections).
    pub fn drain_all_outbound(&mut self, out: &mut Vec<(SessionId, OutboundPacket)>) -> usize {
        let before = out.len();
        out.append(&mut self.unjoined_outbox);
        let session_ids: Vec<SessionId> = self.peers.keys().copied().collect();
        let mut tmp = Vec::new();
        for sid in session_ids {
            tmp.clear();
            let _ = self.drain_peer_outbound(sid, &mut tmp);
            for pkt in tmp.drain(..) {
                out.push((sid, pkt));
            }
        }
        out.len() - before
    }
}
