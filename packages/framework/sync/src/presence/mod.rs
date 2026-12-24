//! Hard-bounded, zero-allocation steady-state `PresenceTable` (48-byte POD slots + flat
//! pre-allocated `max_peers * 256 B` metadata arena + `u64` dirty bitset) and client-side
//! [`PresenceThrottler`].

mod meta_codec;
mod selection;
pub mod state;
mod throttler;
mod tick;

use core::mem::{align_of, offset_of, size_of};
use std::collections::HashMap;

use nativeview_codec::{canonical_f32_bits, CANONICAL_F32_NAN_BITS};
use nativeview_hash::xxh64;
use nativeview_crdt::PeerId;

pub use meta_codec::{decode_presence_meta, encode_presence_meta_into};
pub use selection::SyncedSelection;
pub use throttler::PresenceThrottler;
pub use tick::PresenceTickScratch;

use crate::error::SyncError;
use crate::handles::{SeededKeyBuildHasher, SessionId};
use crate::wire::{
    PresenceEntryHeader, PresenceEntryRef, MAX_PRESENCE_PAYLOAD_BYTES, PRESENCE_FLAG_HAS_CURSOR,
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
    /// Identifier of the peer occupying this slot.
    pub peer_id: PeerId,
    /// Optional bound transport [`SessionId`] for O(1) disconnect eviction.
    pub session_id: Option<SessionId>,
    /// Latest accepted RFC 1982 presence sequence number.
    pub seq: u32,
    /// Wall-clock timestamp (ms) when this peer was last updated.
    pub last_seen_ms: u64,
    /// `XXH64` hash of the stored custom metadata bytes.
    pub custom_hash: u64,
    /// Latest cursor X coordinate (canonical quiet NaN when absent).
    pub cursor_x: f32,
    /// Latest cursor Y coordinate (canonical quiet NaN when absent).
    pub cursor_y: f32,
    /// Bitmask of `PRESENCE_FLAG_*` flags.
    pub flags: u16,
    /// Byte length of the peer's custom metadata slice in the flat arena.
    pub custom_len: u16,
    /// Non-zero when this slot is currently occupied by an active peer.
    pub active: u8,
    /// Non-zero when metadata changed since the last presence tick flush.
    pub meta_dirty: u8,
    /// Non-zero when cursor coordinates changed since the last presence tick flush.
    pub cursor_dirty: u8,
    /// Explicit struct alignment padding byte (always `0`).
    pub _pad: u8,
}

impl PresenceSlotMeta {
    /// Returns a zeroed inactive presence slot with canonical quiet-NaN cursor bits.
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

    /// Returns `true` when this slot holds an active peer.
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active != 0
    }

    /// Returns `(cursor_x, cursor_y)` when [`PRESENCE_FLAG_HAS_CURSOR`] is set.
    #[inline]
    pub const fn cursor(&self) -> Option<(f32, f32)> {
        if (self.flags & PRESENCE_FLAG_HAS_CURSOR) != 0 {
            Some((self.cursor_x, self.cursor_y))
        } else {
            None
        }
    }

    /// Converts this slot's metadata into a wire [`PresenceEntryHeader`].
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
        /// `true` if the peer's custom metadata bytes changed.
        meta_changed: bool,
        /// `true` if the peer's cursor visibility or coordinates changed.
        cursor_changed: bool,
    },
    /// Peer advertised `PRESENCE_FLAG_LEAVING` and was evicted immediately.
    PeerLeft,
    /// Out-of-order or duplicate datagram rejected by RFC 1982 `seq` filter.
    StaleIgnored,
}

/// Hard-bounded presence store backed by 48-byte POD slots, one flat pre-allocated
/// `max_peers * 256 B` metadata arena, and a `u64` dirty bitset.
pub struct PresenceTable {
    pub(crate) max_peers: usize,
    pub(crate) ttl_ms: u64,
    pub(crate) slots: Vec<PresenceSlotMeta>,
    pub(crate) custom_arena: Vec<u8>,
    pub(crate) dirty_words: Vec<u64>,
    free_slots: Vec<u32>,
    peer_to_slot: HashMap<PeerId, u32, SeededKeyBuildHasher>,
    session_to_slot: HashMap<SessionId, u32, SeededKeyBuildHasher>,
    /// Bounded tombstone table `(last_seq, evicted_ms)` blocking stale in-flight UDP updates
    /// received shortly after reliable `PeerLeft`.
    recently_left: HashMap<PeerId, (u32, u64), SeededKeyBuildHasher>,
    active_count: usize,
    ui_meta_dirty: bool,
    ui_cursor_dirty: bool,
}

impl PresenceTable {
    /// Allocates all presence slots, flat custom-payload arena, dirty bitset, and seeded hash
    /// maps up front so steady-state updates and ticks perform 0 heap allocations.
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
            peer_to_slot: HashMap::with_capacity_and_hasher(cap, SeededKeyBuildHasher::new_random()),
            session_to_slot: HashMap::with_capacity_and_hasher(
                cap,
                SeededKeyBuildHasher::new_random(),
            ),
            recently_left: HashMap::with_capacity_and_hasher(
                cap,
                SeededKeyBuildHasher::new_random(),
            ),
            active_count: 0,
            ui_meta_dirty: false,
            ui_cursor_dirty: false,
        }
    }

    /// Clears all active presence entries in place without freeing pre-allocated storage.
    pub fn clear(&mut self) {
        if self.active_count > 0 {
            self.ui_meta_dirty = true;
            self.ui_cursor_dirty = true;
        }
        self.slots.fill(PresenceSlotMeta::empty());
        self.dirty_words.fill(0);
        self.peer_to_slot.clear();
        self.session_to_slot.clear();
        self.recently_left.clear();
        self.free_slots.clear();
        for idx in (0..self.max_peers).rev() {
            self.free_slots.push(idx as u32);
        }
        self.active_count = 0;
    }

    /// Returns `(meta_dirty, cursor_dirty)` and resets both UI dirty flags in O(1) (0 allocs).
    ///
    /// `meta_dirty` is set ONLY on peer join, leave, TTL expiry, clear, or metadata byte change;
    /// pure cursor moves set `cursor_dirty` alone so UI components reading peer counts/metadata
    /// skip 30 Hz pointer re-renders.
    #[inline]
    pub fn take_ui_dirty(&mut self) -> (bool, bool) {
        let out = (self.ui_meta_dirty, self.ui_cursor_dirty);
        self.ui_meta_dirty = false;
        self.ui_cursor_dirty = false;
        out
    }

    /// Peeks the current `(meta_dirty, cursor_dirty)` UI dirty flags without clearing them.
    #[inline]
    pub const fn ui_dirty(&self) -> (bool, bool) {
        (self.ui_meta_dirty, self.ui_cursor_dirty)
    }

    /// Returns the hard-bounded maximum peer capacity of this table.
    #[inline]
    pub const fn max_peers(&self) -> usize {
        self.max_peers
    }

    /// Returns the configured peer expiration TTL in milliseconds.
    #[inline]
    pub const fn ttl_ms(&self) -> u64 {
        self.ttl_ms
    }

    /// Returns the number of currently active peers in the table.
    #[inline]
    pub const fn active_count(&self) -> usize {
        self.active_count
    }

    /// Looks up an active peer's slot metadata and custom metadata slice by [`PeerId`].
    #[inline]
    pub fn get(&self, peer_id: PeerId) -> Option<(&PresenceSlotMeta, &[u8])> {
        let &idx = self.peer_to_slot.get(&peer_id)?;
        let slot = self.slots.get(idx as usize)?;
        if !slot.is_active() {
            return None;
        }
        Some((slot, self.arena_slice(idx as usize, slot.custom_len)))
    }

    /// Looks up an active peer's slot metadata and custom metadata slice by [`SessionId`].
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

    /// Ingests one validated `PresenceOp::Update` entry in place (0 heap allocations in steady state).
    pub fn ingest_update(
        &mut self,
        session_id: Option<SessionId>,
        entry: PresenceEntryRef<'_>,
        now_ms: u64,
    ) -> Result<PresenceIngestOutcome, SyncError> {
        self.ingest_entry(session_id, entry, now_ms, false)
    }

    /// Ingests one authoritative `PresenceOp::BatchSnapshot` entry from the reliable join stream.
    pub fn ingest_snapshot_entry(
        &mut self,
        entry: PresenceEntryRef<'_>,
        now_ms: u64,
    ) -> Result<PresenceIngestOutcome, SyncError> {
        self.ingest_entry(None, entry, now_ms, true)
    }

    fn ingest_entry(
        &mut self,
        session_id: Option<SessionId>,
        entry: PresenceEntryRef<'_>,
        now_ms: u64,
        is_snapshot: bool,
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
            if !is_snapshot && !seq_is_newer(entry.header.seq, self.slots[idx].seq) {
                return Ok(PresenceIngestOutcome::StaleIgnored);
            }
            if entry.header.is_leaving() {
                let _ = self.evict_slot(idx, Some(now_ms));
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
                if let Some(old_sid) = old_session
                    && self.session_to_slot.get(&old_sid) == Some(&slot_u32)
                {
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
                self.ui_meta_dirty = true;
            }
            if cursor_changed {
                slot.cursor_dirty = 1;
                self.ui_cursor_dirty = true;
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

        if !is_snapshot
            && let Some(&(last_seq, evicted_ms)) = self.recently_left.get(&peer_id)
        {
            if now_ms.saturating_sub(evicted_ms) <= self.ttl_ms
                && !seq_is_newer(entry.header.seq, last_seq)
            {
                return Ok(PresenceIngestOutcome::StaleIgnored);
            }
            self.recently_left.remove(&peer_id);
        } else if is_snapshot {
            self.recently_left.remove(&peer_id);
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
        self.ui_meta_dirty = true;
        self.ui_cursor_dirty = true;
        self.set_dirty_bit(idx);
        Ok(PresenceIngestOutcome::Joined)
    }

    /// Removes the peer bound to `session_id` in O(1), returning its [`PeerId`] if present.
    pub fn remove_by_session(&mut self, session_id: SessionId) -> Option<PeerId> {
        let slot_u32 = self.session_to_slot.get(&session_id).copied()?;
        self.evict_slot(slot_u32 as usize, None)
    }

    /// Removes `peer_id` in O(1), returning `true` if it was active.
    pub fn remove_peer(&mut self, peer_id: PeerId) -> bool {
        let Some(slot_u32) = self.peer_to_slot.get(&peer_id).copied() else {
            return false;
        };
        self.evict_slot(slot_u32 as usize, None).is_some()
    }

    /// Removes `peer_id` in O(1) and records its last `seq` until `now_ms + ttl_ms` so stale
    /// in-flight UDP updates arriving after reliable `PeerLeft` are ignored.
    pub fn remove_peer_at(&mut self, peer_id: PeerId, now_ms: u64) -> bool {
        let Some(slot_u32) = self.peer_to_slot.get(&peer_id).copied() else {
            return false;
        };
        self.evict_slot(slot_u32 as usize, Some(now_ms)).is_some()
    }

    /// Clears any `recently_left` tombstone for `peer_id` when the peer is re-admitted on an
    /// authenticated `JoinRoom` so fresh presence sequences (`seq = 1`) are accepted immediately.
    #[inline]
    pub fn clear_recently_left(&mut self, peer_id: PeerId) {
        self.recently_left.remove(&peer_id);
    }

    /// Sweeps peers whose `now_ms - last_seen_ms > ttl_ms`, evicting them in O(1) each and
    /// appending their [`PeerId`]s to `expired_out` (0 allocs when `expired_out` has capacity).
    pub fn sweep_expired(&mut self, now_ms: u64, expired_out: &mut Vec<PeerId>) -> usize {
        self.sweep_expired_inner(now_ms, expired_out, None)
    }

    /// Same as [`Self::sweep_expired`], additionally recording locally-bound expired peers
    /// (`slot.session_id.is_some()`) into `expired_local_out` with 0 heap allocations when warm.
    pub fn sweep_expired_split(
        &mut self,
        now_ms: u64,
        expired_out: &mut Vec<PeerId>,
        expired_local_out: &mut Vec<PeerId>,
    ) -> usize {
        self.sweep_expired_inner(now_ms, expired_out, Some(expired_local_out))
    }

    fn sweep_expired_inner(
        &mut self,
        now_ms: u64,
        expired_out: &mut Vec<PeerId>,
        mut expired_local_out: Option<&mut Vec<PeerId>>,
    ) -> usize {
        expired_out.clear();
        if let Some(local) = expired_local_out.as_deref_mut() {
            local.clear();
        }
        for idx in 0..self.max_peers {
            let slot = self.slots[idx];
            if slot.is_active()
                && now_ms.saturating_sub(slot.last_seen_ms) > self.ttl_ms
                && let Some(peer_id) = self.evict_slot(idx, Some(now_ms))
            {
                expired_out.push(peer_id);
                if slot.session_id.is_some()
                    && let Some(local) = expired_local_out.as_deref_mut()
                {
                    local.push(peer_id);
                }
            }
        }
        let ttl = self.ttl_ms;
        self.recently_left
            .retain(|_, &mut (_, evicted_ms)| now_ms.saturating_sub(evicted_ms) <= ttl);
        expired_out.len()
    }

    fn evict_slot(&mut self, idx: usize, record_left_ms: Option<u64>) -> Option<PeerId> {
        let slot = self.slots.get_mut(idx)?;
        if !slot.is_active() {
            return None;
        }
        let peer_id = slot.peer_id;
        let session_id = slot.session_id;
        let last_seq = slot.seq;
        *slot = PresenceSlotMeta::empty();
        self.peer_to_slot.remove(&peer_id);
        if let Some(sid) = session_id
            && self.session_to_slot.get(&sid) == Some(&(idx as u32))
        {
            self.session_to_slot.remove(&sid);
        }
        if let Some(now_ms) = record_left_ms
            && (self.recently_left.len() < self.max_peers || self.recently_left.contains_key(&peer_id))
        {
            self.recently_left.insert(peer_id, (last_seq, now_ms));
        }
        self.clear_dirty_bit(idx);
        self.free_slots.push(idx as u32);
        self.active_count = self.active_count.saturating_sub(1);
        self.ui_meta_dirty = true;
        self.ui_cursor_dirty = true;
        Some(peer_id)
    }

    #[inline]
    pub(crate) fn arena_slice(&self, idx: usize, len: u16) -> &[u8] {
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
