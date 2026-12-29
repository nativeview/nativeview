//! `SyncFrame` binary protocol codec (`NvWireChannel::StateSync`, `NvWireKind::CrdtDelta`).
//!
//! Layout (little-endian, strictly bounded, verified with `ByteReader::finish()`):
//! - offset 0 (1B): `version: u8` (`= 9`)
//! - offset 1 (1B): `op: SyncOp` (`1..=12`)
//! - offset 2 (2B): `flags: u16` (`FULL_SNAPSHOT = 1<<0`, `AUTHORITATIVE_OVERRIDE = 1<<1`)
//! - offset 4 (8B): `room_id: RoomId` (`XXH64`)
//! - offset 12..  : op-specific body
//!
//! The header and the whole `SyncReject` frame never change, so that two versions can at least tell
//! each other that they do not understand each other.

mod codec;
mod encode;

pub use codec::SnapshotReassembler;

use nativeview_codec::{ByteReader, NvCodec, NvDecode};
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{NvCrdtDelta, PeerId, VersionVector};

use super::reason::SyncRejectReason;
use crate::error::SyncError;
use crate::handles::{RoomId, StateKey};
use crate::people::PeopleUpdate;
use crate::room::OpProof;

/// Current `SyncFrame` wire protocol version.
pub const SYNC_FRAME_VERSION: u8 = 9;

/// Fixed 12-byte little-endian `SyncFrame` header length.
pub const SYNC_FRAME_HEADER_LEN: usize = 12;

/// Flag bit 0: delta is complete relative to [`SyncFrame::since`] rather than an incremental diff.
pub const SYNC_FLAG_FULL_SNAPSHOT: u16 = 1 << 0;

/// Flag bit 1: delta carries an authoritative server override / compensating CRDT record.
pub const SYNC_FLAG_AUTHORITATIVE_OVERRIDE: u16 = 1 << 1;

/// Flag bit 2: frame carries server-signed [`OpProof`] provenance tags.
pub const SYNC_FLAG_HAS_PROOFS: u16 = 1 << 2;

/// Flag bit 3: client `SyncDigest` explicitly confirms adoption of a full-snapshot takeover.
pub const SYNC_FLAG_TAKEOVER_ADOPTED: u16 = 1 << 3;

/// Flag bit 4: `Skipped` records in this `SyncDelta` close permanent causal gaps of a retired
/// peer, authorizing replicas to drop `TextSeq` waiting operations blocked on those sequences.
pub const SYNC_FLAG_PEER_RETIRED: u16 = 1 << 4;

/// Bitmask of all defined `SyncFrame` flags.
pub const SYNC_FLAGS_KNOWN_MASK: u16 = SYNC_FLAG_FULL_SNAPSHOT
    | SYNC_FLAG_AUTHORITATIVE_OVERRIDE
    | SYNC_FLAG_HAS_PROOFS
    | SYNC_FLAG_TAKEOVER_ADOPTED
    | SYNC_FLAG_PEER_RETIRED;

/// Maximum number of operation provenance proofs carried in one frame.
pub const MAX_FRAME_PROOFS: usize = 65_536;

/// Maximum number of chunks allowed in a single multi-frame snapshot transfer.
pub const MAX_SNAPSHOT_CHUNKS: u32 = 4_096;

/// Wire framing headroom reserved for a [`SyncBody::SnapshotChunk`] envelope so chunk payloads
/// never push an encoded chunk frame above `MAX_WIRE_BYTES`.
pub const SNAPSHOT_CHUNK_HEADER_OVERHEAD: usize = 64;

/// Maximum UTF-8 byte length of a `SyncReject` detail message.
pub const MAX_REJECT_DETAIL_BYTES: usize = 256;

/// Maximum number of character [`IdSpan`]s requested in a single [`SyncBody::RequestText`] frame.
pub const MAX_REQUEST_TEXT_SPANS: usize = 4_096;

/// `SyncFrame` operation discriminator.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum SyncOp {
    /// Client request to join a room with its current `VersionVector`.
    JoinRoom = 1,
    /// Authoritative server acknowledgment admitting a peer into a room.
    JoinAck = 2,
    /// Client notification of graceful room departure.
    LeaveRoom = 3,
    /// Anti-entropy `VersionVector` digest for catching up missed deltas.
    SyncDigest = 4,
    /// Batch of CRDT records (`NvCrdtDelta`) for state synchronization.
    SyncDelta = 5,
    /// Server confirmation acknowledging a peer's monotonic sequence frontier.
    SyncAck = 6,
    /// Server rejection of an unauthorized, malformed, or conflicted operation.
    SyncReject = 7,
    /// People of the room and their peers, as the server knows them.
    People = 8,
    /// What the receiving peer may do changed.
    AccessChanged = 9,
    /// Client offers what others wrote and the room lost.
    Offer = 10,
    /// Framed chunk of a large catch-up snapshot (`> snapshot_chunk_bytes`).
    SnapshotChunk = 11,
    /// Client request for hidden text of deleted characters (e.g. an open passage).
    RequestText = 12,
}

/// What a peer may do: asked for in `JoinRoom`, granted by the room.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvCodec)]
pub enum PeerRole {
    /// Full local-first CRDT peer that reads and mutates room state.
    #[default]
    CrdtPeer = 1,
    /// Thin native client rendered server-side via `NV02` projections.
    ThinClient = 2,
    /// Observer: the room refuses every change it makes, whatever the policy says.
    ReadOnly = 3,
}

/// Room write-authority policy negotiated in `JoinAck`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NvCodec)]
pub enum AuthorityMode {
    /// Standard local-first CRDT peer merge (peer-bound & HLC-drift-checked).
    #[default]
    CrdtPeer = 1,
    /// Server validates business rules and emits monotone compensating CRDT records on rejection.
    ServerValidated = 2,
}

/// Decoded payload variant of a [`SyncFrame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncBody {
    /// Client join handshake carrying peer id, role, and local frontier. Who the person is, the
    /// server knows from the connection ([`crate::Connection`]).
    JoinRoom {
        /// [`PeerId`] of the client's local state.
        peer_id: PeerId,
        /// Requested participation [`PeerRole`].
        role: PeerRole,
        /// Client's current causal [`VersionVector`].
        version_vector: VersionVector,
        /// Highest sequence number this local state has used. A room that knows a higher one from
        /// this peer sees that two states share one id, and refuses.
        last_seq: u64,
        /// Epoch of the room whose state this client has, `0` for none.
        room_epoch: u32,
        /// The client takes the state of the room even if that knows less than the client. Set when
        /// waiting for other server nodes did not help.
        accept_less: bool,
    },
    /// Server join acknowledgment conveying negotiated room parameters and server frontier.
    JoinAck {
        /// What the room lets this peer do; may be less than it asked for.
        role: PeerRole,
        /// Room's active [`AuthorityMode`].
        authority_mode: AuthorityMode,
        /// Target presence broadcast rate in Hz.
        presence_hz: u8,
        /// Negotiated maximum custom presence metadata byte length.
        max_presence_bytes: u16,
        /// Epoch of the room: a random number that is new whenever the server loads the room.
        room_epoch: u32,
        /// Last operation of the joining peer the room knows.
        seen: u64,
        /// Last operation of the joining peer that is safe with the server.
        acked: u64,
        /// Other peers of whom the client knows more than the room, with the last operation the
        /// room knows. Empty unless the server went on from an older copy.
        behind: Vec<(PeerId, u64)>,
        /// The client replaces its state by that of the room, which follows as a whole: the room was
        /// loaded anew, or knows less and will not learn more by itself.
        takes_over: bool,
    },
    /// Graceful client departure notice.
    LeaveRoom {
        /// Departing peer's [`PeerId`].
        peer_id: PeerId,
    },
    /// Anti-entropy frontier digest advertising known causal versions.
    SyncDigest {
        /// Peer that originated this digest.
        sender: PeerId,
        /// Room epoch associated with `version_vector`.
        room_epoch: u32,
        /// Sender's known [`VersionVector`].
        version_vector: VersionVector,
        /// Revision of the sender's [`crate::People`].
        people: u64,
    },
    /// Incremental or full-snapshot CRDT delta frame.
    SyncDelta {
        /// Room epoch associated with `delta`.
        room_epoch: u32,
        /// Encoded CRDT records and causal frontier.
        delta: NvCrdtDelta,
    },
    /// Server confirmation of accepted operations up through `acked_seq`.
    SyncAck {
        /// Peer whose operations are being acknowledged.
        peer_id: PeerId,
        /// Highest contiguous sequence number confirmed by the server.
        acked_seq: u64,
    },
    /// Server rejection of client operations triggering optimistic rollback.
    SyncReject {
        /// Rejected operations: one record, or several with consecutive ids. Sequence number `0`
        /// stands for the whole frame.
        rejected: IdSpan,
        /// Machine-readable [`SyncRejectReason`].
        reason: SyncRejectReason,
        /// Bounded human-readable diagnostic detail (`<= MAX_REJECT_DETAIL_BYTES`).
        detail: String,
    },
    /// People of the room, as the server knows them.
    People(PeopleUpdate),
    /// The server changed what the receiving peer may do.
    AccessChanged {
        /// What it may do from now on.
        role: PeerRole,
    },
    /// What others wrote and the room lost, from a client that still has it.
    Offer(NvCrdtDelta),
    /// Framed chunk of a multi-frame catch-up snapshot transfer.
    SnapshotChunk {
        /// Active room epoch of the snapshot transfer.
        room_epoch: u32,
        /// Unique transfer identifier so mid-chunk reconnects discard stale transfers.
        transfer_id: u64,
        /// 0-based index of this chunk (`0..total_chunks`).
        chunk_index: u32,
        /// Total number of chunks in this snapshot transfer (`>= 1`).
        total_chunks: u32,
        /// Total encoded byte length of the reassembled snapshot frame.
        total_bytes: u32,
        /// Raw slice of the encoded inner `SyncFrame`.
        payload: Vec<u8>,
    },
    /// Client request for hidden text of deleted character spans in one text slot.
    RequestText {
        /// Text slot key.
        key: StateKey,
        /// Character spans whose deleted text is requested.
        spans: Vec<IdSpan>,
    },
}

/// Decoded 12-byte [`SyncFrame`] header for zero-allocation room routing prior to body decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncFrameHeader {
    /// Protocol version byte (`SYNC_FRAME_VERSION`).
    pub version: u8,
    /// Frame operation discriminator.
    pub op: SyncOp,
    /// Bitmask of `SYNC_FLAG_*` flags.
    pub flags: u16,
    /// Target [`RoomId`].
    pub room_id: RoomId,
}

impl SyncFrameHeader {
    /// Decodes and validates the 12-byte header prefix from `r` with zero heap allocations.
    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, SyncError> {
        let version = r.read_u8()?;
        let raw_op = r.read_u8()?;
        if version != SYNC_FRAME_VERSION && raw_op != SyncOp::SyncReject as u8 {
            return Err(SyncError::UnsupportedVersion(version));
        }
        let op = SyncOp::from_repr(raw_op).ok_or(SyncError::InvalidOp(raw_op))?;
        let flags = r.read_u16()?;
        if (flags & !SYNC_FLAGS_KNOWN_MASK) != 0 {
            return Err(SyncError::UnknownFlags(flags));
        }
        let room_id = RoomId::decode(r)?;
        Ok(Self {
            version,
            op,
            flags,
            room_id,
        })
    }
}

/// Framed room synchronization message carried on `NvWireChannel::StateSync`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncFrame {
    /// Bitmask of `SYNC_FLAG_*` header flags.
    pub flags: u16,
    /// Target [`RoomId`].
    pub room_id: RoomId,
    /// Version the receiver of a [`SYNC_FLAG_FULL_SNAPSHOT`] delta asked from. The delta is
    /// complete only relative to it.
    pub since: VersionVector,
    /// Optional server-signed provenance proofs for accepted operations (`SYNC_FLAG_HAS_PROOFS`).
    pub proofs: Vec<OpProof>,
    /// Operation-specific decoded body.
    pub body: SyncBody,
}

impl SyncFrame {
    /// Creates a [`SyncFrame`] targeting `room_id` with zero flags.
    #[inline]
    pub fn new(room_id: RoomId, body: SyncBody) -> Self {
        Self {
            flags: 0,
            room_id,
            since: VersionVector::new(),
            proofs: Vec::new(),
            body,
        }
    }

    /// Attaches server-signed operation provenance proofs and sets [`SYNC_FLAG_HAS_PROOFS`].
    #[inline]
    pub fn with_proofs(mut self, proofs: Vec<OpProof>) -> Self {
        if !proofs.is_empty() {
            self.flags |= SYNC_FLAG_HAS_PROOFS;
            self.proofs = proofs;
        }
        self
    }

    /// Replaces this frame's `SYNC_FLAG_*` bitmask and returns `self`.
    #[inline]
    pub fn with_flags(mut self, flags: u16) -> Self {
        self.flags = flags;
        self
    }

    /// Marks a delta as complete relative to `since`.
    #[inline]
    pub fn as_catch_up(mut self, since: VersionVector) -> Self {
        self.flags |= SYNC_FLAG_FULL_SNAPSHOT;
        self.since = since;
        self
    }

    /// Returns `true` when this delta brings a document at `version` completely up to date.
    ///
    /// A document that dropped its state after it asked for the delta is not at `since` any more;
    /// it must not count operations as seen that the delta left out.
    #[inline]
    pub fn completes(&self, version: &VersionVector) -> bool {
        (self.flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 && version.dominates(&self.since)
    }

    /// Parses only the 12-byte [`SyncFrameHeader`] with zero heap allocation (e.g. for room
    /// routing before full payload decode).
    #[inline]
    pub fn decode_header(bytes: &[u8]) -> Result<SyncFrameHeader, SyncError> {
        let mut r = ByteReader::new(bytes);
        SyncFrameHeader::decode_from(&mut r)
    }
}
