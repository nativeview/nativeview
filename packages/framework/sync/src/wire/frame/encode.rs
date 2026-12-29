//! Binary encoders and multi-frame snapshot chunking for [`SyncFrame`].

use bytes::Bytes;
use nativeview_codec::{ByteWriter, NvEncode};
use nativeview_crdt::{MAX_VV_ENTRIES, MAX_WIRE_BYTES, VersionVector};

use super::{
    MAX_FRAME_PROOFS, MAX_REJECT_DETAIL_BYTES, MAX_REQUEST_TEXT_SPANS, MAX_SNAPSHOT_CHUNKS,
    SNAPSHOT_CHUNK_HEADER_OVERHEAD, SYNC_FLAG_FULL_SNAPSHOT, SYNC_FLAG_HAS_PROOFS,
    SYNC_FLAGS_KNOWN_MASK, SYNC_FRAME_HEADER_LEN, SYNC_FRAME_VERSION, SyncBody, SyncFrame, SyncOp,
};
use crate::error::SyncError;
use crate::handles::RoomId;
use crate::room::OpProof;
use crate::wire::people::encode_people;

impl SyncFrame {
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

    /// Encodes a `SyncDelta` snapshot frame allowing up to `max_snapshot_bytes` (which may exceed
    /// `MAX_WIRE_BYTES` when streamed across [`SyncBody::SnapshotChunk`] frames).
    pub fn encode_snapshot(&self, max_snapshot_bytes: usize) -> Result<Vec<u8>, SyncError> {
        if (self.flags & !SYNC_FLAGS_KNOWN_MASK) != 0 {
            return Err(SyncError::UnknownFlags(self.flags));
        }
        let SyncBody::SyncDelta { room_epoch, delta } = &self.body else {
            return self.encode();
        };
        let mut out = Vec::with_capacity(256);
        ByteWriter::with_buf(&mut out, |w| {
            w.write_u8(SYNC_FRAME_VERSION);
            w.write_u8(SyncOp::SyncDelta as u8);
            w.write_u16(self.flags);
            self.room_id.encode(w)?;
            w.write_u32(*room_epoch);
            if (self.flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 {
                encode_vv(w, &self.since)?;
            }
            if (self.flags & SYNC_FLAG_HAS_PROOFS) != 0 {
                encode_proofs(w, &self.proofs)?;
            }
            delta
                .encode_into_writer_with_limit(w, max_snapshot_bytes)
                .map_err(|err| match err {
                    nativeview_crdt::CrdtWireError::LimitExceeded {
                        kind: "wire_bytes",
                        count,
                        max,
                    } => SyncError::SnapshotTooLarge {
                        bytes: count,
                        max_bytes: max,
                    },
                    other => SyncError::CrdtWire(other),
                })?;
            Ok::<(), SyncError>(())
        })?;
        if out.len() > max_snapshot_bytes {
            return Err(SyncError::SnapshotTooLarge {
                bytes: out.len(),
                max_bytes: max_snapshot_bytes,
            });
        }
        Ok(out)
    }

    /// Encodes a single `SnapshotChunk` directly from a borrowed `payload` slice (avoiding an
    /// intermediate per-chunk `Vec<u8>` copy).
    pub fn encode_snapshot_chunk_slice(
        room_id: RoomId,
        room_epoch: u32,
        transfer_id: u64,
        chunk_index: u32,
        total_chunks: u32,
        total_bytes: u32,
        payload: &[u8],
    ) -> Result<Bytes, SyncError> {
        let mut out = Vec::with_capacity(SYNC_FRAME_HEADER_LEN + 28 + payload.len());
        ByteWriter::with_buf(&mut out, |w| {
            w.write_u8(SYNC_FRAME_VERSION);
            w.write_u8(SyncOp::SnapshotChunk as u8);
            w.write_u16(0);
            room_id.encode(w)?;
            w.write_u32(room_epoch);
            w.write_u64(transfer_id);
            w.write_u32(chunk_index);
            w.write_u32(total_chunks);
            w.write_u32(total_bytes);
            w.write_bytes_max(payload, MAX_WIRE_BYTES)?;
            Ok::<(), SyncError>(())
        })?;
        Ok(Bytes::from(out))
    }

    /// Splits an already-encoded snapshot frame into zero-extra-copy `SnapshotChunk` wire packets.
    pub fn chunk_snapshot_bytes(
        room_id: RoomId,
        room_epoch: u32,
        transfer_id: u64,
        encoded: &[u8],
        chunk_limit: usize,
        max_snapshot_bytes: usize,
    ) -> Result<Vec<Bytes>, SyncError> {
        let total_bytes = u32::try_from(encoded.len()).map_err(|_| SyncError::SnapshotTooLarge {
            bytes: encoded.len(),
            max_bytes: max_snapshot_bytes,
        })?;
        let max_payload = MAX_WIRE_BYTES.saturating_sub(SNAPSHOT_CHUNK_HEADER_OVERHEAD);
        let limit = chunk_limit.clamp(256, max_payload);
        let total_chunks_usize = encoded.len().div_ceil(limit);
        let total_chunks = u32::try_from(total_chunks_usize)
            .ok()
            .filter(|&n| n > 0 && n <= MAX_SNAPSHOT_CHUNKS)
            .ok_or(SyncError::SnapshotTooLarge {
                bytes: encoded.len(),
                max_bytes: (MAX_SNAPSHOT_CHUNKS as usize).saturating_mul(limit),
            })?;
        let mut out = Vec::with_capacity(total_chunks as usize);
        for (idx, slice) in encoded.chunks(limit).enumerate() {
            out.push(Self::encode_snapshot_chunk_slice(
                room_id,
                room_epoch,
                transfer_id,
                idx as u32,
                total_chunks,
                total_bytes,
                slice,
            )?);
        }
        Ok(out)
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
                    room_epoch,
                    accept_less,
                } => {
                    peer_id.encode(w)?;
                    w.write_u8(*role as u8);
                    w.write_u8(0); // reserved
                    encode_vv(w, version_vector)?;
                    w.write_u64(*last_seq);
                    w.write_u32(*room_epoch);
                    w.write_u8(u8::from(*accept_less));
                    SyncOp::JoinRoom as u8
                }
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
                } => {
                    w.write_u8(*role as u8);
                    w.write_u8(*authority_mode as u8);
                    w.write_u8(*presence_hz);
                    w.write_u16(*max_presence_bytes);
                    w.write_u32(*room_epoch);
                    w.write_u64(*seen);
                    w.write_u64(*acked);
                    w.write_len_max(behind.len(), MAX_VV_ENTRIES)?;
                    for (peer, seq) in behind {
                        peer.encode(w)?;
                        w.write_u64(*seq);
                    }
                    w.write_u8(u8::from(*takes_over));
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
                    encode_vv(w, version_vector)?;
                    w.write_u64(*people);
                    SyncOp::SyncDigest as u8
                }
                SyncBody::SyncDelta { room_epoch, delta } => {
                    w.write_u32(*room_epoch);
                    if (self.flags & SYNC_FLAG_FULL_SNAPSHOT) != 0 {
                        encode_vv(w, &self.since)?;
                    }
                    if (self.flags & SYNC_FLAG_HAS_PROOFS) != 0 {
                        encode_proofs(w, &self.proofs)?;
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
                SyncBody::Offer(delta) => {
                    if (self.flags & SYNC_FLAG_HAS_PROOFS) != 0 {
                        encode_proofs(w, &self.proofs)?;
                    }
                    delta.encode_into_writer(w)?;
                    SyncOp::Offer as u8
                }
                SyncBody::SnapshotChunk {
                    room_epoch,
                    transfer_id,
                    chunk_index,
                    total_chunks,
                    total_bytes,
                    payload,
                } => {
                    w.write_u32(*room_epoch);
                    w.write_u64(*transfer_id);
                    w.write_u32(*chunk_index);
                    w.write_u32(*total_chunks);
                    w.write_u32(*total_bytes);
                    w.write_bytes_max(payload, MAX_WIRE_BYTES)?;
                    SyncOp::SnapshotChunk as u8
                }
                SyncBody::RequestText { key, spans } => {
                    key.encode(w)?;
                    w.write_len_max(spans.len(), MAX_REQUEST_TEXT_SPANS)?;
                    for span in spans {
                        span.id.encode(w)?;
                        w.write_u32(span.len);
                    }
                    SyncOp::RequestText as u8
                }
            };
            w.as_mut_slice()[1] = op_byte;
            Ok(())
        })
    }
}

fn encode_proofs(w: &mut ByteWriter, proofs: &[OpProof]) -> Result<(), SyncError> {
    w.write_len_max(proofs.len(), MAX_FRAME_PROOFS)?;
    for p in proofs {
        p.ops.id.encode(w)?;
        w.write_u32(p.ops.len);
        w.write_raw(&p.tag);
    }
    Ok(())
}

fn encode_vv(w: &mut ByteWriter, vv: &VersionVector) -> Result<(), SyncError> {
    w.write_len_max(vv.len(), MAX_VV_ENTRIES)?;
    for (peer, seq) in vv.iter() {
        peer.encode(w)?;
        w.write_u64(seq);
    }
    Ok(())
}
