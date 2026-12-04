//! Sans-I/O local-first `SyncClient` state machine combining a local [`SyncDoc`], remote
//! [`PresenceTable`], client-side 20–30 Hz [`PresenceThrottler`], optimistic delta batching,
//! lazy per-slot rollback/rebase on `SyncReject`, and reconnect `JoinRoom`/`SyncDigest` catch-up.

mod rollback;

use std::collections::{HashMap, VecDeque};

use nativeview_interop::crdt::{CrdtRecord, NvCrdtDelta, OpId, PeerId, VersionVector};

use crate::doc::{record_op_id, record_state_key, SlotSnapshot, SyncDoc};
use crate::error::SyncError;
use crate::handles::{RoomId, SeededKeyBuildHasher, StateKey};
use crate::presence::{
    PresenceTable, PresenceThrottler, DEFAULT_MAX_PRESENCE_PEERS, DEFAULT_PRESENCE_HEARTBEAT_MS,
    DEFAULT_PRESENCE_INTERVAL_MS, DEFAULT_PRESENCE_TTL_MS,
};
use crate::value::SyncValue;
use crate::wire::{
    AuthorityMode, PeerRole, PresenceFrameView, PresenceOp, SyncBody, SyncFrame, SyncRejectReason,
    SYNC_FLAG_FULL_SNAPSHOT,
};

/// Connection lifecycle state of a [`SyncClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomStatus {
    Offline,
    Connecting,
    Syncing,
    Connected,
}

/// Recorded rejection reported by the server via `SyncReject`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedOp {
    pub op_id: OpId,
    pub reason: SyncRejectReason,
    pub detail: String,
}

/// Sans-I/O local-first multiplayer client state machine.
pub struct SyncClient {
    pub(crate) room_id: RoomId,
    pub(crate) peer_id: PeerId,
    pub(crate) role: PeerRole,
    pub(crate) token: String,
    pub(crate) status: RoomStatus,
    pub(crate) doc: SyncDoc,
    pub(crate) presence: PresenceTable,
    pub(crate) throttler: PresenceThrottler,
    pub(crate) pending_records: Vec<CrdtRecord>,
    pub(crate) unacked_records: Vec<(OpId, CrdtRecord)>,
    pub(crate) optimistic_backups: HashMap<StateKey, Option<SlotSnapshot>, SeededKeyBuildHasher>,
    pub(crate) sync_outbox: VecDeque<SyncFrame>,
    pub(crate) pending_ops: Vec<OpId>,
    pub(crate) rejections: Vec<RejectedOp>,
    pub(crate) key_rejections: HashMap<StateKey, SyncRejectReason, SeededKeyBuildHasher>,
    pub(crate) authority_mode: AuthorityMode,
    pub(crate) room_epoch: u32,
    pub(crate) presence_hz: u8,
}

impl SyncClient {
    /// Creates a new offline-ready `SyncClient` for `(room_id, peer_id)`.
    pub fn new(room_id: RoomId, peer_id: PeerId) -> Self {
        Self::with_options(
            room_id,
            peer_id,
            PeerRole::CrdtPeer,
            String::new(),
            DEFAULT_MAX_PRESENCE_PEERS,
            DEFAULT_PRESENCE_TTL_MS,
        )
    }

    pub fn with_options(
        room_id: RoomId,
        peer_id: PeerId,
        role: PeerRole,
        token: impl Into<String>,
        max_peers: usize,
        presence_ttl_ms: u64,
    ) -> Self {
        Self {
            room_id,
            peer_id,
            role,
            token: token.into(),
            status: RoomStatus::Offline,
            doc: SyncDoc::new(peer_id),
            presence: PresenceTable::new(max_peers, presence_ttl_ms),
            throttler: PresenceThrottler::new(
                DEFAULT_PRESENCE_INTERVAL_MS,
                DEFAULT_PRESENCE_HEARTBEAT_MS,
            ),
            pending_records: Vec::new(),
            unacked_records: Vec::new(),
            optimistic_backups: HashMap::with_hasher(SeededKeyBuildHasher::new_random()),
            sync_outbox: VecDeque::new(),
            pending_ops: Vec::new(),
            rejections: Vec::new(),
            key_rejections: HashMap::with_hasher(SeededKeyBuildHasher::new_random()),
            authority_mode: AuthorityMode::CrdtPeer,
            room_epoch: 0,
            presence_hz: 30,
        }
    }

    #[inline]
    pub const fn room_id(&self) -> RoomId {
        self.room_id
    }

    #[inline]
    pub const fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    #[inline]
    pub const fn role(&self) -> PeerRole {
        self.role
    }

    #[inline]
    pub const fn status(&self) -> RoomStatus {
        self.status
    }

    #[inline]
    pub const fn authority_mode(&self) -> AuthorityMode {
        self.authority_mode
    }

    #[inline]
    pub const fn room_epoch(&self) -> u32 {
        self.room_epoch
    }

    #[inline]
    pub const fn presence_hz(&self) -> u8 {
        self.presence_hz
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
    pub fn presence_mut(&mut self) -> &mut PresenceTable {
        &mut self.presence
    }

    #[inline]
    pub const fn throttler(&self) -> &PresenceThrottler {
        &self.throttler
    }

    #[inline]
    pub fn throttler_mut(&mut self) -> &mut PresenceThrottler {
        &mut self.throttler
    }

    #[inline]
    pub fn pending_ack_count(&self) -> usize {
        self.pending_ops.len()
    }

    #[inline]
    pub fn rejections(&self) -> &[RejectedOp] {
        &self.rejections
    }

    #[inline]
    pub fn clear_rejections(&mut self) {
        self.rejections.clear();
        self.key_rejections.clear();
    }

    /// Sweeps expired remote presence entries locally (0 allocs when `expired_out` has capacity).
    #[inline]
    pub fn sweep_presence(&mut self, now_ms: u64, expired_out: &mut Vec<PeerId>) -> usize {
        self.presence.sweep_expired(now_ms, expired_out)
    }

    /// Initiates or re-initiates a 0-RTT room join carrying the local `VersionVector`.
    pub fn connect(&mut self) {
        self.status = RoomStatus::Connecting;
        self.sync_outbox.push_back(SyncFrame::new(
            self.room_id,
            SyncBody::JoinRoom {
                peer_id: self.peer_id,
                role: self.role,
                token: self.token.clone(),
                version_vector: self.doc.version_vector().clone(),
            },
        ));
    }

    /// Cleanly leaves the room, flushing any pending local deltas before queueing `LeaveRoom`,
    /// marking presence as leaving, and clearing remote presence entries so no ghost cursors
    /// persist while offline.
    pub fn disconnect(&mut self) {
        self.flush_local_deltas();
        self.throttler.mark_leaving();
        self.presence.clear();
        if self.status != RoomStatus::Offline {
            self.sync_outbox.push_back(SyncFrame::new(
                self.room_id,
                SyncBody::LeaveRoom {
                    peer_id: self.peer_id,
                },
            ));
        }
        self.status = RoomStatus::Offline;
    }

    /// Handles an unexpected transport drop: transitions status to [`RoomStatus::Offline`] and
    /// clears stale remote presence and unsent incremental queues WITHOUT enqueueing `LeaveRoom`
    /// or setting `PRESENCE_FLAG_LEAVING` (local offline edits remain queued in `doc` /
    /// `unacked_records` for catch-up on reconnect).
    pub fn on_transport_lost(&mut self) {
        self.status = RoomStatus::Offline;
        self.presence.clear();
        self.pending_records.clear();
        self.sync_outbox.clear();
    }

    /// Reconnects after a network drop, clearing stale presence and resending `JoinRoom` with
    /// the current local frontier so anti-entropy catches up both local offline edits and missed
    /// remote mutations.
    pub fn on_reconnect(&mut self) {
        self.pending_records.clear();
        self.presence.clear();
        self.connect();
    }

    /// Enqueues an explicit `SyncDigest` anti-entropy probe (useful after packet loss).
    pub fn enqueue_digest(&mut self) {
        if self.status == RoomStatus::Connected || self.status == RoomStatus::Syncing {
            self.enqueue_digest_frame();
        }
    }

    pub(crate) fn mutate_optimistic<R>(
        &mut self,
        key: StateKey,
        f: impl FnOnce(&mut SyncDoc) -> Result<R, SyncError>,
    ) -> Result<R, SyncError> {
        let had_backup = self.optimistic_backups.contains_key(&key);
        self.snapshot_confirmed_slot_if_needed(key);
        match f(&mut self.doc) {
            Ok(out) => Ok(out),
            Err(e) => {
                if !had_backup {
                    self.optimistic_backups.remove(&key);
                }
                Err(e)
            }
        }
    }

    fn mutate_optimistic_many(
        &mut self,
        key: StateKey,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
    ) -> Result<(), SyncError> {
        let had_backup = self.optimistic_backups.contains_key(&key);
        let recs = self.mutate_optimistic(key, f)?;
        if recs.is_empty() && !had_backup {
            self.optimistic_backups.remove(&key);
        }
        for rec in recs {
            self.queue_local_record(record_op_id(&rec), rec);
        }
        Ok(())
    }

    /// Optimistic local LWW write (0 ms local latency; automatically queued for sync).
    pub fn set_lww<T: SyncValue>(
        &mut self,
        key: StateKey,
        value: &T,
        now_ms: u64,
    ) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.set_lww(key, value, now_ms))?;
        let op = record_op_id(&rec);
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local RGA list append.
    pub fn rga_push<T: SyncValue>(&mut self, key: StateKey, value: &T) -> Result<OpId, SyncError> {
        let (op, rec) = self.mutate_optimistic(key, |d| d.rga_push(key, value))?;
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local RGA insert after `after_id`.
    pub fn rga_insert_after<T: SyncValue>(
        &mut self,
        key: StateKey,
        after_id: Option<OpId>,
        value: &T,
    ) -> Result<OpId, SyncError> {
        let (op, rec) =
            self.mutate_optimistic(key, |d| d.rga_insert_after(key, after_id, value))?;
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local RGA delete.
    pub fn rga_delete(&mut self, key: StateKey, target_id: OpId) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.rga_delete(key, target_id))?;
        let op = record_op_id(&rec);
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local `PnCounter` increment.
    pub fn pn_increment(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.pn_increment(key, delta))?;
        let op = record_op_id(&rec);
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local `PnCounter` decrement.
    pub fn pn_decrement(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.pn_decrement(key, delta))?;
        let op = record_op_id(&rec);
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local `GCounter` increment.
    pub fn gcounter_increment(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.gcounter_increment(key, delta))?;
        let op = record_op_id(&rec);
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local `OrSet<u64>` add.
    pub fn orset_add_u64(&mut self, namespace: u16, elem: u64) -> Result<OpId, SyncError> {
        let key = StateKey::orset(namespace);
        let (op, rec) = self.mutate_optimistic(key, |d| d.orset_add_u64(namespace, elem))?;
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local `OrSet<u64>` remove.
    pub fn orset_remove_u64(&mut self, namespace: u16, elem: u64) -> Result<(), SyncError> {
        self.mutate_optimistic_many(StateKey::orset(namespace), |d| {
            d.orset_remove_u64(namespace, elem)
        })
    }

    /// Optimistic local `OrSet<String>` add.
    pub fn orset_add_string(&mut self, namespace: u16, elem: String) -> Result<OpId, SyncError> {
        let key = StateKey::orset(namespace);
        let (op, rec) = self.mutate_optimistic(key, |d| d.orset_add_string(namespace, elem))?;
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Optimistic local `OrSet<String>` remove.
    pub fn orset_remove_string(&mut self, namespace: u16, elem: &str) -> Result<(), SyncError> {
        self.mutate_optimistic_many(StateKey::orset(namespace), |d| {
            d.orset_remove_string(namespace, elem)
        })
    }

    /// Flushes queued local mutations into a single outbound `SyncDelta` frame when connected.
    pub fn flush_local_deltas(&mut self) {
        if self.pending_records.is_empty()
            || (self.status != RoomStatus::Connected && self.status != RoomStatus::Syncing)
        {
            return;
        }
        let records = core::mem::take(&mut self.pending_records);
        let mut vv = VersionVector::new();
        for rec in &records {
            vv.observe(record_op_id(rec));
        }
        let delta = NvCrdtDelta::new(self.peer_id, vv, records);
        self.sync_outbox.push_back(SyncFrame::new(
            self.room_id,
            SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta,
            },
        ));
    }

    /// Pops the next outbound [`SyncFrame`] to transmit to the room.
    #[inline]
    pub fn pop_sync_outbound(&mut self) -> Option<SyncFrame> {
        self.flush_local_deltas();
        self.sync_outbox.pop_front()
    }

    /// Re-queues an unsent [`SyncFrame`] at the front of the outbound queue after a transient send
    /// failure (preserving `JoinRoom` / `SyncDelta` ordering).
    #[inline]
    pub fn requeue_sync_outbound_front(&mut self, frame: SyncFrame) {
        self.sync_outbox.push_front(frame);
    }

    /// Updates local cursor coordinates (zero allocs; coalesced at `presence_hz`).
    #[inline]
    pub fn set_cursor(&mut self, x: f32, y: f32) {
        self.throttler.set_cursor(x, y);
    }

    /// Clears local cursor coordinates and triggers immediate flush.
    #[inline]
    pub fn clear_cursor(&mut self) {
        self.throttler.clear_cursor();
    }

    /// Updates local custom presence metadata (`<= negotiated max_presence_bytes`, zero allocs).
    #[inline]
    pub fn set_presence_meta(&mut self, meta: &[u8]) -> Result<(), SyncError> {
        self.throttler.set_meta(meta)
    }

    /// Polls the client-side coalescer and writes a `PresenceFrame` into `dst` (0 heap allocs).
    #[inline]
    pub fn poll_presence_into(
        &mut self,
        now_ms: u64,
        dst: &mut [u8],
    ) -> Result<Option<usize>, SyncError> {
        self.throttler
            .poll_flush_into(self.room_id, self.peer_id, now_ms, dst)
    }

    /// Handles an incoming [`SyncFrame`] from the room.
    pub fn handle_sync_frame(&mut self, frame: SyncFrame, now_ms: u64) -> Result<(), SyncError> {
        if frame.room_id != self.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.room_id,
                actual: frame.room_id,
            });
        }
        let flags = frame.flags;
        match frame.body {
            SyncBody::JoinAck {
                assigned_peer_id,
                authority_mode,
                presence_hz,
                max_presence_bytes,
                room_epoch,
                version_vector: server_vv,
            } => {
                if assigned_peer_id != self.peer_id {
                    if self.doc.version_vector().is_empty() && self.unacked_records.is_empty() {
                        self.peer_id = assigned_peer_id;
                        self.doc.rebind_local_peer(assigned_peer_id);
                    } else {
                        return Err(SyncError::PeerSpoofing {
                            session_peer: self.peer_id,
                            record_peer: assigned_peer_id,
                        });
                    }
                }
                self.authority_mode = authority_mode;
                self.presence_hz = presence_hz.max(1);
                self.room_epoch = room_epoch;
                self.doc.set_room_epoch(room_epoch);
                self.presence.clear();
                self.throttler
                    .set_interval_ms((1_000u64 / u64::from(self.presence_hz)).max(1));
                self.throttler.set_max_meta_bytes(max_presence_bytes);
                self.throttler.reset_for_join();
                self.status = RoomStatus::Connected;

                let server_seen_local = server_vv.get(self.peer_id);
                if server_seen_local > 0 {
                    self.confirm_ops_through(server_seen_local);
                }

                // Push any local offline edits missing from the server's version vector.
                self.pending_records.clear();
                let offline_delta = self.doc.delta_since_for_peer(self.peer_id, &server_vv);
                if !offline_delta.records.is_empty()
                    || self.doc.version_vector().get(self.peer_id) > server_seen_local
                {
                    self.sync_outbox.push_back(
                        SyncFrame::new(
                            self.room_id,
                            SyncBody::SyncDelta {
                                room_epoch: self.room_epoch,
                                delta: offline_delta,
                            },
                        )
                        .with_flags(SYNC_FLAG_FULL_SNAPSHOT),
                    );
                }
            }
            SyncBody::SyncDigest {
                room_epoch,
                version_vector: remote_vv,
                ..
            } => {
                if self.room_epoch != 0 && room_epoch != self.room_epoch {
                    return Err(SyncError::EpochMismatch {
                        expected: self.room_epoch,
                        actual: room_epoch,
                    });
                }
                let server_seen_local = remote_vv.get(self.peer_id);
                if server_seen_local > 0 {
                    self.confirm_ops_through(server_seen_local);
                }
                let catchup = self.doc.delta_since_for_peer(self.peer_id, &remote_vv);
                if !catchup.records.is_empty()
                    || self.doc.version_vector().get(self.peer_id) > server_seen_local
                {
                    self.sync_outbox.push_back(
                        SyncFrame::new(
                            self.room_id,
                            SyncBody::SyncDelta {
                                room_epoch: self.room_epoch,
                                delta: catchup,
                            },
                        )
                        .with_flags(SYNC_FLAG_FULL_SNAPSHOT),
                    );
                }
                if !self.doc.version_vector().dominates(&remote_vv) {
                    self.enqueue_digest_frame();
                }
            }
            SyncBody::SyncDelta { room_epoch, delta } => {
                if self.room_epoch != 0 && room_epoch != self.room_epoch {
                    return Err(SyncError::EpochMismatch {
                        expected: self.room_epoch,
                        actual: room_epoch,
                    });
                }
                let is_catchup = (flags & SYNC_FLAG_FULL_SNAPSHOT) != 0;
                let _ = self
                    .doc
                    .apply_delta_with_frontier(&delta, now_ms, is_catchup)?;
                if !self.optimistic_backups.is_empty() {
                    for rec in &delta.records {
                        let key = record_state_key(rec);
                        if self.optimistic_backups.contains_key(&key) {
                            self.mirror_remote_record_to_backup(rec);
                        }
                    }
                }
            }
            SyncBody::SyncAck { peer_id, acked_seq } => {
                if peer_id == self.peer_id {
                    self.confirm_ops_through(acked_seq);
                }
            }
            SyncBody::SyncReject {
                rejected_op,
                reason,
                detail,
            } => {
                if let Some(key) = self.rollback_rejected_op(rejected_op, now_ms) {
                    self.key_rejections.insert(key, reason);
                    if let Some(slot) = self.doc.slot_for_key(key) {
                        self.doc.mark_slot_dirty(slot);
                    }
                }
                self.rejections.push(RejectedOp {
                    op_id: rejected_op,
                    reason,
                    detail,
                });
            }
            SyncBody::JoinRoom { .. } | SyncBody::LeaveRoom { .. } => {}
        }
        Ok(())
    }

    /// Handles an incoming `PresenceFrame` payload (`Update`, `BatchSnapshot`, or `PeerLeft`).
    pub fn handle_presence_bytes(&mut self, bytes: &[u8], now_ms: u64) -> Result<usize, SyncError> {
        let view = PresenceFrameView::decode(bytes)?;
        if view.header.room_id != self.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.room_id,
                actual: view.header.room_id,
            });
        }
        let mut applied = 0usize;
        for entry in view.entries() {
            if entry.header.peer_id == self.peer_id {
                continue;
            }
            match view.header.op {
                PresenceOp::PeerLeft => {
                    if self.presence.remove_peer_at(entry.header.peer_id, now_ms) {
                        applied += 1;
                    }
                }
                PresenceOp::BatchSnapshot => {
                    let _ = self.presence.ingest_snapshot_entry(entry, now_ms)?;
                    applied += 1;
                }
                PresenceOp::Update => {
                    let _ = self.presence.ingest_update(None, entry, now_ms)?;
                    applied += 1;
                }
            }
        }
        Ok(applied)
    }

    pub(crate) fn queue_local_record(&mut self, op: OpId, rec: CrdtRecord) {
        self.key_rejections.remove(&record_state_key(&rec));
        if op.seq > 0 {
            self.pending_ops.push(op);
            self.unacked_records.push((op, rec.clone()));
        }
        if self.status == RoomStatus::Connected || self.status == RoomStatus::Syncing {
            self.pending_records.push(rec);
        }
    }
}
