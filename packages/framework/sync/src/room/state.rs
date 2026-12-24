//! A [`Room`] as bytes, for the server's own storage.
//!
//! Next to the document this holds what must not be forgotten when the server restarts: whose each
//! peer is (or someone else could take over an author's id), and which operations were refused (or
//! their author would go on believing in them).
//!
//! Layout: magic, version `u8`, room id `u64`, epoch `u32`, document as an `NvCrdtDelta` with a
//! length in front, operations known ahead of a gap, refusals, people.

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_crdt::text::{IdSpan, TextSide};
use nativeview_crdt::{MAX_VV_ENTRIES, MAX_WIRE_BYTES, NvCrdtDelta, OpId, PeerId, VersionVector};

use super::refusals::{MAX_REFUSALS_PER_PEER, MAX_REFUSED_PEERS, Refusal};
use super::{Room, RoomConfig, RoomPolicy};
use crate::error::SyncError;
use crate::handles::{RoomId, StateKey};
use crate::wire::{SyncRejectReason, decode_people, encode_people};

const MAGIC: [u8; 4] = *b"NVRM";
const VERSION: u8 = 1;
/// Ranges of one kind in a saved room.
const MAX_RANGES: usize = 1 << 20;

fn encode_ranges(w: &mut ByteWriter, ranges: &[(PeerId, u64, u64)]) -> Result<(), SyncError> {
    w.write_len_max(ranges.len(), MAX_RANGES)?;
    for (peer, start, end) in ranges {
        peer.encode(w)?;
        w.write_u64(*start);
        w.write_u64(*end);
    }
    Ok(())
}

/// Reads ranges as id spans, which hold at most `u32::MAX` ids each.
fn decode_ranges(r: &mut ByteReader<'_>) -> Result<Vec<IdSpan>, SyncError> {
    let count = r.read_len(MAX_RANGES, 24)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let peer = PeerId::decode(r)?;
        let (mut at, end) = (r.read_u64()?, r.read_u64()?);
        let len = end.checked_sub(at).filter(|&len| at > 0 && len > 0);
        // A range this long cannot come from operations anyone made.
        if len.is_none_or(|len| len > 1 << 40) {
            return Err(SyncError::InvalidValue("saved range is invalid"));
        }
        while at < end {
            let len = u32::try_from(end - at).unwrap_or(u32::MAX);
            out.push(IdSpan::new(OpId::new(peer, at), len));
            at += u64::from(len);
        }
    }
    Ok(out)
}

fn encode_refusal(w: &mut ByteWriter, refusal: &Refusal) -> Result<(), SyncError> {
    refusal.ids.id.encode(w)?;
    w.write_u32(refusal.ids.len);
    w.write_u8(refusal.reason as u8);
    w.write_u8(u8::from(refusal.text.is_some()));
    if let Some((key, parent, side)) = &refusal.text {
        w.write_u64(key.raw());
        parent.unwrap_or(OpId::ZERO).encode(w)?;
        w.write_u8(u8::from(*side == TextSide::Right));
    }
    Ok(())
}

fn decode_refusal(r: &mut ByteReader<'_>) -> Result<Refusal, SyncError> {
    let ids = IdSpan::new(OpId::decode(r)?, r.read_u32()?);
    if ids.len == 0 || ids.id.seq.checked_add(u64::from(ids.len)).is_none() {
        return Err(SyncError::InvalidValue("saved refusal is invalid"));
    }
    let raw = r.read_u8()?;
    let reason = SyncRejectReason::from_repr(raw).ok_or(SyncError::InvalidRejectReason(raw))?;
    let text = if r.read_bool()? {
        let key = StateKey::from_raw(r.read_u64()?);
        let parent = OpId::decode(r)?;
        let side = if r.read_bool()? {
            TextSide::Right
        } else {
            TextSide::Left
        };
        Some((key, (parent != OpId::ZERO).then_some(parent), side))
    } else {
        None
    };
    Ok(Refusal { ids, reason, text })
}

impl<P: RoomPolicy> Room<P> {
    /// Changes whenever [`Self::save`] would give something else, so a server knows when to save.
    /// Not comparable between rooms or across a restart.
    pub fn revision(&self) -> u64 {
        self.doc.version_vector_digest() ^ self.people.revision().rotate_left(32)
    }

    /// Encodes everything that has to survive a restart of the server. Connections and presence
    /// do not. The document must fit into one snapshot, as it does for joining clients.
    pub fn save(&self) -> Result<Vec<u8>, SyncError> {
        let document = self.doc.full_delta_since(&VersionVector::new()).encode()?;
        let mut out = Vec::with_capacity(document.len() + 256);
        ByteWriter::with_buf(&mut out, |w| {
            w.write_raw(&MAGIC);
            w.write_u8(VERSION);
            self.config.room_id.encode(w)?;
            w.write_u32(self.room_epoch);
            w.write_bytes_max(&document, MAX_WIRE_BYTES)?;
            encode_ranges(w, &self.doc.ahead_of_gaps())?;
            encode_ranges(w, &self.refusals.all_skipped())?;
            let refused: Vec<&Refusal> = self.refusals.all().collect();
            w.write_len_max(refused.len(), MAX_REFUSED_PEERS * MAX_REFUSALS_PER_PEER)?;
            for refusal in refused {
                encode_refusal(w, refusal)?;
            }
            encode_people(w, &self.people.update_since(0, |_| true))
        })?;
        Ok(out)
    }

    /// Creates a room from what [`Self::save`] returned.
    pub fn restore(
        config: RoomConfig,
        policy: P,
        saved: &[u8],
        now_ms: u64,
    ) -> Result<Self, SyncError> {
        let mut r = ByteReader::new(saved);
        r.expect_magic(&MAGIC)?;
        let version = r.read_u8()?;
        if version != VERSION {
            return Err(SyncError::UnsupportedVersion(version));
        }
        let room_id = RoomId::decode(&mut r)?;
        if room_id != config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: config.room_id,
                actual: room_id,
            });
        }
        let mut room = Self::with_policy(config, policy);
        room.room_epoch = r.read_u32()?;
        room.doc.set_room_epoch(room.room_epoch);
        let document = NvCrdtDelta::decode(r.read_bytes(MAX_WIRE_BYTES)?)?;
        if document.version_vector.len() > MAX_VV_ENTRIES {
            return Err(SyncError::InvalidValue("saved room has too many authors"));
        }
        room.doc
            .apply_delta_with_frontier(&document, now_ms, true)?;
        for ids in decode_ranges(&mut r)? {
            room.doc.observe_ops(ids);
        }
        for ids in decode_ranges(&mut r)? {
            room.refusals.skip(ids);
        }
        for _ in 0..r.read_len(MAX_REFUSED_PEERS * MAX_REFUSALS_PER_PEER, 22)? {
            room.refusals.remember(decode_refusal(&mut r)?);
        }
        room.people.merge(&decode_people(&mut r)?, |_| true);
        r.finish()?;
        // The server goes on writing under the same peer id.
        let own = room.doc.last_known_seq(room.config.server_peer_id);
        room.doc.reserve_local_seq(own);
        Ok(room)
    }
}
