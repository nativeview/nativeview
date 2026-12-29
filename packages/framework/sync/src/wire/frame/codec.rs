//! Decoding and `NvWireFrame` bridge methods split out of [`super`].

use nativeview_codec::{ByteReader, NvDecode};
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{MAX_VV_ENTRIES, MAX_WIRE_BYTES, NvCrdtDelta, OpId, PeerId, VersionVector};
use nativeview_wire_core::{NvWireChannel, NvWireFrame, NvWireFrameRef, NvWireKind};

use super::super::{SyncRejectReason, decode_people};
use super::{
    AuthorityMode, MAX_FRAME_PROOFS, MAX_REJECT_DETAIL_BYTES, MAX_REQUEST_TEXT_SPANS,
    MAX_SNAPSHOT_CHUNKS, PeerRole, SYNC_FLAG_FULL_SNAPSHOT, SYNC_FLAG_HAS_PROOFS,
    SYNC_FRAME_HEADER_LEN, SYNC_FRAME_VERSION, SyncBody, SyncFrame, SyncFrameHeader, SyncOp,
};
use crate::error::SyncError;
use crate::handles::{RoomId, StateKey};
use crate::room::OpProof;

/// Shared bounded reassembly buffer for multi-chunk [`SyncBody::SnapshotChunk`] transfers,
/// reused by both [`crate::SyncClient`] and broker-bridged [`crate::Room`] ingestion.
#[derive(Debug, Clone)]
pub struct SnapshotReassembler {
    room_epoch: u32,
    transfer_id: u64,
    total_chunks: u32,
    total_bytes: u32,
    chunks: Vec<Option<Vec<u8>>>,
    received: u32,
    received_bytes: usize,
}

impl SnapshotReassembler {
    /// Pushes one [`SyncBody::SnapshotChunk`] into `slot`, resetting on a new transfer header and
    /// returning `Ok(Some(combined_bytes))` once all chunks have arrived.
    #[allow(clippy::too_many_arguments)]
    pub fn push_chunk(
        slot: &mut Option<Self>,
        room_epoch: u32,
        transfer_id: u64,
        chunk_index: u32,
        total_chunks: u32,
        total_bytes: u32,
        payload: Vec<u8>,
        max_snapshot_bytes: usize,
    ) -> Result<Option<Vec<u8>>, SyncError> {
        if total_chunks == 0 || total_chunks > MAX_SNAPSHOT_CHUNKS || chunk_index >= total_chunks {
            *slot = None;
            return Err(SyncError::InvalidValue("invalid snapshot chunk header"));
        }
        let total_bytes_usize = total_bytes as usize;
        if total_bytes_usize < SYNC_FRAME_HEADER_LEN
            || (total_chunks as usize) > total_bytes_usize
            || payload.is_empty()
        {
            *slot = None;
            return Err(SyncError::InvalidValue("invalid snapshot chunk metadata"));
        }
        if total_bytes_usize > max_snapshot_bytes {
            *slot = None;
            return Err(SyncError::SnapshotTooLarge {
                bytes: total_bytes_usize,
                max_bytes: max_snapshot_bytes,
            });
        }
        if let Some(p) = slot.as_ref()
            && p.transfer_id == transfer_id
            && p.room_epoch == room_epoch
            && (p.total_chunks != total_chunks || p.total_bytes != total_bytes)
        {
            *slot = None;
            return Err(SyncError::InvalidValue(
                "conflicting snapshot transfer metadata",
            ));
        }
        let reset = slot
            .as_ref()
            .is_none_or(|p| p.transfer_id != transfer_id || p.room_epoch != room_epoch);
        if reset {
            *slot = Some(Self {
                room_epoch,
                transfer_id,
                total_chunks,
                total_bytes,
                chunks: vec![None; total_chunks as usize],
                received: 0,
                received_bytes: 0,
            });
        }
        let complete = {
            let Some(pending) = slot.as_mut() else {
                return Err(SyncError::InvalidValue(
                    "missing snapshot reassembler state",
                ));
            };
            let entry = pending
                .chunks
                .get_mut(chunk_index as usize)
                .ok_or(SyncError::InvalidValue("snapshot chunk index out of range"))?;
            if let Some(existing) = entry.as_ref() {
                if existing.as_slice() != payload.as_slice() {
                    *slot = None;
                    return Err(SyncError::InvalidValue(
                        "conflicting duplicate snapshot chunk",
                    ));
                }
            } else {
                let new_bytes = pending.received_bytes.saturating_add(payload.len());
                if new_bytes > total_bytes_usize {
                    *slot = None;
                    return Err(SyncError::SnapshotTooLarge {
                        bytes: new_bytes,
                        max_bytes: total_bytes_usize,
                    });
                }
                pending.received_bytes = new_bytes;
                *entry = Some(payload);
                pending.received += 1;
            }
            pending.received == pending.total_chunks
        };
        if !complete {
            return Ok(None);
        }
        let Some(pending) = slot.take() else {
            return Ok(None);
        };
        if pending.received_bytes != total_bytes_usize {
            return Err(SyncError::InvalidValue(
                "snapshot chunk total byte count mismatch",
            ));
        }
        let mut combined = Vec::with_capacity(total_bytes_usize);
        for chunk in pending.chunks.into_iter().flatten() {
            combined.extend_from_slice(&chunk);
        }
        Ok(Some(combined))
    }
}

impl SyncFrame {
    /// Decodes and validates a [`SyncFrame`] from raw payload bytes, enforcing `max_delta_bytes`
    /// (`<= MAX_WIRE_BYTES`) and verifying exact trailing-byte exhaustion via `ByteReader::finish()`.
    pub fn decode(bytes: &[u8], max_delta_bytes: usize) -> Result<Self, SyncError> {
        let mut r = ByteReader::new(bytes);
        let header = SyncFrameHeader::decode_from(&mut r)?;
        let op = header.op;
        let flags = header.flags;
        let room_id = header.room_id;

        let mut since = VersionVector::new();
        let mut proofs = Vec::new();
        let body = match op {
            SyncOp::JoinRoom => {
                let peer_id = PeerId::decode(&mut r)?;
                let role = decode_role(&mut r)?;
                let reserved = r.read_u8()?;
                if reserved != 0 {
                    return Err(SyncError::NonZeroReserved(u16::from(reserved)));
                }
                let version_vector = decode_vv(&mut r)?;
                let last_seq = r.read_u64()?;
                let room_epoch = r.read_u32()?;
                let accept_less = r.read_bool()?;
                SyncBody::JoinRoom {
                    peer_id,
                    role,
                    version_vector,
                    last_seq,
                    room_epoch,
                    accept_less,
                }
            }
            SyncOp::JoinAck => {
                let role = decode_role(&mut r)?;
                let raw_mode = r.read_u8()?;
                let authority_mode = AuthorityMode::from_repr(raw_mode)
                    .ok_or(SyncError::InvalidAuthorityMode(raw_mode))?;
                let presence_hz = r.read_u8()?;
                let max_presence_bytes = r.read_u16()?;
                let room_epoch = r.read_u32()?;
                let seen = r.read_u64()?;
                let acked = r.read_u64()?;
                let count = r.read_len(MAX_VV_ENTRIES, 16)?;
                let mut behind = Vec::with_capacity(count);
                for _ in 0..count {
                    behind.push((PeerId::decode(&mut r)?, r.read_u64()?));
                }
                let takes_over = r.read_bool()?;
                SyncBody::JoinAck {
                    role,
                    authority_mode,
                    presence_hz,
                    max_presence_bytes,
                    room_epoch,
                    seen,
                    acked,
                    behind,
                    takes_over,
                }
            }
            SyncOp::LeaveRoom => {
                let peer_id = PeerId::decode(&mut r)?;
                SyncBody::LeaveRoom { peer_id }
            }
            SyncOp::SyncDigest => {
                let sender = PeerId::decode(&mut r)?;
                let room_epoch = r.read_u32()?;
                let version_vector = decode_vv(&mut r)?;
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
                    since = decode_vv(&mut r)?;
                }
                if (flags & SYNC_FLAG_HAS_PROOFS) != 0 {
                    proofs = decode_proofs(&mut r)?;
                }
                let delta = decode_delta(&mut r, max_delta_bytes)?;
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
            SyncOp::Offer => {
                if (flags & SYNC_FLAG_HAS_PROOFS) != 0 {
                    proofs = decode_proofs(&mut r)?;
                }
                SyncBody::Offer(decode_delta(&mut r, max_delta_bytes)?)
            }
            SyncOp::SnapshotChunk => {
                let room_epoch = r.read_u32()?;
                let transfer_id = r.read_u64()?;
                let chunk_index = r.read_u32()?;
                let total_chunks = r.read_u32()?;
                let total_bytes = r.read_u32()?;
                let payload = r.read_bytes(max_delta_bytes.min(MAX_WIRE_BYTES))?.to_vec();
                if total_chunks == 0
                    || total_chunks > MAX_SNAPSHOT_CHUNKS
                    || chunk_index >= total_chunks
                    || (total_bytes as usize) < SYNC_FRAME_HEADER_LEN
                    || (total_chunks as usize) > (total_bytes as usize)
                    || payload.is_empty()
                {
                    return Err(SyncError::InvalidValue("invalid snapshot chunk indices"));
                }
                SyncBody::SnapshotChunk {
                    room_epoch,
                    transfer_id,
                    chunk_index,
                    total_chunks,
                    total_bytes,
                    payload,
                }
            }
            SyncOp::People => SyncBody::People(decode_people(&mut r)?),
            SyncOp::AccessChanged => SyncBody::AccessChanged {
                role: decode_role(&mut r)?,
            },
            SyncOp::RequestText => {
                let key = StateKey::decode(&mut r)?;
                let count = r.read_len(MAX_REQUEST_TEXT_SPANS, 20)?;
                let mut spans = Vec::with_capacity(count);
                for _ in 0..count {
                    let span = IdSpan::new(OpId::decode(&mut r)?, r.read_u32()?);
                    span.validate()?;
                    spans.push(span);
                }
                SyncBody::RequestText { key, spans }
            }
        };

        r.finish()?;
        Ok(Self {
            flags,
            room_id,
            since,
            proofs,
            body,
        })
    }

    /// Decodes a reassembled snapshot `SyncFrame` that may exceed the single-frame `MAX_WIRE_BYTES`
    /// limit up to `max_snapshot_bytes`.
    pub fn decode_snapshot(bytes: &[u8], max_snapshot_bytes: usize) -> Result<Self, SyncError> {
        if bytes.len() <= MAX_WIRE_BYTES {
            return Self::decode(bytes, max_snapshot_bytes.min(MAX_WIRE_BYTES));
        }
        if bytes.len() > max_snapshot_bytes {
            return Err(SyncError::SnapshotTooLarge {
                bytes: bytes.len(),
                max_bytes: max_snapshot_bytes,
            });
        }
        let mut r = ByteReader::new(bytes);
        let header = SyncFrameHeader::decode_from(&mut r)?;
        if header.op != SyncOp::SyncDelta {
            return Err(SyncError::InvalidValue("chunked snapshot must be SyncDelta"));
        }
        let room_epoch = r.read_u32()?;
        let since = if (header.flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 {
            decode_vv(&mut r)?
        } else {
            VersionVector::new()
        };
        let proofs = if (header.flags & SYNC_FLAG_HAS_PROOFS) != 0 {
            decode_proofs(&mut r)?
        } else {
            Vec::new()
        };
        let len = r.remaining();
        let delta = NvCrdtDelta::decode_with_limit(r.read_exact(len)?, max_snapshot_bytes)?;
        r.finish()?;
        Ok(Self {
            flags: header.flags,
            room_id: header.room_id,
            since,
            proofs,
            body: SyncBody::SyncDelta { room_epoch, delta },
        })
    }

    /// Encodes the refusal of `join`, a frame this side may not be able to read.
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

    /// Puts the epoch of this server node into an encoded [`SyncBody::SyncDelta`] of another one.
    pub(crate) fn restamp_epoch(delta: &mut [u8], room_epoch: u32) {
        if let Some(field) = delta.get_mut(SYNC_FRAME_HEADER_LEN..SYNC_FRAME_HEADER_LEN + 4) {
            field.copy_from_slice(&room_epoch.to_le_bytes());
        }
    }

    /// Wraps this [`SyncFrame`] into an `NvWireFrame` on `NvWireChannel::StateSync`.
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

fn decode_delta(r: &mut ByteReader<'_>, max_bytes: usize) -> Result<NvCrdtDelta, SyncError> {
    let (len, max) = (r.remaining(), max_bytes.min(MAX_WIRE_BYTES));
    if len > max {
        return Err(SyncError::PayloadTooLarge {
            kind: "sync_delta",
            len,
            max,
        });
    }
    Ok(NvCrdtDelta::decode(r.read_exact(len)?)?)
}

fn decode_role(r: &mut ByteReader<'_>) -> Result<PeerRole, SyncError> {
    let raw = r.read_u8()?;
    PeerRole::from_repr(raw).ok_or(SyncError::InvalidRole(raw))
}

fn decode_proofs(r: &mut ByteReader<'_>) -> Result<Vec<OpProof>, SyncError> {
    let count = r.read_len(MAX_FRAME_PROOFS, 52)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let id = OpId::decode(r)?;
        let len = r.read_u32()?;
        if len == 0 || id.seq.checked_add(u64::from(len)).is_none() {
            return Err(SyncError::InvalidValue("invalid proof op span"));
        }
        let raw = r.read_exact(32)?;
        let mut tag = [0u8; 32];
        tag.copy_from_slice(raw);
        out.push(OpProof {
            ops: IdSpan::new(id, len),
            tag,
        });
    }
    Ok(out)
}

fn decode_vv(r: &mut ByteReader<'_>) -> Result<VersionVector, SyncError> {
    let count = r.read_len(MAX_VV_ENTRIES, 16)?;
    let mut vv = VersionVector::new();
    for _ in 0..count {
        let peer = PeerId::decode(r)?;
        let seq = r.read_u64()?;
        vv.set_max(peer, seq);
    }
    Ok(vv)
}
