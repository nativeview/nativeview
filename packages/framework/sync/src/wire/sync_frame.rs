//! `SyncFrame` binary protocol codec (`NveWireChannel::StateSync`, `NveWireKind::CrdtDelta`).
//!
//! Layout (little-endian, strictly bounded, verified with `ByteReader::finish()`):
//! - offset 0 (1B): `version: u8` (`= 1`)
//! - offset 1 (1B): `op: SyncOp` (`1..=7`)
//! - offset 2 (2B): `flags: u16` (`FULL_SNAPSHOT = 1<<0`, `AUTHORITATIVE_OVERRIDE = 1<<1`)
//! - offset 4 (8B): `room_id: RoomId` (`XXH64`)
//! - offset 12..  : op-specific body

use bytes::Bytes;
use nve_codec::{ByteReader, ByteWriter, NveCodec, NveDecode, NveEncode};
use nve_interop::crdt::{
    MAX_VV_ENTRIES, MAX_WIRE_BYTES, NveCrdtDelta, OpId, PeerId, VersionVector,
};
use nve_wire_core::{NveWireChannel, NveWireFrame, NveWireFrameRef, NveWireKind};

use crate::error::SyncError;
use crate::handles::RoomId;

/// Current `SyncFrame` wire protocol version.
pub const SYNC_FRAME_VERSION: u8 = 1;

/// Fixed 12-byte little-endian `SyncFrame` header length.
pub const SYNC_FRAME_HEADER_LEN: usize = 12;

/// Flag bit 0: delta carries a full room snapshot rather than an incremental diff.
pub const SYNC_FLAG_FULL_SNAPSHOT: u16 = 1 << 0;

/// Flag bit 1: delta carries an authoritative server override / compensating CRDT record.
pub const SYNC_FLAG_AUTHORITATIVE_OVERRIDE: u16 = 1 << 1;

/// Bitmask of all defined `SyncFrame` flags.
pub const SYNC_FLAGS_KNOWN_MASK: u16 = SYNC_FLAG_FULL_SNAPSHOT | SYNC_FLAG_AUTHORITATIVE_OVERRIDE;

/// Maximum UTF-8 byte length of a `JoinRoom` auth token.
pub const MAX_JOIN_TOKEN_BYTES: usize = 512;

/// Maximum `VersionVector` entries in `JoinRoom` / `JoinAck`.
pub const MAX_JOIN_VV_ENTRIES: usize = 4_096;

/// Maximum UTF-8 byte length of a `SyncReject` detail message.
pub const MAX_REJECT_DETAIL_BYTES: usize = 256;

/// `SyncFrame` operation discriminator.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NveCodec)]
pub enum SyncOp {
    JoinRoom = 1,
    JoinAck = 2,
    LeaveRoom = 3,
    SyncDigest = 4,
    SyncDelta = 5,
    SyncAck = 6,
    SyncReject = 7,
}

/// Client participation role negotiated during `JoinRoom`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NveCodec)]
pub enum PeerRole {
    #[default]
    CrdtPeer = 1,
    ThinClient = 2,
    ReadOnly = 3,
}

/// Room write-authority policy negotiated in `JoinAck`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, NveCodec)]
pub enum AuthorityMode {
    /// Standard local-first CRDT peer merge (peer-bound & HLC-drift-checked).
    #[default]
    CrdtPeer = 1,
    /// Server validates business rules and emits monotone compensating CRDT records on rejection.
    ServerValidated = 2,
}

/// Typed rejection cause carried in `SyncReject`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NveCodec)]
pub enum SyncRejectReason {
    Unauthorized = 1,
    InvalidSchema = 2,
    RoomFull = 3,
    RateLimited = 4,
    ConflictRejected = 5,
    ClockDriftExceeded = 6,
    RoomNotFound = 7,
}

/// Decoded payload variant of a [`SyncFrame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncBody {
    JoinRoom {
        peer_id: PeerId,
        role: PeerRole,
        token: String,
        version_vector: VersionVector,
    },
    JoinAck {
        assigned_peer_id: PeerId,
        authority_mode: AuthorityMode,
        presence_hz: u8,
        max_presence_bytes: u16,
        room_epoch: u32,
        version_vector: VersionVector,
    },
    LeaveRoom {
        peer_id: PeerId,
    },
    SyncDigest {
        sender: PeerId,
        room_epoch: u32,
        version_vector: VersionVector,
    },
    SyncDelta {
        room_epoch: u32,
        delta: NveCrdtDelta,
    },
    SyncAck {
        peer_id: PeerId,
        acked_seq: u64,
    },
    SyncReject {
        rejected_op: OpId,
        reason: SyncRejectReason,
        detail: String,
    },
}

/// Decoded 12-byte [`SyncFrame`] header for zero-allocation room routing prior to body decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncFrameHeader {
    pub version: u8,
    pub op: SyncOp,
    pub flags: u16,
    pub room_id: RoomId,
}

impl SyncFrameHeader {
    /// Decodes and validates the 12-byte header prefix from `r` with zero heap allocations.
    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, SyncError> {
        let version = r.read_u8()?;
        if version != SYNC_FRAME_VERSION {
            return Err(SyncError::UnsupportedVersion(version));
        }
        let raw_op = r.read_u8()?;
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

/// Framed room synchronization message carried on `NveWireChannel::StateSync`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncFrame {
    pub flags: u16,
    pub room_id: RoomId,
    pub body: SyncBody,
}

impl SyncFrame {
    #[inline]
    pub const fn new(room_id: RoomId, body: SyncBody) -> Self {
        Self {
            flags: 0,
            room_id,
            body,
        }
    }

    #[inline]
    pub const fn with_flags(mut self, flags: u16) -> Self {
        self.flags = flags;
        self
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
                    token,
                    version_vector,
                } => {
                    peer_id.encode(w)?;
                    w.write_u8(*role as u8);
                    w.write_u8(0); // reserved
                    if token.len() > MAX_JOIN_TOKEN_BYTES {
                        return Err(SyncError::PayloadTooLarge {
                            kind: "join_token",
                            len: token.len(),
                            max: MAX_JOIN_TOKEN_BYTES,
                        });
                    }
                    w.write_str_max(token, MAX_JOIN_TOKEN_BYTES)?;
                    encode_vv(w, version_vector, MAX_JOIN_VV_ENTRIES)?;
                    SyncOp::JoinRoom as u8
                }
                SyncBody::JoinAck {
                    assigned_peer_id,
                    authority_mode,
                    presence_hz,
                    max_presence_bytes,
                    room_epoch,
                    version_vector,
                } => {
                    assigned_peer_id.encode(w)?;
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
                } => {
                    sender.encode(w)?;
                    w.write_u32(*room_epoch);
                    encode_vv(w, version_vector, MAX_VV_ENTRIES)?;
                    SyncOp::SyncDigest as u8
                }
                SyncBody::SyncDelta { room_epoch, delta } => {
                    w.write_u32(*room_epoch);
                    let raw = delta.encode()?;
                    w.write_raw(&raw);
                    SyncOp::SyncDelta as u8
                }
                SyncBody::SyncAck { peer_id, acked_seq } => {
                    peer_id.encode(w)?;
                    w.write_u64(*acked_seq);
                    SyncOp::SyncAck as u8
                }
                SyncBody::SyncReject {
                    rejected_op,
                    reason,
                    detail,
                } => {
                    rejected_op.encode(w)?;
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

        let body = match op {
            SyncOp::JoinRoom => {
                let peer_id = PeerId::decode(&mut r)?;
                let raw_role = r.read_u8()?;
                let role = PeerRole::from_repr(raw_role).ok_or(SyncError::InvalidRole(raw_role))?;
                let reserved = r.read_u8()?;
                if reserved != 0 {
                    return Err(SyncError::NonZeroReserved(u16::from(reserved)));
                }
                let token = r.read_string(MAX_JOIN_TOKEN_BYTES)?;
                let version_vector = decode_vv(&mut r, MAX_JOIN_VV_ENTRIES)?;
                SyncBody::JoinRoom {
                    peer_id,
                    role,
                    token,
                    version_vector,
                }
            }
            SyncOp::JoinAck => {
                let assigned_peer_id = PeerId::decode(&mut r)?;
                let raw_mode = r.read_u8()?;
                let authority_mode = AuthorityMode::from_repr(raw_mode)
                    .ok_or(SyncError::InvalidAuthorityMode(raw_mode))?;
                let presence_hz = r.read_u8()?;
                let max_presence_bytes = r.read_u16()?;
                let room_epoch = r.read_u32()?;
                let version_vector = decode_vv(&mut r, MAX_JOIN_VV_ENTRIES)?;
                SyncBody::JoinAck {
                    assigned_peer_id,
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
                SyncBody::SyncDigest {
                    sender,
                    room_epoch,
                    version_vector,
                }
            }
            SyncOp::SyncDelta => {
                let room_epoch = r.read_u32()?;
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
                let delta = NveCrdtDelta::decode(raw_delta)?;
                SyncBody::SyncDelta { room_epoch, delta }
            }
            SyncOp::SyncAck => {
                let peer_id = PeerId::decode(&mut r)?;
                let acked_seq = r.read_u64()?;
                SyncBody::SyncAck { peer_id, acked_seq }
            }
            SyncOp::SyncReject => {
                let rejected_op = OpId::decode(&mut r)?;
                let raw_reason = r.read_u8()?;
                let reason = SyncRejectReason::from_repr(raw_reason)
                    .ok_or(SyncError::InvalidRejectReason(raw_reason))?;
                let reserved = r.read_u8()?;
                if reserved != 0 {
                    return Err(SyncError::NonZeroReserved(u16::from(reserved)));
                }
                let detail = r.read_string(MAX_REJECT_DETAIL_BYTES)?;
                SyncBody::SyncReject {
                    rejected_op,
                    reason,
                    detail,
                }
            }
        };

        r.finish()?;
        Ok(Self {
            flags,
            room_id,
            body,
        })
    }

    /// Wraps this [`SyncFrame`] into an `NveWireFrame` on `NveWireChannel::StateSync`.
    ///
    /// Disables the outer `XXH64` trailer for `SyncDelta` because `NveCrdtDelta` already
    /// carries its own `XXH64` checksum trailer (preventing redundant double hashing).
    pub fn to_wire_frame(&self, sequence: u32) -> Result<NveWireFrame, SyncError> {
        let payload = self.encode()?;
        let use_outer_xxh64 = !matches!(self.body, SyncBody::SyncDelta { .. });
        Ok(NveWireFrame::new(NveWireKind::CrdtDelta, sequence, payload)
            .with_channel(NveWireChannel::StateSync)
            .with_xxh64(use_outer_xxh64))
    }

    /// Decodes a [`SyncFrame`] carried inside a validated `NveWireFrameRef`.
    pub fn from_wire_frame(
        wire: NveWireFrameRef<'_>,
        max_delta_bytes: usize,
    ) -> Result<Self, SyncError> {
        if wire.header.channel != NveWireChannel::StateSync
            || wire.header.kind != NveWireKind::CrdtDelta
        {
            return Err(SyncError::InvalidValue(
                "expected NveWireChannel::StateSync + NveWireKind::CrdtDelta",
            ));
        }
        Self::decode(wire.payload, max_delta_bytes)
    }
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
