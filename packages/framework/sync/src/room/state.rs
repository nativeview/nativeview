//! A [`Room`] as bytes, for the server's own storage.
//!
//! Next to the document this holds what must not be forgotten when the server restarts: whose each
//! peer is (or someone else could take over an author's id), and which operations were refused (or
//! their author would go on believing in them).
//!
//! Layout: magic, version `u8`, room id `u64`, document as an `NvCrdtDelta` with a
//! length in front, operations known ahead of a gap, refusals, places of refused inserts, people.

use std::collections::BTreeMap;

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{
    CrdtRecord, MAX_VV_ENTRIES, MAX_WIRE_BYTES, NvCrdtDelta, OpId, PeerId, VersionVector,
};

use super::refusals::{MAX_OVERFLOWED_PEERS, MAX_REFUSALS_PER_PEER, MAX_REFUSED_PEERS, Refusal};
use super::{Room, RoomConfig, RoomPolicy, RoomStorage};
use crate::error::SyncError;
use crate::handles::RoomId;
use crate::random::SyncRandom;
use crate::wire::{SyncRejectReason, decode_people, encode_people};

const MAGIC: [u8; 4] = *b"NVRM";
const VERSION: u8 = 3;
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
    Ok(())
}

fn decode_refusal(r: &mut ByteReader<'_>) -> Result<(IdSpan, SyncRejectReason), SyncError> {
    let ids = IdSpan::new(OpId::decode(r)?, r.read_u32()?);
    if ids.len == 0 || ids.id.seq.checked_add(u64::from(ids.len)).is_none() {
        return Err(SyncError::InvalidValue("saved refusal is invalid"));
    }
    let raw = r.read_u8()?;
    let reason = SyncRejectReason::from_repr(raw).ok_or(SyncError::InvalidRejectReason(raw))?;
    Ok((ids, reason))
}

/// Which state of a room was saved, for [`Room::confirm_saved`].
#[derive(Debug, Clone)]
pub struct SaveMark {
    room_epoch: u32,
    revision: u64,
    judged: VersionVector,
}

/// A room as [`Room::save`] encodes it.
#[derive(Debug, Clone)]
pub struct SavedRoom {
    /// The bytes to store.
    pub bytes: Vec<u8>,
    /// Goes to [`Room::confirm_saved`] once the bytes are safe.
    pub mark: SaveMark,
}

impl<P: RoomPolicy> Room<P> {
    /// Last operation of `peer` that survives a crash of the server.
    pub(super) fn safe_seq(&self, peer: PeerId) -> u64 {
        match self.config.storage {
            RoomStorage::None => self.doc.version_vector().get(peer),
            RoomStorage::App => self.saved.get(peer),
        }
    }

    /// Notes that the bytes of [`Self::save`] are stored and survive a crash. Authors now learn that
    /// their work is safe. A mark of another start of this room has no effect.
    pub fn confirm_saved(&mut self, mark: &SaveMark) {
        if mark.room_epoch != self.room_epoch {
            return;
        }
        self.saved.merge(&mark.judged);
        self.saved_revision = Some(mark.revision);
        for session in self.peers.values_mut() {
            session.note_ack(self.saved.get(session.principal.peer_id));
        }
    }

    /// Changes whenever [`Self::save`] would give something else, so a server knows when to save.
    /// Not comparable between rooms or across a restart.
    pub fn revision(&self) -> u64 {
        self.doc.version_vector_digest()
            ^ self.doc.ahead_gaps_digest().rotate_left(9)
            ^ self.refusals.state_rev().rotate_left(23)
            ^ self.people.revision().rotate_left(32)
            ^ self.state_epoch_bump.rotate_left(17)
    }

    /// Whether the app keeps this room and has to save it again.
    pub fn has_unsaved_changes(&self) -> bool {
        self.config.storage == RoomStorage::App && self.saved_revision != Some(self.revision())
    }

    /// Encodes everything that has to survive a restart of the server. Connections and presence
    /// do not. The document must fit into one snapshot, as it does for joining clients.
    ///
    /// Only for a room whose app keeps it ([`RoomStorage::App`]). Any other one has confirmed
    /// everything already, so saving it would promise more than it holds.
    pub fn save(&self) -> Result<SavedRoom, SyncError> {
        if self.config.storage != RoomStorage::App {
            return Err(SyncError::InvalidValue(
                "a room can be saved if it is configured with RoomStorage::App",
            ));
        }
        let mut document = Vec::new();
        let doc_delta = self.doc.full_delta_since(&VersionVector::new());
        ByteWriter::with_buf(&mut document, |w| {
            doc_delta.encode_into_writer_with_limit(w, self.config.max_snapshot_bytes)
        })?;
        let places = self.refusals.all_places().cloned().collect();
        let places = NvCrdtDelta::new(PeerId::SEED, VersionVector::new(), places).encode()?;
        let mut out = Vec::with_capacity(document.len() + places.len() + 256);
        ByteWriter::with_buf(&mut out, |w| {
            w.write_raw(&MAGIC);
            w.write_u8(VERSION);
            self.config.room_id.encode(w)?;
            w.write_bytes_max(&document, self.config.max_snapshot_bytes)?;
            encode_ranges(w, &self.doc.ahead_of_gaps())?;
            encode_ranges(w, &self.refusals.all_skipped())?;
            let refused: Vec<&Refusal> = self.refusals.all().collect();
            w.write_len_max(refused.len(), MAX_REFUSED_PEERS * MAX_REFUSALS_PER_PEER)?;
            for refusal in refused {
                encode_refusal(w, refusal)?;
            }
            w.write_bytes_max(&places, MAX_WIRE_BYTES)?;
            encode_people(w, &self.people.update_since(0, |_| true))?;
            w.write_len_max(self.retired_peers.len(), MAX_VV_ENTRIES)?;
            for &peer in &self.retired_peers {
                peer.encode(w)?;
            }
            let (peer_ov, global_ov, adopted_ov) = self.refusals.overflow_state();
            w.write_u64(global_ov);
            w.write_len_max(peer_ov.len(), MAX_OVERFLOWED_PEERS)?;
            for (&peer, &generation) in peer_ov {
                peer.encode(w)?;
                w.write_u64(generation);
            }
            w.write_len_max(adopted_ov.len(), MAX_OVERFLOWED_PEERS)?;
            for (&peer, &generation) in adopted_ov {
                peer.encode(w)?;
                w.write_u64(generation);
            }
            Ok::<(), SyncError>(())
        })?;
        Ok(SavedRoom {
            bytes: out,
            mark: SaveMark {
                room_epoch: self.room_epoch,
                revision: self.revision(),
                judged: self.doc.version_vector().clone(),
            },
        })
    }

    /// Creates a room from the bytes of [`Self::save`].
    ///
    /// They can be older than what the room last knew: the server crashed before it saved again, or
    /// somebody restored a backup. Clients notice when they join. They send again what they wrote
    /// themselves, take over the state of the room for the rest, and tell their user what of others
    /// is missing ([`crate::SyncClient::set_aside`]).
    pub fn restore(
        config: RoomConfig,
        policy: P,
        saved: &[u8],
        now_ms: u64,
        random: &dyn SyncRandom,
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
        let mut room = Self::with_policy(config.with_storage(RoomStorage::App), policy, random)?;
        let max_snap = room.config.max_snapshot_bytes;
        let mut document = NvCrdtDelta::decode_with_limit(r.read_bytes(max_snap)?, max_snap)?;
        if document.version_vector.len() > MAX_VV_ENTRIES {
            return Err(SyncError::InvalidValue("saved room has too many authors"));
        }
        // Decode persisted ahead-of-gap ranges BEFORE applying `document` and merge them as
        // `Skipped` records in one atomic pass so gaps bridged by refused ops (e.g. accepted 2 & 4
        // with refused 3 under `max_out_of_order_gaps = 1`) never trip the gap budget on restore.
        for ids in decode_ranges(&mut r)? {
            document.records.push(CrdtRecord::Skipped { ids });
        }
        room.doc
            .apply_delta_with_frontier(&document, now_ms, true)?;
        for ids in decode_ranges(&mut r)? {
            room.refusals.skip(ids);
        }
        for _ in 0..r.read_len(MAX_REFUSED_PEERS * MAX_REFUSALS_PER_PEER, 21)? {
            let (ids, reason) = decode_refusal(&mut r)?;
            room.refusals.refuse(ids, reason);
        }
        for place in NvCrdtDelta::decode(r.read_bytes(MAX_WIRE_BYTES)?)?.records {
            room.refusals.keep_place(place);
        }
        room.people.merge(&decode_people(&mut r)?, |_| true);
        let retired_count = r.read_len(MAX_VV_ENTRIES, 8)?;
        for _ in 0..retired_count {
            room.retired_peers.insert(PeerId::decode(&mut r)?);
        }
        let global_ov = r.read_u64()?;
        let peer_ov_count = r.read_len(MAX_OVERFLOWED_PEERS, 16)?;
        let mut peer_ov = BTreeMap::new();
        for _ in 0..peer_ov_count {
            let peer = PeerId::decode(&mut r)?;
            peer_ov.insert(peer, r.read_u64()?);
        }
        let adopted_ov_count = r.read_len(MAX_OVERFLOWED_PEERS, 16)?;
        let mut adopted_ov = BTreeMap::new();
        for _ in 0..adopted_ov_count {
            let peer = PeerId::decode(&mut r)?;
            adopted_ov.insert(peer, r.read_u64()?);
        }
        room.refusals
            .restore_overflow_state(peer_ov, global_ov, adopted_ov);
        r.finish()?;
        // The server goes on writing under the same peer id.
        let own = room.doc.last_known_seq(room.config.server_peer_id);
        room.doc.reserve_local_seq(own);
        room.saved = room.doc.version_vector().clone();
        room.saved_revision = Some(room.revision());
        Ok(room)
    }
}
