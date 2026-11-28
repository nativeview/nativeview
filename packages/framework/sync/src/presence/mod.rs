//! Hard-bounded, zero-allocation steady-state `PresenceTable` (48-byte POD slots + flat
//! pre-allocated `max_peers * 256 B` metadata arena + `u64` dirty bitset) and client-side
//! [`PresenceThrottler`].

mod throttler;

use core::mem::{align_of, offset_of, size_of};
use std::collections::HashMap;

use nve_codec::{canonical_f32_bits, CANONICAL_F32_NAN_BITS};
use nve_hash::xxh64;
use nve_interop::crdt::PeerId;

pub use throttler::PresenceThrottler;

use crate::error::SyncError;
use crate::handles::{IdentityBuildHasher, RoomId, SessionId};
use crate::wire::{
    encode_presence_frame_into, PresenceEntryHeader, PresenceEntryRef, PresenceFrameHeader,
    PresenceOp, MAX_PRESENCE_ENTRIES, MAX_PRESENCE_FRAME_BYTES, MAX_PRESENCE_PAYLOAD_BYTES,
    PRESENCE_ENTRY_HEADER_LEN, PRESENCE_FLAG_HAS_CURSOR, PRESENCE_HEADER_LEN,
};

/// Default peer capacity for [`PresenceTable`].
pub const DEFAULT_MAX_PRESENCE_PEERS: usize = 256;

/// Hard upper bound on peers per room presence table (`4,096` peers = 1 MiB flat arena).
pub const HARD_MAX_PRESENCE_PEERS: usize = 4_096;

/// Default peer presence expiration window (`15_000 ms`).
pub const DEFAULT_PRESENCE_TTL_MS: u64 = 15_000;

/// Default client idle heartbeat interval (`5_000 ms`).
pub const DEFAULT_PRESENCE_HEARTBEAT_MS: u64 = 5_000;

/// Default client coalescing flush interval (`33 ms` ≈ 30 Hz).
pub const DEFAULT_PRESENCE_INTERVAL_MS: u64 = 33;

/// RFC 1982 32-bit wrapping serial comparison: returns `true` iff `incoming` is strictly newer
/// than `current` (`0 < incoming.wrapping_sub(current) < 2^31`).
#[inline]
pub const fn seq_is_newer(incoming: u32, current: u32) -> bool {
    let diff = incoming.wrapping_sub(current);
    diff != 0 && diff < (1u32 << 31)
}

/// 48-byte `#[repr(C)]` POD metadata slot stored densely in [`PresenceTable`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresenceSlotMeta {
    pub peer_id: PeerId,
    pub session_id: Option<SessionId>,
    pub seq: u32,
    pub last_seen_ms: u64,
    pub custom_hash: u64,
    pub cursor_x: f32,
    pub cursor_y: f32,
    pub flags: u16,
    pub custom_len: u16,
    pub active: u8,
    pub meta_dirty: u8,
    pub cursor_dirty: u8,
    pub _pad: u8,
}

impl PresenceSlotMeta {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            peer_id: PeerId::SEED,
            session_id: None,
            seq: 0,
            last_seen_ms: 0,
            custom_hash: 0,
            cursor_x: f32::from_bits(CANONICAL_F32_NAN_BITS),
            cursor_y: f32::from_bits(CANONICAL_F32_NAN_BITS),
            flags: 0,
            custom_len: 0,
            active: 0,
            meta_dirty: 0,
            cursor_dirty: 0,
            _pad: 0,
        }
    }

    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active != 0
    }

    #[inline]
    pub const fn cursor(&self) -> Option<(f32, f32)> {
        if (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0 {
            Some((self.cursor_x, self.cursor_y))
        } else {
            None
        }
    }

    #[inline]
    pub const fn to_entry_header(&self) -> PresenceEntryHeader {
        let (x_bits, y_bits) = if (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0 {
            (
                canonical_f32_bits(self.cursor_x),
                canonical_f32_bits(self.cursor_y),
            )
        } else {
            (CANONICAL_F32_NAN_BITS, CANONICAL_F32_NAN_BITS)
        };
        PresenceEntryHeader {
            peer_id: self.peer_id,
            seq: self.seq,
            cursor_x_bits: x_bits,
            cursor_y_bits: y_bits,
            flags: self.flags,
            meta_len: self.custom_len,
        }
    }
}

/// Outcome returned by [`PresenceTable::ingest_update`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceIngestOutcome {
    /// New peer acquired a slot in the table.
    Joined,
    /// Existing peer updated in place (0 heap allocations).
    Updated {
        meta_changed: bool,
        cursor_changed: bool,
    },
    /// Peer advertised `PRESENCE_FLAG_LEAVING` and was evicted immediately.
    PeerLeft,
    /// Out-of-order or duplicate datagram rejected by RFC 1982 `seq` filter.
    StaleIgnored,
}

/// Reusable scratch buffers for zero-allocation presence tick flushing and TTL sweeps.
#[derive(Debug, Default)]
pub struct PresenceTickScratch {
    pub dirty_indices: Vec<usize>,
    pub expired_peers: Vec<PeerId>,
    pub wire_buf: Vec<u8>,
    pub frame_ranges: Vec<(usize, usize)>,
}

impl PresenceTickScratch {
    /// Pre-allocates scratch capacity for `max_peers` so steady-state ticks perform 0 heap allocs.
    pub fn with_capacity(max_peers: usize) -> Self {
        let cap = max_peers.clamp(1, HARD_MAX_PRESENCE_PEERS);
        Self {
            dirty_indices: Vec::with_capacity(cap),
            expired_peers: Vec::with_capacity(cap),
            wire_buf: Vec::with_capacity(
                cap.saturating_mul(PRESENCE_ENTRY_HEADER_LEN + 64) + MAX_PRESENCE_FRAME_BYTES,
            ),
            frame_ranges: Vec::with_capacity(cap / 2 + 4),
        }
    }

    #[inline]
    pub fn frame_slice(&self, index: usize) -> Option<&[u8]> {
        let &(start, end) = self.frame_ranges.get(index)?;
        self.wire_buf.get(start..end)
    }
}

/// Hard-bounded presence store backed by 48-byte POD slots, one flat pre-allocated
/// `max_peers * 256 B` metadata arena, and a `u64` dirty bitset.
pub struct PresenceTable {
    max_peers: usize,
    ttl_ms: u64,
    slots: Vec<PresenceSlotMeta>,
    custom_arena: Vec<u8>,
    dirty_words: Vec<u64>,
    free_slots: Vec<u32>,
    peer_to_slot: HashMap<PeerId, u32, IdentityBuildHasher>,
    session_to_slot: HashMap<SessionId, u32, IdentityBuildHasher>,
    active_count: usize,
}

impl PresenceTable {
    /// Allocates all presence slots, flat custom-payload arena, dirty bitset, and hash maps
    /// up front so steady-state updates and ticks perform 0 heap allocations.
    pub fn new(max_peers: usize, ttl_ms: u64) -> Self {
        let cap = max_peers.clamp(1, HARD_MAX_PRESENCE_PEERS);
        let word_count = cap.div_ceil(64);
        let mut free_slots = Vec::with_capacity(cap);
        for idx in (0..cap).rev() {
            free_slots.push(idx as u32);
        }
        Self {
            max_peers: cap,
            ttl_ms,
            slots: vec![PresenceSlotMeta::empty(); cap],
            custom_arena: vec![0u8; cap * MAX_PRESENCE_PAYLOAD_BYTES],
            dirty_words: vec![0u64; word_count],
            free_slots,
            peer_to_slot: HashMap::with_capacity_and_hasher(cap, IdentityBuildHasher),
            session_to_slot: HashMap::with_capacity_and_hasher(cap, IdentityBuildHasher),
            active_count: 0,
        }
    }

    #[inline]
    pub const fn max_peers(&self) -> usize {
        self.max_peers
    }

    #[inline]
    pub const fn ttl_ms(&self) -> u64 {
        self.ttl_ms
    }

    #[inline]
    pub const fn active_count(&self) -> usize {
        self.active_count
    }

    #[inline]
    pub fn get(&self, peer_id: PeerId) -> Option<(&PresenceSlotMeta, &[u8])> {
        let &idx = self.peer_to_slot.get(&peer_id)?;
        let slot = self.slots.get(idx as usize)?;
        if !slot.is_active() {
            return None;
        }
        Some((slot, self.arena_slice(idx as usize, slot.custom_len)))
    }

    #[inline]
    pub fn get_by_session(&self, session_id: SessionId) -> Option<(&PresenceSlotMeta, &[u8])> {
        let &idx = self.session_to_slot.get(&session_id)?;
        let slot = self.slots.get(idx as usize)?;
        if !slot.is_active() {
            return None;
        }
        Some((slot, self.arena_slice(idx as usize, slot.custom_len)))
    }

    /// Iterates over all active peers and their zero-copy metadata slices.
    pub fn iter_active(&self) -> impl Iterator<Item = (&PresenceSlotMeta, &[u8])> {
        self.slots
            .iter()
            .enumerate()
            .filter(|&(_, slot)| slot.is_active())
            .map(|(idx, slot)| (slot, self.arena_slice(idx, slot.custom_len)))
    }

    /// Ingests one validated [`PresenceEntryRef`] in place (0 heap allocations in steady state).
    pub fn ingest_update(
        &mut self,
        session_id: Option<SessionId>,
        entry: PresenceEntryRef<'_>,
        now_ms: u64,
    ) -> Result<PresenceIngestOutcome, SyncError> {
        entry.header.validate()?;
        if entry.meta.len() > MAX_PRESENCE_PAYLOAD_BYTES {
            return Err(SyncError::PayloadTooLarge {
                kind: "presence_meta",
                len: entry.meta.len(),
                max: MAX_PRESENCE_PAYLOAD_BYTES,
            });
        }
        if usize::from(entry.header.meta_len) != entry.meta.len() {
            return Err(SyncError::InvalidValue(
                "presence entry header.meta_len mismatch",
            ));
        }

        let peer_id = entry.header.peer_id;
        if let Some(&slot_u32) = self.peer_to_slot.get(&peer_id) {
            let idx = slot_u32 as usize;
            if !seq_is_newer(entry.header.seq, self.slots[idx].seq) {
                return Ok(PresenceIngestOutcome::StaleIgnored);
            }
            if entry.header.is_leaving() {
                let _ = self.evict_slot(idx);
                return Ok(PresenceIngestOutcome::PeerLeft);
            }

            let new_hash = xxh64(entry.meta, 0);
            let old_len = self.slots[idx].custom_len;
            let old_hash = self.slots[idx].custom_hash;
            let meta_changed = old_len != entry.header.meta_len
                || old_hash != new_hash
                || self.arena_slice(idx, old_len) != entry.meta;

            let old_cursor_flag = self.slots[idx].flags & PRESENCE_FLAG_HAS_CURSOR;
            let new_cursor_flag = entry.header.flags & PRESENCE_FLAG_HAS_CURSOR;
            let cursor_changed = old_cursor_flag != new_cursor_flag
                || canonical_f32_bits(self.slots[idx].cursor_x) != entry.header.cursor_x_bits
                || canonical_f32_bits(self.slots[idx].cursor_y) != entry.header.cursor_y_bits;

            let old_session = self.slots[idx].session_id;
            if old_session != session_id {
                if let Some(old_sid) = old_session {
                    self.session_to_slot.remove(&old_sid);
                }
                if let Some(new_sid) = session_id {
                    self.session_to_slot.insert(new_sid, slot_u32);
                }
            }

            self.write_arena(idx, entry.meta);
            let slot = &mut self.slots[idx];
            slot.session_id = session_id;
            slot.seq = entry.header.seq;
            slot.last_seen_ms = now_ms;
            slot.custom_hash = new_hash;
            slot.cursor_x = f32::from_bits(entry.header.cursor_x_bits);
            slot.cursor_y = f32::from_bits(entry.header.cursor_y_bits);
            slot.flags = entry.header.flags;
            slot.custom_len = entry.header.meta_len;
            if meta_changed {
                slot.meta_dirty = 1;
            }
            if cursor_changed {
                slot.cursor_dirty = 1;
            }
            self.set_dirty_bit(idx);
            return Ok(PresenceIngestOutcome::Updated {
                meta_changed,
                cursor_changed,
            });
        }

        if entry.header.is_leaving() {
            return Ok(PresenceIngestOutcome::StaleIgnored);
        }

        let Some(slot_u32) = self.free_slots.pop() else {
            return Err(SyncError::RoomFull {
                max_peers: self.max_peers,
            });
        };
        let idx = slot_u32 as usize;
        let new_hash = xxh64(entry.meta, 0);
        self.write_arena(idx, entry.meta);
        self.slots[idx] = PresenceSlotMeta {
            peer_id,
            session_id,
            seq: entry.header.seq,
            last_seen_ms: now_ms,
            custom_hash: new_hash,
            cursor_x: f32::from_bits(entry.header.cursor_x_bits),
            cursor_y: f32::from_bits(entry.header.cursor_y_bits),
            flags: entry.header.flags,
            custom_len: entry.header.meta_len,
            active: 1,
            meta_dirty: 1,
            cursor_dirty: u8::from(entry.header.has_cursor()),
            _pad: 0,
        };
        self.peer_to_slot.insert(peer_id, slot_u32);
        if let Some(sid) = session_id {
            self.session_to_slot.insert(sid, slot_u32);
        }
        self.active_count += 1;
        self.set_dirty_bit(idx);
        Ok(PresenceIngestOutcome::Joined)
    }

    /// Removes the peer bound to `session_id` in O(1), returning its [`PeerId`] if present.
    pub fn remove_by_session(&mut self, session_id: SessionId) -> Option<PeerId> {
        let slot_u32 = self.session_to_slot.get(&session_id).copied()?;
        self.evict_slot(slot_u32 as usize)
    }

    /// Removes `peer_id` in O(1), returning `true` if it was active.
    pub fn remove_peer(&mut self, peer_id: PeerId) -> bool {
        let Some(slot_u32) = self.peer_to_slot.get(&peer_id).copied() else {
            return false;
        };
        self.evict_slot(slot_u32 as usize).is_some()
    }

    /// Sweeps peers whose `now_ms - last_seen_ms > ttl_ms`, evicting them in O(1) each and
    /// appending their [`PeerId`]s to `expired_out` (0 allocs when `expired_out` has capacity).
    pub fn sweep_expired(&mut self, now_ms: u64, expired_out: &mut Vec<PeerId>) -> usize {
        expired_out.clear();
        for idx in 0..self.max_peers {
            let slot = self.slots[idx];
            if slot.is_active()
                && now_ms.saturating_sub(slot.last_seen_ms) > self.ttl_ms
                && let Some(peer_id) = self.evict_slot(idx)
            {
                expired_out.push(peer_id);
            }
        }
        expired_out.len()
    }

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
        scratch.dirty_indices.clear();
        scratch.wire_buf.clear();
        scratch.frame_ranges.clear();
        for (idx, slot) in self.slots.iter().enumerate() {
            if slot.is_active() {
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

    fn pack_indices_into(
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

    fn evict_slot(&mut self, idx: usize) -> Option<PeerId> {
        let slot = self.slots.get_mut(idx)?;
        if !slot.is_active() {
            return None;
        }
        let peer_id = slot.peer_id;
        let session_id = slot.session_id;
        *slot = PresenceSlotMeta::empty();
        self.peer_to_slot.remove(&peer_id);
        if let Some(sid) = session_id {
            self.session_to_slot.remove(&sid);
        }
        self.clear_dirty_bit(idx);
        self.free_slots.push(idx as u32);
        self.active_count = self.active_count.saturating_sub(1);
        Some(peer_id)
    }

    #[inline]
    fn arena_slice(&self, idx: usize, len: u16) -> &[u8] {
        let base = idx * MAX_PRESENCE_PAYLOAD_BYTES;
        &self.custom_arena[base..base + usize::from(len)]
    }

    #[inline]
    fn write_arena(&mut self, idx: usize, meta: &[u8]) {
        let base = idx * MAX_PRESENCE_PAYLOAD_BYTES;
        self.custom_arena[base..base + meta.len()].copy_from_slice(meta);
    }

    #[inline]
    fn set_dirty_bit(&mut self, idx: usize) {
        let word = idx >> 6;
        if let Some(w) = self.dirty_words.get_mut(word) {
            *w |= 1u64 << (idx & 63);
        }
    }

    #[inline]
    fn clear_dirty_bit(&mut self, idx: usize) {
        let word = idx >> 6;
        if let Some(w) = self.dirty_words.get_mut(word) {
            *w &= !(1u64 << (idx & 63));
        }
    }
}

const _: () = {
    assert!(size_of::<PresenceSlotMeta>() == 48);
    assert!(align_of::<PresenceSlotMeta>() == 8);
    assert!(offset_of!(PresenceSlotMeta, peer_id) == 0);
    assert!(offset_of!(PresenceSlotMeta, session_id) == 8);
    assert!(offset_of!(PresenceSlotMeta, seq) == 12);
    assert!(offset_of!(PresenceSlotMeta, last_seen_ms) == 16);
    assert!(offset_of!(PresenceSlotMeta, custom_hash) == 24);
    assert!(offset_of!(PresenceSlotMeta, cursor_x) == 32);
    assert!(offset_of!(PresenceSlotMeta, cursor_y) == 36);
    assert!(offset_of!(PresenceSlotMeta, flags) == 40);
    assert!(offset_of!(PresenceSlotMeta, custom_len) == 42);
    assert!(offset_of!(PresenceSlotMeta, active) == 44);
    assert!(offset_of!(PresenceSlotMeta, meta_dirty) == 45);
    assert!(offset_of!(PresenceSlotMeta, cursor_dirty) == 46);
    assert!(offset_of!(PresenceSlotMeta, _pad) == 47);
};
