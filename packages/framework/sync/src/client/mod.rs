//! Sans-I/O local-first `SyncClient` state machine combining a local [`SyncDoc`], remote
//! [`PresenceTable`], client-side 20–30 Hz [`PresenceThrottler`], optimistic delta batching,
//! lazy per-slot rollback/rebase on `SyncReject`, and reconnect `JoinRoom`/`SyncDigest` catch-up.

mod ingress;
mod rewind;
mod rollback;
mod text;
mod unit;

use std::collections::{HashMap, VecDeque};

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, PeerId, SeqRanges, Unit, VersionVector};
pub use unit::MAX_UNIT_BYTES;

use crate::doc::{SlotSnapshot, SyncDoc, record_state_key};
use crate::error::SyncError;
use crate::handles::{RoomId, SeededKeyBuildHasher, StateKey};
use crate::people::People;
use crate::presence::{
    DEFAULT_MAX_PRESENCE_PEERS, DEFAULT_PRESENCE_HEARTBEAT_MS, DEFAULT_PRESENCE_INTERVAL_MS,
    DEFAULT_PRESENCE_TTL_MS, PresenceTable, PresenceThrottler,
};
use crate::value::SyncValue;
use crate::wire::{AuthorityMode, PeerRole, SyncBody, SyncFrame, SyncRejectReason};

/// Connection lifecycle state of a [`SyncClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomStatus {
    /// Disconnected; local CRDT writes remain enabled and queue for reconnect catch-up.
    Offline,
    /// `JoinRoom` sent; waiting for server `JoinAck`.
    Connecting,
    /// Catch-up delta synchronization is in progress.
    Syncing,
    /// Joined and synchronized with the authoritative room.
    Connected,
    /// The room does not take this client ([`SyncClient::join_refusal`]). Local writes stay enabled
    /// and reach the room if a later join succeeds.
    Refused,
}

/// Recorded rejection reported by the server via `SyncReject`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedOp {
    /// Rejected local operations: one record, or several with consecutive ids.
    pub ops: IdSpan,
    /// Machine-readable rejection cause.
    pub reason: SyncRejectReason,
    /// Human-readable server diagnostic message.
    pub detail: String,
}

/// Sans-I/O local-first multiplayer client state machine.
pub struct SyncClient {
    pub(crate) room_id: RoomId,
    pub(crate) peer_id: PeerId,
    /// Role to ask for.
    pub(crate) requested: PeerRole,
    /// Role the room granted.
    pub(crate) role: PeerRole,
    pub(crate) people: People,
    pub(crate) status: RoomStatus,
    pub(crate) doc: SyncDoc,
    pub(crate) presence: PresenceTable,
    pub(crate) throttler: PresenceThrottler,
    pub(crate) pending_records: Vec<CrdtRecord>,
    /// Local records without a verdict from the room, oldest first.
    pub(crate) unacked_records: Vec<CrdtRecord>,
    /// Why the room did not take this client.
    pub(crate) join_refusal: Option<RejectedOp>,
    /// A delta overtook the acknowledgement of joining and was dropped.
    pub(crate) missed_delta: bool,
    /// The room knows less than this client.
    pub(crate) behind: Option<rewind::Behind>,
    /// What others wrote and the room lost.
    pub(crate) set_aside: Vec<CrdtRecord>,
    /// Which of them belong together.
    pub(crate) set_aside_units: Vec<Unit>,
    /// When to try again to join a room that could not take this client, and how long the pause
    /// before that is.
    pub(crate) retry: Option<(u64, u64)>,
    /// Refused text operations nobody has asked for yet.
    pub(crate) refused: Vec<IdSpan>,
    /// Highest own operation that is safe with the server.
    pub(crate) judged_through: u64,
    /// Highest own operation that was ever handed to the transport.
    pub(crate) sent_through: u64,
    /// Own operations that were refused and taken back.
    pub(crate) retracted_ops: SeqRanges,
    pub(crate) optimistic_backups: HashMap<StateKey, Option<SlotSnapshot>, SeededKeyBuildHasher>,
    pub(crate) sync_outbox: VecDeque<SyncFrame>,
    pub(crate) rejections: Vec<RejectedOp>,
    pub(crate) key_rejections: HashMap<StateKey, SyncRejectReason, SeededKeyBuildHasher>,
    pub(crate) authority_mode: AuthorityMode,
    pub(crate) room_epoch: u32,
    pub(crate) presence_hz: u8,
    /// Epoch whose state this client has. Behind [`Self::room_epoch`] while it still waits for the
    /// state of a room that knows less.
    pub(crate) state_epoch: u32,
    /// First operation of the unit that is being written.
    pub(crate) open_unit: Option<u64>,
}

/// First pause before joining again.
const FIRST_RETRY_MS: u64 = 1_000;
/// Longest pause before joining again.
const LONGEST_RETRY_MS: u64 = 30_000;

/// Draws an id for a new local state, outside the ids a server uses for itself.
fn random_peer_id() -> PeerId {
    loop {
        let id = PeerId::new(crate::entropy::random_u64());
        if id != PeerId::SEED && !crate::room::is_reserved_server_peer(id) {
            return id;
        }
    }
}

impl SyncClient {
    /// Creates an offline-ready `SyncClient` with an empty local state.
    ///
    /// It gets a [`PeerId`] of its own. That id names this local state, not a device or a person:
    /// whoever starts without the earlier state is a new peer, and the server knows that both belong
    /// to the same person ([`Self::people`]). So two states can never use the same operation ids.
    pub fn new(room_id: RoomId) -> Self {
        Self::with_peer_id(room_id, random_peer_id())
    }

    /// Creates a client with a chosen id, for tests that have to come out the same every time.
    ///
    /// **Never use this in an app.** Two states with one id give the same ids to different
    /// operations, and text of one turns up in the place of text of the other.
    pub fn with_peer_id(room_id: RoomId, peer_id: PeerId) -> Self {
        let role = PeerRole::CrdtPeer;
        Self {
            room_id,
            peer_id,
            requested: role,
            role,
            people: People::default(),
            status: RoomStatus::Offline,
            doc: SyncDoc::new(peer_id),
            presence: PresenceTable::new(DEFAULT_MAX_PRESENCE_PEERS, DEFAULT_PRESENCE_TTL_MS),
            throttler: PresenceThrottler::new(
                DEFAULT_PRESENCE_INTERVAL_MS,
                DEFAULT_PRESENCE_HEARTBEAT_MS,
            ),
            pending_records: Vec::new(),
            unacked_records: Vec::new(),
            join_refusal: None,
            missed_delta: false,
            behind: None,
            set_aside: Vec::new(),
            set_aside_units: Vec::new(),
            retry: None,
            refused: Vec::new(),
            judged_through: 0,
            sent_through: 0,
            retracted_ops: SeqRanges::new(),
            optimistic_backups: HashMap::with_hasher(SeededKeyBuildHasher::new_random()),
            sync_outbox: VecDeque::new(),
            rejections: Vec::new(),
            key_rejections: HashMap::with_hasher(SeededKeyBuildHasher::new_random()),
            authority_mode: AuthorityMode::CrdtPeer,
            room_epoch: 0,
            presence_hz: 30,
            state_epoch: 0,
            open_unit: None,
        }
    }

    /// Asks for `role` instead of [`PeerRole::CrdtPeer`]. The room decides ([`Self::role`]).
    #[must_use]
    pub fn with_role(mut self, role: PeerRole) -> Self {
        (self.requested, self.role) = (role, role);
        self
    }

    /// Sets how many peers this client shows and after how long without a sign it drops one.
    #[must_use]
    pub fn with_presence_limits(mut self, max_peers: usize, ttl_ms: u64) -> Self {
        self.presence = PresenceTable::new(max_peers, ttl_ms);
        self
    }

    /// Returns the target [`RoomId`].
    #[inline]
    pub const fn room_id(&self) -> RoomId {
        self.room_id
    }

    /// Returns the [`PeerId`] of this local state, the author of everything written here.
    #[inline]
    pub const fn peer_id(&self) -> PeerId {
        self.peer_id
    }

    /// What this client may do. The room decides when it joins and can change it at any time; edits
    /// of a [`PeerRole::ReadOnly`] client are refused and taken back.
    #[inline]
    pub const fn role(&self) -> PeerRole {
        self.role
    }

    /// Returns the current [`RoomStatus`].
    #[inline]
    pub const fn status(&self) -> RoomStatus {
        self.status
    }

    /// Why the room does not take this client, while [`Self::status`] is [`RoomStatus::Refused`].
    #[inline]
    pub const fn join_refusal(&self) -> Option<&RejectedOp> {
        self.join_refusal.as_ref()
    }

    /// The people of this room and their peers, as the server knows them. Names the author of any
    /// piece of text, also when they left long ago.
    #[inline]
    pub const fn people(&self) -> &People {
        &self.people
    }

    /// Returns the room's negotiated [`AuthorityMode`].
    #[inline]
    pub const fn authority_mode(&self) -> AuthorityMode {
        self.authority_mode
    }

    /// Returns the latest room epoch received in `JoinAck`.
    #[inline]
    pub const fn room_epoch(&self) -> u32 {
        self.room_epoch
    }

    /// Returns the room-negotiated presence publish rate in Hz.
    #[inline]
    pub const fn presence_hz(&self) -> u8 {
        self.presence_hz
    }

    /// Returns a shared reference to the local [`SyncDoc`].
    #[inline]
    pub const fn doc(&self) -> &SyncDoc {
        &self.doc
    }

    /// Returns a mutable reference to the local [`SyncDoc`].
    #[inline]
    pub fn doc_mut(&mut self) -> &mut SyncDoc {
        &mut self.doc
    }

    /// Returns a shared reference to the remote [`PresenceTable`].
    #[inline]
    pub const fn presence(&self) -> &PresenceTable {
        &self.presence
    }

    /// Returns a mutable reference to the remote [`PresenceTable`].
    #[inline]
    pub fn presence_mut(&mut self) -> &mut PresenceTable {
        &mut self.presence
    }

    /// Returns a shared reference to the local [`PresenceThrottler`].
    #[inline]
    pub const fn throttler(&self) -> &PresenceThrottler {
        &self.throttler
    }

    /// Returns a mutable reference to the local [`PresenceThrottler`].
    #[inline]
    pub fn throttler_mut(&mut self) -> &mut PresenceThrottler {
        &mut self.throttler
    }

    /// Returns the number of local optimistic records awaiting server `SyncAck`.
    #[inline]
    pub fn pending_ack_count(&self) -> usize {
        self.unacked_records.len()
    }

    /// Returns all [`RejectedOp`] records received from the server since the last clear.
    #[inline]
    pub fn rejections(&self) -> &[RejectedOp] {
        &self.rejections
    }

    /// Clears recorded server rejections and per-key rejection states.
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
        self.join_refusal = None;
        self.behind = None;
        self.send_join(false);
    }

    fn send_join(&mut self, accept_less: bool) {
        self.people.expect_all();
        self.sync_outbox.push_back(SyncFrame::new(
            self.room_id,
            SyncBody::JoinRoom {
                peer_id: self.peer_id,
                role: self.requested,
                version_vector: self.doc.reported_version(),
                last_seq: self.doc.last_local_seq(),
                room_epoch: self.state_epoch,
                accept_less,
            },
        ));
    }

    /// Does what is due at `now_ms`: tries again to join a room that could not take this client for
    /// a reason that passes ([`SyncRejectReason::is_temporary`]), with growing pauses. Transports
    /// call it regularly.
    pub fn tick(&mut self, now_ms: u64) {
        if self.status == RoomStatus::Refused
            && let Some((at, _)) = self.retry
            && now_ms >= at
        {
            self.connect();
        }
        self.look_again(now_ms);
    }

    /// Plans the next attempt after a refusal that passes.
    fn plan_retry(&mut self, reason: SyncRejectReason, now_ms: u64) {
        let pause = self.retry.map_or(FIRST_RETRY_MS, |(_, pause)| {
            pause.saturating_mul(2).min(LONGEST_RETRY_MS)
        });
        // Clients that were turned away together should not all come back together.
        let spread = self.peer_id.as_u64() % (pause / 4);
        self.retry = reason
            .is_temporary()
            .then(|| (now_ms.saturating_add(pause + spread), pause));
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
        self.behind = None;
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
            self.queue_local_record(rec);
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
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local RGA list append.
    pub fn rga_push<T: SyncValue>(&mut self, key: StateKey, value: &T) -> Result<OpId, SyncError> {
        let (op, rec) = self.mutate_optimistic(key, |d| d.rga_push(key, value))?;
        self.queue_local_record(rec);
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
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local RGA delete.
    pub fn rga_delete(&mut self, key: StateKey, target_id: OpId) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.rga_delete(key, target_id))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `PnCounter` increment.
    pub fn pn_increment(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.pn_increment(key, delta))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `PnCounter` decrement.
    pub fn pn_decrement(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.pn_decrement(key, delta))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `GCounter` increment.
    pub fn gcounter_increment(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.gcounter_increment(key, delta))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `OrSet<u64>` add.
    pub fn orset_add_u64(&mut self, namespace: u16, elem: u64) -> Result<OpId, SyncError> {
        let key = StateKey::orset(namespace);
        let (op, rec) = self.mutate_optimistic(key, |d| d.orset_add_u64(namespace, elem))?;
        self.queue_local_record(rec);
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
        self.queue_local_record(rec);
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
        if self.behind.is_some()
            || self.open_unit.is_some()
            || self.pending_records.is_empty()
            || (self.status != RoomStatus::Connected && self.status != RoomStatus::Syncing)
        {
            return;
        }
        let records = self.seal_pending();
        let mut vv = VersionVector::new();
        for rec in &records {
            vv.observe(rec.op_ids().last());
        }
        self.sent_through = self.sent_through.max(vv.get(self.peer_id));
        let units = self.doc.units.among(&records);
        let delta = NvCrdtDelta::new(self.peer_id, vv, records).with_units(units);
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
    ///
    /// Others get it unchecked, as something this client says about itself. Who it is, they learn
    /// from [`Self::people`].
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
        if self.status == RoomStatus::Refused {
            return Ok(None);
        }
        self.throttler
            .poll_flush_into(self.room_id, self.peer_id, now_ms, dst)
    }

    /// Queues a local record for the room. Text that continues the last unsent record joins it, so
    /// a paragraph typed offline is one record instead of one per keystroke.
    pub(crate) fn queue_local_record(&mut self, rec: CrdtRecord) {
        if let Some(key) = record_state_key(&rec) {
            self.key_rejections.remove(&key);
        }
        let online = self.status == RoomStatus::Connected || self.status == RoomStatus::Syncing;
        // Everything not sent yet is still open for more: the queue while online, all of it offline.
        let open = !online || !self.pending_records.is_empty();
        let last = self.unacked_records.last().map(|last| last.op_ids().last());
        let joined = open
            && last.is_some_and(|last| self.can_join(last, rec.op_ids().id))
            && self
                .unacked_records
                .last_mut()
                .is_some_and(|last| join_text(last, &rec));
        if joined {
            if let Some(last) = self.pending_records.last_mut() {
                join_text(last, &rec);
            }
            return;
        }
        if online {
            self.pending_records.push(rec.clone());
        }
        self.unacked_records.push(rec);
    }
}

/// Appends the text operation `next` to `last` when both are one run of typing or deleting.
fn join_text(last: &mut CrdtRecord, next: &CrdtRecord) -> bool {
    match (last, next) {
        (
            CrdtRecord::Text {
                namespace,
                text_id,
                op,
            },
            CrdtRecord::Text {
                namespace: next_namespace,
                text_id: next_id,
                op: next,
            },
        ) => namespace == next_namespace && text_id == next_id && op.try_append(next),
        _ => false,
    }
}
