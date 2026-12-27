//! Sans-I/O authoritative `Room` state machine: one CRDT [`SyncDoc`] + one hard-bounded
//! [`PresenceTable`], pluggable [`RoomPolicy`], peer-identity & HLC-drift enforcement,
//! [`crate::wire::AuthorityMode::ServerValidated`] monotone compensating CRDT records, bounded per-peer
//! outbound queues with `SyncDigest` anti-entropy recovery, and reliable `PeerLeft` cleanup.

mod access;
pub mod auth;
mod config;
mod handlers;
mod join;
mod judge;
mod maintenance;
mod offer;
mod outbound;
mod refusals;
mod remote;
mod security;
mod state;
mod text;

use std::collections::{BTreeSet, HashMap, VecDeque};

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, MAX_WIRE_BYTES, NvCrdtDelta, OpId, PeerId, VersionVector};

pub use auth::{OfferProof, OpProof};
pub(crate) use config::PeerSession;
pub use config::{
    AllowAllPolicy, DEFAULT_MAX_CLOCK_DRIFT_MS, DEFAULT_MAX_FRAME_WORK_UNITS,
    DEFAULT_MAX_SNAPSHOT_BYTES, DEFAULT_PER_PEER_OUTBOX_CAP, DEFAULT_SNAPSHOT_CHUNK_BYTES,
    MAX_PER_PEER_CONTROL_QUEUE, MAX_PER_PEER_PRESENCE_QUEUE, MAX_UNJOINED_OUTBOX, OutboundChannel,
    OutboundPacket, PeerPrincipal, RESERVED_SERVER_NODE_PEER_MIN, RESERVED_SERVER_PEER_MIN,
    RoomConfig, RoomPolicy, RoomStorage, is_reserved_server_peer,
};
pub use handlers::RefusedRecord;
pub use state::{SaveMark, SavedRoom};

use crate::doc::{HARD_MAX_SYNC_SLOTS, SyncDoc};
use crate::error::SyncError;
use crate::handles::{RoomId, SeededKeyBuildHasher, SessionId};
use crate::people::{Connection, People};
use crate::presence::{
    HARD_MAX_PRESENCE_PEERS, PresenceIngestOutcome, PresenceTable, PresenceTickScratch,
};
use crate::random::{SyncRandom, random_epoch};
use crate::wire::{
    MAX_PRESENCE_PAYLOAD_BYTES, PRESENCE_FLAG_LEAVING, PRESENCE_SINGLE_UPDATE_BUF_LEN,
    PresenceEntryHeader, PresenceEntryRef, PresenceFrameView, PresenceOp, SYNC_FLAG_FULL_SNAPSHOT,
    SYNC_FLAG_TAKEOVER_ADOPTED, SyncBody, SyncFrame, SyncRejectReason, encode_single_presence_into,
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
    /// What the app has stored, with [`RoomStorage::App`].
    saved: VersionVector,
    saved_revision: Option<u64>,
    /// Other server nodes have this room as well.
    has_siblings: bool,
    wants_siblings: bool,
    pub(crate) people: People,
    /// Latest encoded people frame, `(since, revision, frame)`: all peers need the same one.
    people_frame: Option<(u64, u64, Bytes)>,
    refusals: refusals::Refusals,
    /// Permanently departed peers whose causal gaps have been closed and that may not rejoin.
    pub(crate) retired_peers: BTreeSet<PeerId>,
    /// Monotonic transfer ID for multi-frame [`SyncBody::SnapshotChunk`] catch-up streams.
    pub(crate) next_transfer_id: u64,
    /// Latest causal frontier reported by each connected peer (for safe tombstone compaction).
    pub(crate) peer_frontiers: HashMap<PeerId, VersionVector, SeededKeyBuildHasher>,
    /// Monotonic counter bumped on non-VV state mutations (peer retirement, compaction) so
    /// [`Self::has_unsaved_changes`] always triggers a fresh save.
    pub(crate) state_epoch_bump: u64,
    /// In-flight reassembly buffers for concurrent multi-chunk broker `StateSnapshot` transfers,
    /// keyed by `(origin_room_epoch, transfer_id)` so interleaved sibling resyncs never clobber
    /// each other.
    pub(crate) remote_pending_snapshots: HashMap<(u32, u64), crate::wire::SnapshotReassembler>,
}

impl Room<AllowAllPolicy> {
    /// Creates a new sans-I/O `Room` using the default [`AllowAllPolicy`].
    ///
    /// Fails with [`SyncError::NoRandom`] when `random` does.
    pub fn new(config: RoomConfig, random: &dyn SyncRandom) -> Result<Self, SyncError> {
        Self::with_policy(config, AllowAllPolicy, random)
    }
}

impl<P: RoomPolicy> Room<P> {
    /// Creates a new sans-I/O `Room` with a custom [`RoomPolicy`].
    ///
    /// `random` gives it an epoch. Fails with [`SyncError::NoRandom`] when that does.
    pub fn with_policy(
        config: RoomConfig,
        policy: P,
        random: &dyn SyncRandom,
    ) -> Result<Self, SyncError> {
        // Never the epoch of an earlier start: what was sent to that one is not about this one.
        Ok(Self::with_epoch(config, policy, random_epoch(random)?))
    }

    /// Creates a room with an epoch of the caller's choice, which no other start of it has.
    pub(crate) fn with_epoch(mut config: RoomConfig, policy: P, room_epoch: u32) -> Self {
        config.max_peers = config.max_peers.clamp(1, HARD_MAX_PRESENCE_PEERS);
        config.max_slots = config.max_slots.clamp(1, HARD_MAX_SYNC_SLOTS);
        config.max_out_of_order_gaps = config.max_out_of_order_gaps.max(1);
        config.presence_hz = config.presence_hz.clamp(1, 60);
        config.max_presence_bytes = config
            .max_presence_bytes
            .min(MAX_PRESENCE_PAYLOAD_BYTES as u16);
        config.max_delta_bytes = config.max_delta_bytes.min(MAX_WIRE_BYTES);
        config.per_peer_outbox_cap = config.per_peer_outbox_cap.max(1);
        config.max_frame_work_units = config.max_frame_work_units.max(1);
        config.max_snapshot_bytes = config.max_snapshot_bytes.max(256);
        config.snapshot_chunk_bytes = config
            .snapshot_chunk_bytes
            .clamp(256, MAX_WIRE_BYTES)
            .min(config.max_snapshot_bytes);

        let cap = config.max_peers;
        let mut doc = SyncDoc::with_limits(
            config.server_peer_id,
            config.max_slots,
            config.max_out_of_order_gaps,
        );
        doc.set_room_epoch(room_epoch);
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
            room_epoch,
            saved: VersionVector::new(),
            saved_revision: None,
            has_siblings: false,
            wants_siblings: false,
            people: People::default(),
            people_frame: None,
            refusals: refusals::Refusals::default(),
            retired_peers: BTreeSet::new(),
            next_transfer_id: 1,
            peer_frontiers: HashMap::with_capacity_and_hasher(
                cap,
                SeededKeyBuildHasher::new_random(),
            ),
            state_epoch_bump: 0,
            remote_pending_snapshots: HashMap::new(),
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

    /// Returns the epoch of this room, a random number that is new whenever the server creates or
    /// restores it.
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
        self.peers.get(&session_id).map_or(0, |s| s.dropped_deltas)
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

    /// Processes an incoming decoded [`SyncFrame`] at server time `now_ms`.
    ///
    /// The person of `from` counts when the frame is a join; after that the room knows it.
    pub fn handle_sync_frame(
        &mut self,
        from: impl Into<Connection>,
        frame: SyncFrame,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        self.handle_sync_frame_inner(from.into(), frame, now_ms, None)
    }

    /// Same as [`Self::handle_sync_frame`], additionally pushing each validated applied `SyncDelta`
    /// (including out-of-order accepted records and `ServerValidated` compensating overrides) as a
    /// ref-counted encoded `Bytes` frame into `applied_out` so local UI subscribers receive the
    /// exact accepted records without an extra `delta_since` scan.
    pub fn handle_sync_frame_with_applied(
        &mut self,
        from: impl Into<Connection>,
        frame: SyncFrame,
        now_ms: u64,
        applied_out: &mut Vec<Bytes>,
    ) -> Result<(), SyncError> {
        self.handle_sync_frame_inner(from.into(), frame, now_ms, Some(applied_out))
    }

    fn handle_sync_frame_inner(
        &mut self,
        from: Connection,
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
        let session_id = from.session_id;
        // Only the author's own operations are taken over, so only they have to match.
        let author = self.peer_for_session(session_id).unwrap_or(PeerId::SEED);
        let is_catchup = (frame.flags & SYNC_FLAG_FULL_SNAPSHOT) != 0
            && frame.since.get(author) <= self.doc.version_vector().get(author);
        match frame.body {
            join @ SyncBody::JoinRoom { .. } => self.handle_join(from, join, now_ms),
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
                people,
            } => self.handle_digest(
                session_id,
                sender,
                room_epoch,
                version_vector,
                people,
                (frame.flags & SYNC_FLAG_TAKEOVER_ADOPTED) != 0,
            ),
            SyncBody::SyncDelta { room_epoch, delta } => self.handle_delta(
                session_id,
                is_catchup,
                room_epoch,
                delta,
                now_ms,
                applied_out,
            ),
            SyncBody::Offer(delta) => {
                self.handle_offer(session_id, delta, frame.proofs, now_ms, applied_out)
            }
            // Only the room says these.
            SyncBody::SyncAck { .. }
            | SyncBody::JoinAck { .. }
            | SyncBody::SyncReject { .. }
            | SyncBody::People(_)
            | SyncBody::AccessChanged { .. }
            | SyncBody::SnapshotChunk { .. } => Ok(()),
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
        let proofs = match self.config.signing_key {
            Some(key) => records
                .iter()
                .map(|r| auth::sign_record(&key, self.config.room_id, r))
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
        };
        let delta = NvCrdtDelta::new(sender, self.doc.version_vector().clone(), records);
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta,
            },
        )
        .with_proofs(proofs);
        let bytes = frame.encode_bytes()?;
        let cap = self.config.per_peer_outbox_cap;
        for session in self.peers.values_mut() {
            session.push_reliable_delta(bytes.clone(), cap);
        }
        Ok(())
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
                session.push_reliable_presence(payload.clone());
            }
        }
    }
}
