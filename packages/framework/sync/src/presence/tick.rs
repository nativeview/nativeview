//! Reusable scratch buffers and zero-allocation MTU-bounded frame packing for [`PresenceTable`].

use nativeview_interop::crdt::PeerId;

use super::{PresenceTable, HARD_MAX_PRESENCE_PEERS};
use crate::error::SyncError;
use crate::handles::RoomId;
use crate::wire::{
    encode_presence_frame_into, PresenceEntryHeader, PresenceEntryRef, PresenceFrameHeader,
    PresenceOp, MAX_PRESENCE_ENTRIES, MAX_PRESENCE_FRAME_BYTES, MAX_PRESENCE_PAYLOAD_BYTES,
    PRESENCE_ENTRY_HEADER_LEN, PRESENCE_HEADER_LEN,
};

/// Worst-case maximum entries per MTU-bounded datagram when every peer sends maximum 256 B metadata:
/// `(1,180 - 16) / (24 + 256) = 4`.
const MIN_ENTRIES_PER_MTU_FRAME: usize =
    (MAX_PRESENCE_FRAME_BYTES - PRESENCE_HEADER_LEN) / (PRESENCE_ENTRY_HEADER_LEN + MAX_PRESENCE_PAYLOAD_BYTES);

/// Reusable scratch buffers for zero-allocation presence tick flushing and TTL sweeps.
#[derive(Debug, Default)]
pub struct PresenceTickScratch {
    /// Reusable buffer of dirty presence slot indices collected during a tick.
    pub dirty_indices: Vec<usize>,
    /// Reusable buffer of all peer IDs evicted by TTL expiration during a sweep.
    pub expired_peers: Vec<PeerId>,
    /// Reusable buffer of locally-bound peer IDs (`slot.session_id.is_some()`) evicted by TTL
    /// expiration during a sweep (so multi-node brokers only broadcast `PresenceLeave` from the
    /// owning server node).
    pub expired_local_peers: Vec<PeerId>,
    /// Contiguous byte buffer holding all encoded `PresenceFrame`s for the current tick.
    pub wire_buf: Vec<u8>,
    /// `(start, end)` byte ranges inside [`Self::wire_buf`] for each emitted frame.
    pub frame_ranges: Vec<(usize, usize)>,
}

impl PresenceTickScratch {
    /// Pre-allocates worst-case capacity for `max_peers` (including all peers carrying full
    /// 256 B metadata) so steady-state ticks perform **0 heap allocations**.
    pub fn with_capacity(max_peers: usize) -> Self {
        let cap = max_peers.clamp(1, HARD_MAX_PRESENCE_PEERS);
        let max_frames = cap.div_ceil(MIN_ENTRIES_PER_MTU_FRAME);
        let worst_wire_bytes = max_frames
            .saturating_mul(PRESENCE_HEADER_LEN)
            .saturating_add(cap.saturating_mul(PRESENCE_ENTRY_HEADER_LEN + MAX_PRESENCE_PAYLOAD_BYTES));
        Self {
            dirty_indices: Vec::with_capacity(cap),
            expired_peers: Vec::with_capacity(cap),
            expired_local_peers: Vec::with_capacity(cap),
            wire_buf: Vec::with_capacity(worst_wire_bytes),
            frame_ranges: Vec::with_capacity(max_frames.max(4)),
        }
    }

    /// Returns the encoded `PresenceFrame` byte slice at `index`, if present.
    #[inline]
    pub fn frame_slice(&self, index: usize) -> Option<&[u8]> {
        let &(start, end) = self.frame_ranges.get(index)?;
        self.wire_buf.get(start..end)
    }
}

impl PresenceTable {
    /// Scans ONLY set bits in `dirty_words` (`trailing_zeros()`), packs dirty entries into one
    /// or more MTU-bounded (`<= 1,180 B`, `<= 64` entries) `PresenceOp::Update` frames into
    /// `scratch.wire_buf`, and clears dirty flags (**0 heap allocations** with warm `scratch`).
    pub fn flush_dirty_frames_into(
        &mut self,
        room_id: RoomId,
        epoch_ms: u32,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        scratch.dirty_indices.clear();
        scratch.wire_buf.clear();
        scratch.frame_ranges.clear();

        for (word_idx, word_slot) in self.dirty_words.iter_mut().enumerate() {
            let mut word = *word_slot;
            *word_slot = 0;
            while word != 0 {
                let bit = word.trailing_zeros() as usize;
                word &= word - 1;
                let idx = (word_idx << 6) + bit;
                if idx < self.max_peers && self.slots[idx].is_active() {
                    scratch.dirty_indices.push(idx);
                }
            }
        }

        if scratch.dirty_indices.is_empty() {
            return Ok(0);
        }

        let frames = self.pack_indices_into(
            room_id,
            PresenceOp::Update,
            epoch_ms,
            &scratch.dirty_indices,
            &mut scratch.wire_buf,
            &mut scratch.frame_ranges,
        )?;

        for &idx in &scratch.dirty_indices {
            self.slots[idx].meta_dirty = 0;
            self.slots[idx].cursor_dirty = 0;
        }
        Ok(frames)
    }

    /// Packs all active peers into one or more MTU-bounded `PresenceOp::BatchSnapshot` frames.
    pub fn encode_snapshot_frames_into(
        &self,
        room_id: RoomId,
        epoch_ms: u32,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        self.encode_filtered_snapshot_frames_into(room_id, epoch_ms, scratch, false)
    }

    /// Packs only locally-bound active peers (`slot.session_id.is_some()`) into one or more
    /// MTU-bounded `PresenceOp::BatchSnapshot` frames (used for multi-node broker resync without
    /// resurrecting remote peers that disconnected during a partition).
    pub fn encode_local_snapshot_frames_into(
        &self,
        room_id: RoomId,
        epoch_ms: u32,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        self.encode_filtered_snapshot_frames_into(room_id, epoch_ms, scratch, true)
    }

    fn encode_filtered_snapshot_frames_into(
        &self,
        room_id: RoomId,
        epoch_ms: u32,
        scratch: &mut PresenceTickScratch,
        local_sessions_only: bool,
    ) -> Result<usize, SyncError> {
        scratch.dirty_indices.clear();
        scratch.wire_buf.clear();
        scratch.frame_ranges.clear();
        for (idx, slot) in self.slots.iter().enumerate() {
            if slot.is_active() && (!local_sessions_only || slot.session_id.is_some()) {
                scratch.dirty_indices.push(idx);
            }
        }
        if scratch.dirty_indices.is_empty() {
            return Ok(0);
        }
        self.pack_indices_into(
            room_id,
            PresenceOp::BatchSnapshot,
            epoch_ms,
            &scratch.dirty_indices,
            &mut scratch.wire_buf,
            &mut scratch.frame_ranges,
        )
    }

    pub(crate) fn pack_indices_into(
        &self,
        room_id: RoomId,
        op: PresenceOp,
        epoch_ms: u32,
        indices: &[usize],
        wire_buf: &mut Vec<u8>,
        frame_ranges: &mut Vec<(usize, usize)>,
    ) -> Result<usize, SyncError> {
        let mut batch_entries: [PresenceEntryRef<'_>; MAX_PRESENCE_ENTRIES] = [PresenceEntryRef {
            header: PresenceEntryHeader::new(PeerId::SEED, 0, None, false, 0),
            meta: &[],
        };
            MAX_PRESENCE_ENTRIES];
        let mut stack_frame = [0u8; MAX_PRESENCE_FRAME_BYTES];
        let mut batch_count = 0usize;
        let mut batch_bytes = PRESENCE_HEADER_LEN;

        for &idx in indices {
            let slot = &self.slots[idx];
            let meta = self.arena_slice(idx, slot.custom_len);
            let entry = PresenceEntryRef {
                header: slot.to_entry_header(),
                meta,
            };
            let entry_len = entry.encoded_len();

            if batch_count > 0
                && (batch_count >= MAX_PRESENCE_ENTRIES
                    || batch_bytes + entry_len > MAX_PRESENCE_FRAME_BYTES)
            {
                let hdr = PresenceFrameHeader::new(op, batch_count as u16, room_id, epoch_ms);
                let written = encode_presence_frame_into(
                    hdr,
                    &batch_entries[..batch_count],
                    &mut stack_frame,
                )?;
                let start = wire_buf.len();
                wire_buf.extend_from_slice(&stack_frame[..written]);
                frame_ranges.push((start, wire_buf.len()));
                batch_count = 0;
                batch_bytes = PRESENCE_HEADER_LEN;
            }

            batch_entries[batch_count] = entry;
            batch_count += 1;
            batch_bytes += entry_len;
        }

        if batch_count > 0 {
            let hdr = PresenceFrameHeader::new(op, batch_count as u16, room_id, epoch_ms);
            let written =
                encode_presence_frame_into(hdr, &batch_entries[..batch_count], &mut stack_frame)?;
            let start = wire_buf.len();
            wire_buf.extend_from_slice(&stack_frame[..written]);
            frame_ranges.push((start, wire_buf.len()));
        }

        Ok(frame_ranges.len())
    }
}
