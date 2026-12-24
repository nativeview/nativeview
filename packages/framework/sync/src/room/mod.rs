//! Sans-I/O authoritative `Room` state machine: one CRDT [`SyncDoc`] + one hard-bounded
//! [`PresenceTable`], pluggable [`RoomPolicy`], peer-identity & HLC-drift enforcement,
//! [`crate::wire::AuthorityMode::ServerValidated`] monotone compensating CRDT records, bounded per-peer
//! outbound queues with `SyncDigest` anti-entropy recovery, and reliable `PeerLeft` cleanup.

mod config;
mod handlers;
mod refusals;
mod remote;
mod security;
mod text;

use std::collections::{HashMap, VecDeque};

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, MAX_WIRE_BYTES, NvCrdtDelta, OpId, PeerId};

pub use config::{
    is_reserved_server_peer, AllowAllPolicy, OutboundChannel, OutboundPacket, PeerPrincipal,
    RoomConfig, RoomPolicy, DEFAULT_MAX_CLOCK_DRIFT_MS, DEFAULT_PER_PEER_OUTBOX_CAP,
    MAX_PER_PEER_CONTROL_QUEUE, MAX_PER_PEER_PRESENCE_QUEUE, MAX_UNJOINED_OUTBOX,
    RESERVED_SERVER_NODE_PEER_MIN, RESERVED_SERVER_PEER_MIN,
};
pub(crate) use config::PeerSession;

use crate::doc::{SyncDoc, HARD_MAX_SYNC_SLOTS};
use crate::error::SyncError;
use crate::handles::{RoomId, SeededKeyBuildHasher, SessionId};
use crate::presence::{
    PresenceIngestOutcome, PresenceTable, PresenceTickScratch, HARD_MAX_PRESENCE_PEERS,
};
use crate::wire::{
    encode_single_presence_into, PresenceEntryHeader, PresenceEntryRef, PresenceFrameView,
    PresenceOp, SyncBody, SyncFrame, SyncRejectReason, MAX_PRESENCE_PAYLOAD_BYTES,
    PRESENCE_FLAG_LEAVING, PRESENCE_SINGLE_UPDATE_BUF_LEN, SYNC_FLAG_FULL_SNAPSHOT,
};

/// Sans-I/O room engine coordinating CRDT state synchronization and bounded presence across peers.
pub struct Room<P: RoomPolicy = AllowAllPolicy> {
    pub(crate) config: RoomConfig,
    pub(crate) policy: P,
    pub(crate) doc: SyncDoc,
    pub(crate) presence: PresenceTable,
    pub(crate) peers: HashMap<SessionId, PeerSession, SeededKeyBuildHasher>,
    pub(crate) peer_id_to_session: HashMap<PeerId, SessionId, SeededKeyBuildHasher>,
    pub(crate) unjoined_outbox: VecDeque<(SessionId, OutboundPacket)>,
    pub(crate) room_epoch: u32,
    refusals: refusals::Refusals,
}

impl Room<AllowAllPolicy> {
    /// Creates a new sans-I/O `Room` using the default [`AllowAllPolicy`].
    pub fn new(config: RoomConfig) -> Self {
        Self::with_policy(config, AllowAllPolicy)
    }
}

impl<P: RoomPolicy> Room<P> {
    /// Creates a new sans-I/O `Room` with a custom [`RoomPolicy`].
    pub fn with_policy(mut config: RoomConfig, policy: P) -> Self {
        config.max_peers = config.max_peers.clamp(1, HARD_MAX_PRESENCE_PEERS);
        config.max_slots = config.max_slots.clamp(1, HARD_MAX_SYNC_SLOTS);
        config.max_out_of_order_gaps = config.max_out_of_order_gaps.max(1);
        config.presence_hz = config.presence_hz.clamp(1, 60);
        config.max_presence_bytes = config
            .max_presence_bytes
            .min(MAX_PRESENCE_PAYLOAD_BYTES as u16);
        config.max_delta_bytes = config.max_delta_bytes.min(MAX_WIRE_BYTES);
        config.per_peer_outbox_cap = config.per_peer_outbox_cap.max(1);

        let cap = config.max_peers;
        let mut doc = SyncDoc::with_limits(
            config.server_peer_id,
            config.max_slots,
            config.max_out_of_order_gaps,
        );
        doc.set_room_epoch(1);
        Self {
            presence: PresenceTable::new(cap, config.presence_ttl_ms),
            peers: HashMap::with_capacity_and_hasher(cap, SeededKeyBuildHasher::new_random()),
            peer_id_to_session: HashMap::with_capacity_and_hasher(
                cap,
                SeededKeyBuildHasher::new_random(),
            ),
            unjoined_outbox: VecDeque::with_capacity(16),
            doc,
            config,
            policy,
            room_epoch: 1,
            refusals: refusals::Refusals::default(),
        }
    }

    /// Returns the clamped [`RoomConfig`] governing this room.
    #[inline]
    pub const fn config(&self) -> &RoomConfig {
        &self.config
    }

    /// Returns this room's [`RoomId`].
    #[inline]
    pub const fn room_id(&self) -> RoomId {
        self.config.room_id
    }

    /// Returns the active monotonic room epoch.
    #[inline]
    pub const fn room_epoch(&self) -> u32 {
        self.room_epoch
    }

    /// Returns a shared reference to the room's authoritative [`SyncDoc`].
    #[inline]
    pub const fn doc(&self) -> &SyncDoc {
        &self.doc
    }

    /// Returns a mutable reference to the room's authoritative [`SyncDoc`].
    #[inline]
    pub fn doc_mut(&mut self) -> &mut SyncDoc {
        &mut self.doc
    }

    /// Returns a shared reference to the room's [`PresenceTable`].
    #[inline]
    pub const fn presence(&self) -> &PresenceTable {
        &self.presence
    }

    /// Returns the number of currently joined peer sessions.
    #[inline]
    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// Returns `true` if `session_id` is currently joined to this room.
    #[inline]
    pub fn is_peer_joined(&self, session_id: SessionId) -> bool {
        self.peers.contains_key(&session_id)
    }

    /// Returns the authenticated [`PeerId`] currently bound to `session_id`, if joined.
    #[inline]
    pub fn peer_for_session(&self, session_id: SessionId) -> Option<PeerId> {
        self.peers.get(&session_id).map(|s| s.principal.peer_id)
    }

    /// Returns `true` if any unjoined rejection or peer outbox has queued outbound work (0 allocs).
    #[inline]
    pub fn has_pending_outbound(&self) -> bool {
        !self.unjoined_outbox.is_empty()
            || self.peers.values().any(|s| {
                !s.control_outbox.is_empty()
                    || !s.delta_outbox.is_empty()
                    || !s.presence_outbox.is_empty()
                    || s.latest_ack_seq.is_some()
                    || s.needs_digest
            })
    }

    /// Iterates over all currently joined peer [`SessionId`]s.
    #[inline]
    pub fn joined_sessions(&self) -> impl Iterator<Item = SessionId> + '_ {
        self.peers.keys().copied()
    }

    /// Marks `session_id` as needing a catch-up `SyncDigest` on the next outbound drain (e.g.
    /// when a transport-layer bounded queue shed an intermediate `StateSync` frame).
    #[inline]
    pub fn mark_peer_needs_digest(&mut self, session_id: SessionId) {
        if let Some(session) = self.peers.get_mut(&session_id) {
            session.needs_digest = true;
        }
    }

    /// Returns and clears `(meta_dirty, cursor_dirty)` on the room's `PresenceTable` (0 allocs).
    #[inline]
    pub fn take_presence_ui_dirty(&mut self) -> (bool, bool) {
        self.presence.take_ui_dirty()
    }

    /// Returns the cumulative count of reliable deltas shed for `session_id` under backpressure.
    #[inline]
    pub fn peer_dropped_deltas(&self, session_id: SessionId) -> u64 {
        self.peers
            .get(&session_id)
            .map_or(0, |s| s.dropped_deltas)
    }

    /// Returns the number of queued reliable deltas waiting in `session_id`'s outbox.
    #[inline]
    pub fn peer_outbox_len(&self, session_id: SessionId) -> usize {
        self.peers
            .get(&session_id)
            .map_or(0, |s| s.delta_outbox.len())
    }

    /// Returns the number of queued reliable control packets waiting for `session_id`.
    #[inline]
    pub fn peer_control_outbox_len(&self, session_id: SessionId) -> usize {
        self.peers
            .get(&session_id)
            .map_or(0, |s| s.control_outbox.len())
    }

    /// Returns the number of queued rejection packets for unjoined sessions.
    #[inline]
    pub fn unjoined_outbox_len(&self) -> usize {
        self.unjoined_outbox.len()
    }

    /// Processes an incoming decoded [`SyncFrame`] from `session_id` at server time `now_ms`.
    pub fn handle_sync_frame(
        &mut self,
        session_id: SessionId,
        frame: SyncFrame,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        self.handle_sync_frame_inner(session_id, frame, now_ms, None)
    }

    /// Same as [`Self::handle_sync_frame`], additionally pushing each validated applied `SyncDelta`
    /// (including out-of-order accepted records and `ServerValidated` compensating overrides) as a
    /// ref-counted encoded `Bytes` frame into `applied_out` so local UI subscribers receive the
    /// exact accepted records without an extra `delta_since` scan.
    pub fn handle_sync_frame_with_applied(
        &mut self,
        session_id: SessionId,
        frame: SyncFrame,
        now_ms: u64,
        applied_out: &mut Vec<Bytes>,
    ) -> Result<(), SyncError> {
        self.handle_sync_frame_inner(session_id, frame, now_ms, Some(applied_out))
    }

    fn handle_sync_frame_inner(
        &mut self,
        session_id: SessionId,
        frame: SyncFrame,
        now_ms: u64,
        applied_out: Option<&mut Vec<Bytes>>,
    ) -> Result<(), SyncError> {
        if frame.room_id != self.config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.config.room_id,
                actual: frame.room_id,
            });
        }
        // Only the author's own operations are taken over, so only they have to match.
        let author = self.peer_for_session(session_id).unwrap_or(PeerId::SEED);
        let is_catchup = (frame.flags & SYNC_FLAG_FULL_SNAPSHOT) != 0
            && frame.since.get(author) <= self.doc.version_vector().get(author);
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
                        IdSpan::new(OpId::new(peer_id, 0), 1),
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
                room_epoch,
                version_vector,
            } => self.handle_digest(session_id, sender, room_epoch, version_vector),
            SyncBody::SyncDelta { room_epoch, delta } => {
                self.handle_delta(session_id, is_catchup, room_epoch, delta, now_ms, applied_out)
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
        if view.header.op == PresenceOp::BatchSnapshot {
            return Err(SyncError::InvalidOp(view.header.op as u8));
        }

        // Atomic pre-validation pass before mutating `self.presence`.
        let max_meta = usize::from(self.config.max_presence_bytes);
        for entry in view.entries() {
            if entry.header.peer_id != session_peer {
                return Err(SyncError::PeerSpoofing {
                    session_peer,
                    record_peer: entry.header.peer_id,
                });
            }
            if entry.meta.len() > max_meta {
                return Err(SyncError::PayloadTooLarge {
                    kind: "presence_meta",
                    len: entry.meta.len(),
                    max: max_meta,
                });
            }
        }

        let mut accepted = 0usize;
        let mut leaving_peer = None;
        let mut joined_entry = None;
        for entry in view.entries() {
            if view.header.op == PresenceOp::PeerLeft {
                if self.presence.remove_peer_at(session_peer, now_ms) {
                    accepted += 1;
                    leaving_peer = Some(session_peer);
                    joined_entry = None;
                }
                continue;
            }
            match self
                .presence
                .ingest_update(Some(session_id), entry, now_ms)?
            {
                PresenceIngestOutcome::Joined => {
                    accepted += 1;
                    joined_entry = Some(entry);
                }
                PresenceIngestOutcome::Updated { .. } => {
                    accepted += 1;
                    if joined_entry.is_some() {
                        joined_entry = Some(entry);
                    }
                }
                PresenceIngestOutcome::PeerLeft => {
                    accepted += 1;
                    leaving_peer = Some(session_peer);
                    joined_entry = None;
                }
                PresenceIngestOutcome::StaleIgnored => {}
            }
        }
        if let Some(entry) = joined_entry {
            self.broadcast_peer_joined_snapshot(entry, Some(session_id), now_ms);
        }
        if let Some(peer_id) = leaving_peer {
            self.broadcast_peer_left(peer_id, Some(session_id), now_ms);
        }
        Ok(accepted)
    }

    /// Sweeps expired peers (broadcasting reliable `PeerLeft`) and packs all dirty presence
    /// entries into MTU-bounded (`<= 1,180 B`) frames inside caller-owned `scratch` with
    /// **0 heap allocations** in steady state (when no peers expired and `scratch` is warm).
    pub fn flush_presence_tick_into(
        &mut self,
        now_ms: u64,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        self.presence.sweep_expired_split(
            now_ms,
            &mut scratch.expired_peers,
            &mut scratch.expired_local_peers,
        );
        for &expired_peer in &scratch.expired_peers {
            self.broadcast_peer_left(expired_peer, None, now_ms);
        }
        self.presence
            .flush_dirty_frames_into(self.config.room_id, now_ms as u32, scratch)
    }

    /// Sweeps expired peers (broadcasting reliable `PeerLeft`) and packs all dirty presence
    /// entries into MTU-bounded (`<= 1,180 B`) datagrams pushed to every connected peer.
    pub fn flush_presence_tick(
        &mut self,
        now_ms: u64,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        let frame_count = self.flush_presence_tick_into(now_ms, scratch)?;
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
        self.broadcast_server_records_from(self.doc.local_peer(), records)
    }

    /// Broadcasts server or server-side UI-host records attributed to `sender` to all connected peers.
    pub fn broadcast_server_records_from(
        &mut self,
        sender: PeerId,
        records: Vec<CrdtRecord>,
    ) -> Result<(), SyncError> {
        if records.is_empty() || self.peers.is_empty() {
            return Ok(());
        }
        let delta = NvCrdtDelta::new(sender, self.doc.version_vector().clone(), records);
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

        let mut kept = VecDeque::with_capacity(self.unjoined_outbox.len());
        while let Some((sid, pkt)) = self.unjoined_outbox.pop_front() {
            if sid == session_id {
                out.push(pkt);
            } else {
                kept.push_back((sid, pkt));
            }
        }
        self.unjoined_outbox = kept;

        let mut emit_ack: Option<(PeerId, u64)> = None;
        let mut emit_digest = false;
        if let Some(session) = self.peers.get_mut(&session_id) {
            while let Some(pkt) = session.control_outbox.pop_front() {
                out.push(pkt);
            }
            if let Some(acked_seq) = session.latest_ack_seq.take() {
                emit_ack = Some((session.principal.peer_id, acked_seq));
            }
            while let Some(payload) = session.delta_outbox.pop_front() {
                out.push(OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload,
                });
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

        if let Some((peer_id, acked_seq)) = emit_ack {
            let ack = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncAck { peer_id, acked_seq },
            );
            if let Ok(payload) = ack.encode_bytes() {
                out.push(OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload,
                });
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
    /// Performs **0 heap allocations** when no outbound packets are pending.
    pub fn drain_all_outbound(&mut self, out: &mut Vec<(SessionId, OutboundPacket)>) -> usize {
        if !self.has_pending_outbound() {
            return 0;
        }
        let before = out.len();
        while let Some(item) = self.unjoined_outbox.pop_front() {
            out.push(item);
        }
        // In a fixed order: the map's order is random, and a replayed run must stay the same.
        let mut session_ids: Vec<SessionId> = self.peers.keys().copied().collect();
        session_ids.sort_unstable();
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

    pub(crate) fn broadcast_peer_left(
        &mut self,
        peer_id: PeerId,
        exclude_session: Option<SessionId>,
        now_ms: u64,
    ) {
        let entry = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id,
                seq: 0,
                cursor_x_bits: nativeview_codec::CANONICAL_F32_NAN_BITS,
                cursor_y_bits: nativeview_codec::CANONICAL_F32_NAN_BITS,
                flags: PRESENCE_FLAG_LEAVING,
                meta_len: 0,
            },
            meta: &[],
        };
        self.broadcast_reliable_presence_entry(
            PresenceOp::PeerLeft,
            entry,
            exclude_session,
            now_ms,
        );
    }

    /// Broadcasts one authoritative `PresenceOp::BatchSnapshot` entry on `ReliablePresence` when
    /// a peer newly acquires a presence slot, clearing any remote `recently_left` tombstone from
    /// an earlier `PeerLeft` so quick reloads (`seq = 1`) propagate immediately.
    pub(crate) fn broadcast_peer_joined_snapshot(
        &mut self,
        entry: PresenceEntryRef<'_>,
        exclude_session: Option<SessionId>,
        now_ms: u64,
    ) {
        self.broadcast_reliable_presence_entry(
            PresenceOp::BatchSnapshot,
            entry,
            exclude_session,
            now_ms,
        );
    }

    fn broadcast_reliable_presence_entry(
        &mut self,
        op: PresenceOp,
        entry: PresenceEntryRef<'_>,
        exclude_session: Option<SessionId>,
        now_ms: u64,
    ) {
        if !self.peers.keys().any(|&sid| Some(sid) != exclude_session) {
            return;
        }
        let mut stack_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let Ok(written) = encode_single_presence_into(
            self.config.room_id,
            op,
            now_ms as u32,
            entry,
            &mut stack_buf,
        ) else {
            return;
        };
        let payload = Bytes::copy_from_slice(&stack_buf[..written]);
        for (&sid, session) in &mut self.peers {
            if Some(sid) != exclude_session {
                session.push_reliable_control(OutboundChannel::ReliablePresence, payload.clone());
            }
        }
    }
}
