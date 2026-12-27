//! Sans-I/O local-first `SyncClient` state machine combining a local [`SyncDoc`], remote
//! [`PresenceTable`], client-side 20–30 Hz [`PresenceThrottler`], optimistic delta batching,
//! lazy per-slot rollback/rebase on `SyncReject`, and reconnect `JoinRoom`/`SyncDigest` catch-up.

mod ingress;
mod ops;
mod rewind;
mod rollback;
mod text;
mod unit;

use std::collections::{BTreeMap, HashMap, VecDeque};

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, OpId, PeerId, SeqRanges, Unit};
pub use unit::MAX_UNIT_BYTES;

use crate::doc::{SlotSnapshot, SyncDoc};
use crate::error::SyncError;
use crate::handles::{RoomId, SeededKeyBuildHasher, StateKey};
use crate::people::People;
use crate::presence::{
    DEFAULT_MAX_PRESENCE_PEERS, DEFAULT_PRESENCE_HEARTBEAT_MS, DEFAULT_PRESENCE_INTERVAL_MS,
    DEFAULT_PRESENCE_TTL_MS, PresenceTable, PresenceThrottler,
};
use crate::random::{SyncRandom, random_peer_id};
use crate::room::{DEFAULT_MAX_SNAPSHOT_BYTES, OpProof};
use crate::wire::{
    AuthorityMode, PeerRole, SnapshotReassembler, SyncBody, SyncFrame, SyncRejectReason,
};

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

/// Text typed into an optimistically created block whose creation was later refused by room
/// policy, leaving the text accepted in a slot that no block references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanedText {
    /// Operation id of the refused block creation entry.
    pub block_op: OpId,
    /// Text slot key where the author's words landed.
    pub text_key: StateKey,
    /// The words that would otherwise be invisible / lost to the author.
    pub text: String,
    /// Machine-readable reason the block creation was rejected.
    pub reason: SyncRejectReason,
}

/// Maximum server provenance proofs retained per [`SyncClient`] before evicting oldest entries.
pub(crate) const MAX_CLIENT_OP_PROOFS: usize = 65_536;

/// Maximum retained bytes for server provenance proofs and signed record copies per [`SyncClient`].
pub(crate) const MAX_CLIENT_OP_PROOF_BYTES: usize = 8 * 1024 * 1024;

/// Maximum optimistic block-text watches / rejected block records retained per [`SyncClient`].
pub(crate) const MAX_WATCHED_BLOCK_TEXTS: usize = 1_024;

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
    /// Server-signed provenance proofs for remote accepted operations (`OpProof`).
    pub(crate) op_proofs: HashMap<IdSpan, OpProof>,
    /// Original server-signed records indexed by `(peer, seq, len)` so coalesced rewind offers
    /// preserve verifiable HMAC provenance.
    pub(crate) signed_records: BTreeMap<(u64, u64, u32), (CrdtRecord, OpProof)>,
    /// Receive/insertion order for FIFO lockstep eviction of `op_proofs` and `signed_records`.
    pub(crate) op_proof_order: VecDeque<IdSpan>,
    /// Tracked retained bytes across `op_proofs` and `signed_records`.
    pub(crate) op_proof_bytes: usize,
    /// Maximum proof entries retained before oldest-first eviction.
    pub(crate) max_op_proofs: usize,
    /// Maximum retained bytes across `op_proofs` and `signed_records`.
    pub(crate) max_op_proof_bytes: usize,
    /// In-flight reassembly buffer for chunked catch-up snapshots.
    pub(crate) pending_snapshot: Option<SnapshotReassembler>,
    /// Maximum total snapshot bytes this client will reassemble across chunks.
    pub(crate) max_snapshot_bytes: usize,
    /// Optimistic block creation ops mapped to their associated text slot keys.
    pub(crate) watched_block_texts: HashMap<OpId, StateKey>,
    /// Text keys whose owning block creation was refused, for orphan detection.
    pub(crate) rejected_block_texts: HashMap<StateKey, (OpId, SyncRejectReason)>,
    /// Explicit notifications for text orphaned by a refused optimistic block creation.
    pub(crate) orphaned_texts: Vec<OrphanedText>,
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

impl SyncClient {
    /// Creates an offline-ready `SyncClient` with an empty local state.
    ///
    /// It gets a [`PeerId`] of its own. That id names this local state, not a device or a person:
    /// whoever starts without the earlier state is a new peer, and the server knows that both belong
    /// to the same person ([`Self::people`]). So two states can never use the same operation ids.
    ///
    /// Fails with [`SyncError::NoRandom`] when `random` does.
    pub fn new(room_id: RoomId, random: &dyn SyncRandom) -> Result<Self, SyncError> {
        Ok(Self::with_peer_id(room_id, random_peer_id(random)?))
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
            op_proofs: HashMap::new(),
            signed_records: BTreeMap::new(),
            op_proof_order: VecDeque::new(),
            op_proof_bytes: 0,
            max_op_proofs: MAX_CLIENT_OP_PROOFS,
            max_op_proof_bytes: MAX_CLIENT_OP_PROOF_BYTES,
            pending_snapshot: None,
            max_snapshot_bytes: DEFAULT_MAX_SNAPSHOT_BYTES,
            watched_block_texts: HashMap::new(),
            rejected_block_texts: HashMap::new(),
            orphaned_texts: Vec::new(),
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

    /// Sets the maximum reassembled byte size for chunked catch-up snapshots.
    #[must_use]
    pub fn with_max_snapshot_bytes(mut self, max_bytes: usize) -> Self {
        self.max_snapshot_bytes = max_bytes.max(1024);
        self
    }

    /// Configures maximum count and retained byte budget for server provenance proofs and signed
    /// record copies (oldest entries are evicted first in FIFO receive order).
    #[must_use]
    pub fn with_op_proof_limits(mut self, max_proofs: usize, max_bytes: usize) -> Self {
        self.max_op_proofs = max_proofs;
        self.max_op_proof_bytes = max_bytes;
        self
    }

    /// Registers an optimistic block-creation operation (`block_op`) with the text slot key
    /// (`text_key`) where text for that block is written. If the room later refuses `block_op`,
    /// any text typed into `text_key` is surfaced via [`Self::orphaned_texts`] instead of being
    /// silently lost.
    pub fn watch_block_text(&mut self, block_op: OpId, text_key: StateKey) {
        if !self.watched_block_texts.contains_key(&block_op)
            && self.watched_block_texts.len() >= MAX_WATCHED_BLOCK_TEXTS
            && let Some(&oldest) = self
                .watched_block_texts
                .keys()
                .min_by_key(|op| (op.seq, op.peer.0))
        {
            self.watched_block_texts.remove(&oldest);
        }
        self.watched_block_texts.insert(block_op, text_key);
    }

    /// Records a rejected block's text key (bounded) and emits an [`OrphanedText`] notification
    /// when `text` is non-empty, updating any existing entry for `(block_op, text_key)`.
    pub(crate) fn note_rejected_block_text(
        &mut self,
        block_op: OpId,
        text_key: StateKey,
        text: String,
        reason: SyncRejectReason,
    ) {
        if !self.rejected_block_texts.contains_key(&text_key)
            && self.rejected_block_texts.len() >= MAX_WATCHED_BLOCK_TEXTS
            && let Some(&oldest_key) = self
                .rejected_block_texts
                .iter()
                .min_by_key(|(_, (op, _))| (op.seq, op.peer.0))
                .map(|(k, _)| k)
        {
            self.rejected_block_texts.remove(&oldest_key);
        }
        self.rejected_block_texts
            .insert(text_key, (block_op, reason));
        if text.is_empty() {
            return;
        }
        self.push_orphaned_text(block_op, text_key, text, reason);
    }

    fn push_orphaned_text(
        &mut self,
        block_op: OpId,
        text_key: StateKey,
        text: String,
        reason: SyncRejectReason,
    ) {
        if let Some(existing) = self
            .orphaned_texts
            .iter_mut()
            .find(|o| o.block_op == block_op && o.text_key == text_key)
        {
            existing.text = text;
            existing.reason = reason;
            return;
        }
        if self.orphaned_texts.len() >= MAX_WATCHED_BLOCK_TEXTS {
            self.orphaned_texts.remove(0);
        }
        self.orphaned_texts.push(OrphanedText {
            block_op,
            text_key,
            text,
            reason,
        });
    }

    /// Explicit notifications for text orphaned when an optimistic block creation was refused.
    #[inline]
    pub fn orphaned_texts(&self) -> &[OrphanedText] {
        &self.orphaned_texts
    }

    /// Drains and returns all pending [`OrphanedText`] notifications.
    pub fn take_orphaned_texts(&mut self) -> Vec<OrphanedText> {
        core::mem::take(&mut self.orphaned_texts)
    }

    /// Returns stored server-signed provenance proofs for remote operations.
    #[inline]
    pub fn op_proof_count(&self) -> usize {
        self.op_proofs.len()
    }

    /// Returns tracked retained bytes across stored provenance proofs and signed record copies.
    #[inline]
    pub fn op_proof_bytes(&self) -> usize {
        self.op_proof_bytes
    }

    /// Mutably accesses stored server provenance proofs (e.g. for adversarial tamper testing).
    #[doc(hidden)]
    pub fn op_proofs_mut(&mut self) -> &mut HashMap<IdSpan, OpProof> {
        &mut self.op_proofs
    }

    /// Checks whether `text_key` belongs to a previously rejected block and records an
    /// [`OrphanedText`] notification if the slot holds non-empty text.
    pub(crate) fn record_orphan_if_rejected(&mut self, text_key: StateKey) {
        let Some(&(block_op, reason)) = self.rejected_block_texts.get(&text_key) else {
            return;
        };
        let Some(text) = self.doc.read_text(text_key).map(|t| t.as_str().to_owned()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        self.push_orphaned_text(block_op, text_key, text, reason);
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
        self.pending_snapshot = None;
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
        self.pending_snapshot = None;
        self.presence.clear();
        self.pending_records.clear();
        self.sync_outbox.clear();
    }

    /// Reconnects after a network drop, clearing stale presence and resending `JoinRoom` with
    /// the current local frontier so anti-entropy catches up both local offline edits and missed
    /// remote mutations.
    pub fn on_reconnect(&mut self) {
        self.pending_snapshot = None;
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
}
