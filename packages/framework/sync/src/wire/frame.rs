//! `SyncFrame` binary protocol codec (`NvWireChannel::StateSync`, `NvWireKind::CrdtDelta`).
//!
//! Layout (little-endian, strictly bounded, verified with `ByteReader::finish()`):
//! - offset 0 (1B): `version: u8` (`= 5`)
//! - offset 1 (1B): `op: SyncOp` (`1..=9`)
//! - offset 2 (2B): `flags: u16` (`FULL_SNAPSHOT = 1<<0`, `AUTHORITATIVE_OVERRIDE = 1<<1`)
//! - offset 4 (8B): `room_id: RoomId` (`XXH64`)
//! - offset 12..  : op-specific body
//!
//! The header and the whole `SyncReject` frame never change, so that two versions can at least tell
//! each other that they do not understand each other.

use bytes::Bytes;
use nativeview_codec::{ByteReader, ByteWriter, NvCodec, NvDecode, NvEncode};
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{
    MAX_VV_ENTRIES, MAX_WIRE_BYTES, NvCrdtDelta, OpId, PeerId, VersionVector,
};
use nativeview_wire_core::{NvWireChannel, NvWireFrame, NvWireFrameRef, NvWireKind};

use super::people::{decode_people, encode_people};
use crate::error::SyncError;
use crate::handles::RoomId;
use crate::people::PeopleUpdate;

/// Current `SyncFrame` wire protocol version.
pub const SYNC_FRAME_VERSION: u8 = 5;

/// Fixed 12-byte little-endian `SyncFrame` header length.
pub const SYNC_FRAME_HEADER_LEN: usize = 12;

/// Flag bit 0: delta is complete relative to [`SyncFrame::since`] rather than an incremental diff.
pub const SYNC_FLAG_FULL_SNAPSHOT: u16 = 1 << 0;

/// Flag bit 1: delta carries an authoritative server override / compensating CRDT record.
pub const SYNC_FLAG_AUTHORITATIVE_OVERRIDE: u16 = 1 << 1;

/// Bitmask of all defined `SyncFrame` flags.
pub const SYNC_FLAGS_KNOWN_MASK: u16 = SYNC_FLAG_FULL_SNAPSHOT | SYNC_FLAG_AUTHORITATIVE_OVERRIDE;

/// Maximum `VersionVector` entries in `JoinRoom` / `JoinAck`.
pub const MAX_JOIN_VV_ENTRIES: usize = 4_096;

/// Maximum UTF-8 byte length of a `SyncReject` detail message.
pub const MAX_REJECT_DETAIL_BYTES: usize = 256;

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

/// Typed rejection cause carried in `SyncReject`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum SyncRejectReason {
    /// Caller lacks permission to join or perform the requested mutation.
    Unauthorized = 1,
    /// Record payload or slot kind violated the room's schema.
    InvalidSchema = 2,
    /// Room has reached its configured `max_peers` limit.
    RoomFull = 3,
    /// Peer exceeded room mutation or frame rate limits.
    RateLimited = 4,
    /// Business-rule conflict rejected under `AuthorityMode::ServerValidated`.
    ConflictRejected = 5,
    /// Record HLC physical timestamp exceeded allowed server clock drift.
    ClockDriftExceeded = 6,
    /// Target room does not exist on the server.
    RoomNotFound = 7,
    /// The other side speaks another protocol version ([`SYNC_FRAME_VERSION`]).
    UnsupportedVersion = 8,
    /// The server took away the access this client had. Always about the whole client.
    AccessRevoked = 9,
    /// The [`PeerId`] belongs to another person, or another connection uses it now. Always about the
    /// whole client. With another peer id the client can join.
    PeerIdTaken = 10,
}

impl SyncRejectReason {
    /// Whether this ends a membership, instead of refusing a single frame or operation.
    pub(crate) const fn ends_membership(self) -> bool {
        matches!(self, Self::AccessRevoked | Self::PeerIdTaken)
    }
}

/// Decoded payload variant of a [`SyncFrame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncBody {
    /// Client join handshake carrying peer id, role, and local frontier. Who the person is, the
    /// server knows from the connection ([`crate::Connection`]).
    JoinRoom {
        /// Client's proposed or resumed [`PeerId`].
        peer_id: PeerId,
        /// Requested participation [`PeerRole`].
        role: PeerRole,
        /// Client's current causal [`VersionVector`].
        version_vector: VersionVector,
        /// Highest sequence number this client has ever sent (`0` for one that starts anew). A room
        /// that knows a higher one from this peer sees that the peer lost its local state.
        last_seq: u64,
    },
    /// Server join acknowledgment conveying negotiated room parameters and server frontier.
    JoinAck {
        /// Server-confirmed or assigned [`PeerId`].
        assigned_peer_id: PeerId,
        /// What the room lets this peer do; may be less than it asked for.
        role: PeerRole,
        /// Room's active [`AuthorityMode`].
        authority_mode: AuthorityMode,
        /// Target presence broadcast rate in Hz.
        presence_hz: u8,
        /// Negotiated maximum custom presence metadata byte length.
        max_presence_bytes: u16,
        /// Active monotonic room epoch.
        room_epoch: u32,
        /// Server's current causal [`VersionVector`].
        version_vector: VersionVector,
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
            body,
        }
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

    /// Encodes the frame into a freshly allocated `Vec<u8>`.
    pub fn encode(&self) -> Result<Vec<u8>, SyncError> {
        let mut out = Vec::with_capacity(64);
        self.encode_into(&mut out)?;
        Ok(out)
    }

    /// Encodes the frame into ref-counted [`Bytes`] for zero-copy multi-peer fan-out.
    pub fn encode_bytes(&self) -> Result<Bytes, SyncError> {
        self.encode().map(Bytes::from)
    }

    /// Encodes the frame into `out`, clearing any previous contents while preserving capacity.
    pub fn encode_into(&self, out: &mut Vec<u8>) -> Result<(), SyncError> {
        if (self.flags & !SYNC_FLAGS_KNOWN_MASK) != 0 {
            return Err(SyncError::UnknownFlags(self.flags));
        }
        out.clear();
        ByteWriter::with_buf(out, |w| {
            w.write_u8(SYNC_FRAME_VERSION);
            w.write_u8(0); // patched with op byte below
            w.write_u16(self.flags);
            self.room_id.encode(w)?;
            let op_byte: u8 = match &self.body {
                SyncBody::JoinRoom {
                    peer_id,
                    role,
                    version_vector,
                    last_seq,
                } => {
                    peer_id.encode(w)?;
                    w.write_u8(*role as u8);
                    w.write_u8(0); // reserved
                    encode_vv(w, version_vector, MAX_JOIN_VV_ENTRIES)?;
                    w.write_u64(*last_seq);
                    SyncOp::JoinRoom as u8
                }
                SyncBody::JoinAck {
                    assigned_peer_id,
                    role,
                    authority_mode,
                    presence_hz,
                    max_presence_bytes,
                    room_epoch,
                    version_vector,
                } => {
                    assigned_peer_id.encode(w)?;
                    w.write_u8(*role as u8);
                    w.write_u8(*authority_mode as u8);
                    w.write_u8(*presence_hz);
                    w.write_u16(*max_presence_bytes);
                    w.write_u32(*room_epoch);
                    encode_vv(w, version_vector, MAX_JOIN_VV_ENTRIES)?;
                    SyncOp::JoinAck as u8
                }
                SyncBody::LeaveRoom { peer_id } => {
                    peer_id.encode(w)?;
                    SyncOp::LeaveRoom as u8
                }
                SyncBody::SyncDigest {
                    sender,
                    room_epoch,
                    version_vector,
                    people,
                } => {
                    sender.encode(w)?;
                    w.write_u32(*room_epoch);
                    encode_vv(w, version_vector, MAX_VV_ENTRIES)?;
                    w.write_u64(*people);
                    SyncOp::SyncDigest as u8
                }
                SyncBody::SyncDelta { room_epoch, delta } => {
                    w.write_u32(*room_epoch);
                    if (self.flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 {
                        encode_vv(w, &self.since, MAX_VV_ENTRIES)?;
                    }
                    delta.encode_into_writer(w)?;
                    SyncOp::SyncDelta as u8
                }
                SyncBody::SyncAck { peer_id, acked_seq } => {
                    peer_id.encode(w)?;
                    w.write_u64(*acked_seq);
                    SyncOp::SyncAck as u8
                }
                SyncBody::SyncReject {
                    rejected,
                    reason,
                    detail,
                } => {
                    rejected.id.encode(w)?;
                    w.write_u32(rejected.len);
                    w.write_u8(*reason as u8);
                    w.write_u8(0); // reserved
                    if detail.len() > MAX_REJECT_DETAIL_BYTES {
                        return Err(SyncError::PayloadTooLarge {
                            kind: "reject_detail",
                            len: detail.len(),
                            max: MAX_REJECT_DETAIL_BYTES,
                        });
                    }
                    w.write_str_max(detail, MAX_REJECT_DETAIL_BYTES)?;
                    SyncOp::SyncReject as u8
                }
                SyncBody::People(update) => {
                    encode_people(w, update)?;
                    SyncOp::People as u8
                }
                SyncBody::AccessChanged { role } => {
                    w.write_u8(*role as u8);
                    SyncOp::AccessChanged as u8
                }
            };
            w.as_mut_slice()[1] = op_byte;
            Ok(())
        })
    }

    /// Decodes and validates a [`SyncFrame`] from raw payload bytes, enforcing `max_delta_bytes`
    /// (`<= MAX_WIRE_BYTES`) and verifying exact trailing-byte exhaustion via `ByteReader::finish()`.
    pub fn decode(bytes: &[u8], max_delta_bytes: usize) -> Result<Self, SyncError> {
        let mut r = ByteReader::new(bytes);
        let header = SyncFrameHeader::decode_from(&mut r)?;
        let op = header.op;
        let flags = header.flags;
        let room_id = header.room_id;

        let mut since = VersionVector::new();
        let body = match op {
            SyncOp::JoinRoom => {
                let peer_id = PeerId::decode(&mut r)?;
                let role = decode_role(&mut r)?;
                let reserved = r.read_u8()?;
                if reserved != 0 {
                    return Err(SyncError::NonZeroReserved(u16::from(reserved)));
                }
                let version_vector = decode_vv(&mut r, MAX_JOIN_VV_ENTRIES)?;
                let last_seq = r.read_u64()?;
                SyncBody::JoinRoom {
                    peer_id,
                    role,
                    version_vector,
                    last_seq,
                }
            }
            SyncOp::JoinAck => {
                let assigned_peer_id = PeerId::decode(&mut r)?;
                let role = decode_role(&mut r)?;
                let raw_mode = r.read_u8()?;
                let authority_mode = AuthorityMode::from_repr(raw_mode)
                    .ok_or(SyncError::InvalidAuthorityMode(raw_mode))?;
                let presence_hz = r.read_u8()?;
                let max_presence_bytes = r.read_u16()?;
                let room_epoch = r.read_u32()?;
                let version_vector = decode_vv(&mut r, MAX_JOIN_VV_ENTRIES)?;
                SyncBody::JoinAck {
                    assigned_peer_id,
                    role,
                    authority_mode,
                    presence_hz,
                    max_presence_bytes,
                    room_epoch,
                    version_vector,
                }
            }
            SyncOp::LeaveRoom => {
                let peer_id = PeerId::decode(&mut r)?;
                SyncBody::LeaveRoom { peer_id }
            }
            SyncOp::SyncDigest => {
                let sender = PeerId::decode(&mut r)?;
                let room_epoch = r.read_u32()?;
                let version_vector = decode_vv(&mut r, MAX_VV_ENTRIES)?;
                let people = r.read_u64()?;
                SyncBody::SyncDigest {
                    sender,
                    room_epoch,
                    version_vector,
                    people,
                }
            }
            SyncOp::SyncDelta => {
                let room_epoch = r.read_u32()?;
                if (flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 {
                    since = decode_vv(&mut r, MAX_VV_ENTRIES)?;
                }
                let cap = max_delta_bytes.min(MAX_WIRE_BYTES);
                let rem = r.remaining();
                if rem > cap {
                    return Err(SyncError::PayloadTooLarge {
                        kind: "sync_delta",
                        len: rem,
                        max: cap,
                    });
                }
                let raw_delta = r.read_exact(rem)?;
                let delta = NvCrdtDelta::decode(raw_delta)?;
                SyncBody::SyncDelta { room_epoch, delta }
            }
            SyncOp::SyncAck => {
                let peer_id = PeerId::decode(&mut r)?;
                let acked_seq = r.read_u64()?;
                SyncBody::SyncAck { peer_id, acked_seq }
            }
            SyncOp::SyncReject => {
                let rejected = IdSpan::new(OpId::decode(&mut r)?, r.read_u32()?);
                let end = rejected.id.seq.checked_add(u64::from(rejected.len));
                if rejected.len == 0 || end.is_none() {
                    return Err(SyncError::InvalidValue("rejected id span is invalid"));
                }
                let raw_reason = r.read_u8()?;
                // A newer version may have reasons this one does not know.
                let foreign = (header.version != SYNC_FRAME_VERSION)
                    .then_some(SyncRejectReason::UnsupportedVersion);
                let reason = SyncRejectReason::from_repr(raw_reason)
                    .or(foreign)
                    .ok_or(SyncError::InvalidRejectReason(raw_reason))?;
                let reserved = r.read_u8()?;
                if reserved != 0 {
                    return Err(SyncError::NonZeroReserved(u16::from(reserved)));
                }
                let detail = r.read_string(MAX_REJECT_DETAIL_BYTES)?;
                SyncBody::SyncReject {
                    rejected,
                    reason,
                    detail,
                }
            }
            SyncOp::People => SyncBody::People(decode_people(&mut r)?),
            SyncOp::AccessChanged => SyncBody::AccessChanged {
                role: decode_role(&mut r)?,
            },
        };

        r.finish()?;
        Ok(Self {
            flags,
            room_id,
            since,
            body,
        })
    }

    /// Encodes the refusal of `join`, a frame this side may not be able to read. The answer is in the
    /// version of the client. `None` when it is no join: only those are answered, or two sides could
    /// go on refusing each other's refusals.
    pub fn refuse_join(join: &[u8], reason: SyncRejectReason) -> Option<Vec<u8>> {
        let (&version, &op) = (join.first()?, join.get(1)?);
        if op != SyncOp::JoinRoom as u8 {
            return None;
        }
        let mut room = ByteReader::new(join.get(4..SYNC_FRAME_HEADER_LEN)?);
        let detail = match reason {
            SyncRejectReason::UnsupportedVersion => format!(
                "the room speaks protocol version {SYNC_FRAME_VERSION}, the client {version}"
            ),
            _ => String::new(),
        };
        let refusal = SyncBody::SyncReject {
            rejected: IdSpan::new(OpId::ZERO, 1),
            reason,
            detail,
        };
        let frame = Self::new(RoomId::decode(&mut room).ok()?, refusal);
        let mut bytes = frame.encode().ok()?;
        bytes[0] = version;
        Some(bytes)
    }

    /// Wraps this [`SyncFrame`] into an `NvWireFrame` on `NvWireChannel::StateSync`.
    ///
    /// Disables the outer `XXH64` trailer for `SyncDelta` because `NvCrdtDelta` already
    /// carries its own `XXH64` checksum trailer (preventing redundant double hashing).
    pub fn to_wire_frame(&self, sequence: u32) -> Result<NvWireFrame, SyncError> {
        let payload = self.encode()?;
        let use_outer_xxh64 = !matches!(self.body, SyncBody::SyncDelta { .. });
        Ok(NvWireFrame::new(NvWireKind::CrdtDelta, sequence, payload)
            .with_channel(NvWireChannel::StateSync)
            .with_xxh64(use_outer_xxh64))
    }

    /// Decodes a [`SyncFrame`] carried inside a validated `NvWireFrameRef`.
    pub fn from_wire_frame(
        wire: NvWireFrameRef<'_>,
        max_delta_bytes: usize,
    ) -> Result<Self, SyncError> {
        if wire.header.channel != NvWireChannel::StateSync
            || wire.header.kind != NvWireKind::CrdtDelta
        {
            return Err(SyncError::InvalidValue(
                "expected NvWireChannel::StateSync + NvWireKind::CrdtDelta",
            ));
        }
        Self::decode(wire.payload, max_delta_bytes)
    }
}

fn decode_role(r: &mut ByteReader<'_>) -> Result<PeerRole, SyncError> {
    let raw = r.read_u8()?;
    PeerRole::from_repr(raw).ok_or(SyncError::InvalidRole(raw))
}

fn encode_vv(w: &mut ByteWriter, vv: &VersionVector, max_entries: usize) -> Result<(), SyncError> {
    if vv.len() > max_entries {
        return Err(SyncError::PayloadTooLarge {
            kind: "version_vector",
            len: vv.len(),
            max: max_entries,
        });
    }
    w.write_len_max(vv.len(), max_entries)?;
    for (peer, seq) in vv.iter() {
        peer.encode(w)?;
        w.write_u64(seq);
    }
    Ok(())
}

fn decode_vv(r: &mut ByteReader<'_>, max_entries: usize) -> Result<VersionVector, SyncError> {
    let count = r.read_len(max_entries, 16)?;
    let mut vv = VersionVector::new();
    for _ in 0..count {
        let peer = PeerId::decode(r)?;
        let seq = r.read_u64()?;
        vv.set_max(peer, seq);
    }
    Ok(vv)
}
