//! Bounded content-hash upload table (`xxh64`) with recency-based eviction and stable slot reuse
//! for animated pixel surfaces.

use std::ops::{Deref, DerefMut};
use std::sync::Mutex;

/// Typed handle identifying an uploaded terminal raster slot (`0` = invalid / none).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RasterId(pub u32);

impl RasterId {
    /// Sentinel value representing no uploaded raster.
    pub const NONE: Self = Self(0);

    /// Raw non-zero slot number.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Compact 16-bit tag stored in [`crate::Cell::raster_id`] (`1..=u16::MAX`).
    #[inline]
    pub const fn cell_tag(self) -> u16 {
        if self.0 == 0 {
            0
        } else {
            ((self.0 - 1) % (u16::MAX as u32) + 1) as u16
        }
    }
}

/// Content + geometry + protocol key identifying a cached raster upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UploadKey {
    /// `xxh64` hash of tightly packed RGBA8 bytes + pixel dimensions.
    pub content_hash: u64,
    /// Pixel width.
    pub px_width: u32,
    /// Pixel height.
    pub px_height: u32,
    /// Placement width in terminal columns.
    pub cols: u16,
    /// Placement height in terminal rows.
    pub rows: u16,
    /// Active protocol discriminant.
    pub protocol_tag: u8,
}

/// One retained entry inside [`UploadTable`].
#[derive(Debug, Clone)]
pub struct UploadEntry {
    /// Assigned terminal slot id.
    pub id: RasterId,
    /// Optional caller-supplied stable key for in-place slot reuse (`0` = content-addressed only).
    pub stable_key: u64,
    /// Content + geometry key.
    pub key: UploadKey,
    /// Cached encoded payload (for iTerm2 / Sixel re-emission on move/full-redraw; empty for Kitty
    /// since the terminal retains transmitted slots by id).
    pub payload: Vec<u8>,
    /// Approximate memory footprint (encoded bytes or pixel payload estimate for Kitty).
    pub footprint_bytes: usize,
    /// Monotonic recency tick updated on every lookup or insert.
    pub last_tick: u64,
}

/// Bounded recency-evicting table of uploaded terminal rasters.
#[derive(Debug)]
pub struct UploadTable {
    entries: Vec<UploadEntry>,
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    next_id: u32,
    tick: u64,
    pending_kitty_deletes: Vec<RasterId>,
    evictions: u64,
}

impl UploadTable {
    /// Creates a bounded upload table holding at most `max_entries` entries and `max_bytes` bytes.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: Vec::with_capacity(max_entries.min(64)),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(4096),
            total_bytes: 0,
            next_id: 1,
            tick: 0,
            pending_kitty_deletes: Vec::new(),
            evictions: 0,
        }
    }

    /// Number of currently retained entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no entries are retained.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total tracked byte footprint across retained entries.
    #[inline]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Cumulative eviction count since creation or reset.
    #[inline]
    pub const fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Clears all entries and queues Kitty deletions for any live Kitty entries.
    pub fn clear(&mut self, queue_kitty_deletes: bool) {
        if queue_kitty_deletes {
            for e in &self.entries {
                if is_kitty_tag(e.key.protocol_tag) {
                    self.pending_kitty_deletes.push(e.id);
                }
            }
        }
        self.entries.clear();
        self.total_bytes = 0;
    }

    /// Drains queued Kitty slot IDs evicted since the last flush.
    #[inline]
    pub fn drain_kitty_deletes(&mut self) -> std::vec::Drain<'_, RasterId> {
        self.pending_kitty_deletes.drain(..)
    }

    /// Returns `true` when Kitty deletions are queued.
    #[inline]
    pub fn has_pending_deletes(&self) -> bool {
        !self.pending_kitty_deletes.is_empty()
    }

    #[inline]
    fn bump_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    #[inline]
    fn alloc_id(&mut self) -> RasterId {
        // Keep ids within 24-bit positive range (1..=0x00FF_FFFF) so Kitty placeholders always fit
        // inline in 2 diacritics without needing a 3rd diacritic, skipping any live id on wrap.
        for _ in 0..=self.entries.len() {
            let id = self.next_id;
            self.next_id = if id >= 0x00FF_FFFF { 1 } else { id + 1 };
            let candidate = RasterId(id);
            if !self.entries.iter().any(|e| e.id == candidate) {
                return candidate;
            }
        }
        RasterId(self.next_id)
    }

    /// Resolves the [`RasterId`] that will be used for `(stable_key, protocol_tag)` without
    /// modifying the table yet (so callers can roll back cleanly if encoding/upload fails).
    pub fn reserve_id(&mut self, stable_key: u64, protocol_tag: u8) -> RasterId {
        if stable_key != 0
            && let Some(e) = self
                .entries
                .iter()
                .find(|e| e.stable_key == stable_key && e.key.protocol_tag == protocol_tag)
        {
            return e.id;
        }
        self.alloc_id()
    }

    /// Looks up an exact `(key, stable_key)` match, refreshing its recency tick with zero
    /// allocations.
    pub fn lookup(&mut self, key: UploadKey, stable_key: u64) -> Option<RasterId> {
        let tick = self.bump_tick();
        for entry in &mut self.entries {
            if entry.key == key && entry.stable_key == stable_key {
                entry.last_tick = tick;
                return Some(entry.id);
            }
        }
        None
    }

    /// Looks up an existing entry by `stable_key` (`!= 0`), `protocol_tag`, and exact cell
    /// dimensions `(cols, rows)` regardless of content hash (used to drop/coalesce animated
    /// updates under stdout backpressure without reusing a mismatched-size slot).
    pub fn lookup_stable(
        &mut self,
        stable_key: u64,
        protocol_tag: u8,
        cols: u16,
        rows: u16,
    ) -> Option<RasterId> {
        if stable_key == 0 {
            return None;
        }
        let tick = self.bump_tick();
        for entry in &mut self.entries {
            if entry.stable_key == stable_key
                && entry.key.protocol_tag == protocol_tag
                && entry.key.cols == cols
                && entry.key.rows == rows
            {
                entry.last_tick = tick;
                return Some(entry.id);
            }
        }
        None
    }

    /// Looks up an entry by its [`RasterId`] to read cached encoded payload bytes.
    #[inline]
    pub fn get_by_id(&self, id: RasterId) -> Option<&UploadEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Inserts or updates a slot using a previously reserved [`RasterId`].
    pub fn upsert_with_id(
        &mut self,
        id: RasterId,
        key: UploadKey,
        stable_key: u64,
        payload: Vec<u8>,
        footprint_bytes: usize,
    ) -> RasterId {
        let tick = self.bump_tick();
        if stable_key != 0
            && let Some(idx) = self
                .entries
                .iter()
                .position(|e| e.stable_key == stable_key && e.key.protocol_tag == key.protocol_tag)
        {
            self.total_bytes = self.total_bytes.saturating_sub(self.entries[idx].footprint_bytes);
            self.entries[idx].key = key;
            self.entries[idx].payload = payload;
            self.entries[idx].footprint_bytes = footprint_bytes;
            self.entries[idx].last_tick = tick;
            self.total_bytes = self.total_bytes.saturating_add(footprint_bytes);
            let existing = self.entries[idx].id;
            self.evict_excess(Some(existing));
            return existing;
        }

        self.entries.push(UploadEntry {
            id,
            stable_key,
            key,
            payload,
            footprint_bytes,
            last_tick: tick,
        });
        self.total_bytes = self.total_bytes.saturating_add(footprint_bytes);
        self.evict_excess(Some(id));
        id
    }

    /// Inserts or updates a slot. When `stable_key != 0` and an existing slot with the same
    /// `stable_key` and protocol exists, it reuses that [`RasterId`] in place (ideal for Kitty
    /// animated surfaces so `U+10EEEE` grid cells do not change).
    pub fn upsert(
        &mut self,
        key: UploadKey,
        stable_key: u64,
        payload: Vec<u8>,
        footprint_bytes: usize,
    ) -> RasterId {
        let id = self.reserve_id(stable_key, key.protocol_tag);
        self.upsert_with_id(id, key, stable_key, payload, footprint_bytes)
    }

    fn evict_excess(&mut self, protect: Option<RasterId>) {
        while self.entries.len() > self.max_entries
            || (self.total_bytes > self.max_bytes && self.entries.len() > 1)
        {
            let victim = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| Some(e.id) != protect)
                .min_by_key(|(_, e)| e.last_tick)
                .map(|(idx, _)| idx);
            let Some(idx) = victim else {
                break;
            };
            let removed = self.entries.swap_remove(idx);
            self.total_bytes = self.total_bytes.saturating_sub(removed.footprint_bytes);
            self.evictions = self.evictions.saturating_add(1);
            if is_kitty_tag(removed.key.protocol_tag) {
                self.pending_kitty_deletes.push(removed.id);
            }
        }
    }
}

#[inline]
const fn is_kitty_tag(tag: u8) -> bool {
    tag == 1 || tag == 2
}

struct NodeScratchEntry<T> {
    node_raw: u32,
    last_tick: u64,
    value: T,
}

/// Bounded per-node recency-evicting scratch pool preventing multi-node buffer thrashing and
/// heap reallocations in steady-state raster leaf plugins.
pub struct NodeScratchPool<T> {
    entries: Vec<NodeScratchEntry<T>>,
    max_entries: usize,
    tick: u64,
}

impl<T: Default> NodeScratchPool<T> {
    /// Creates a bounded scratch pool holding at most `max_entries` per-node slots.
    #[must_use]
    pub fn new(max_entries: usize) -> Self {
        let cap = max_entries.max(1);
        Self {
            entries: Vec::with_capacity(cap.min(16)),
            max_entries: cap,
            tick: 0,
        }
    }

    /// Returns mutable access to the scratch slot for `node_raw` plus a boolean `is_rebound`
    /// indicating whether an evicted slot was reassigned to `node_raw` (callers should clear
    /// per-node cache keys when `is_rebound` is `true`).
    pub fn slot_for(&mut self, node_raw: u32) -> (&mut T, bool) {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        if let Some(idx) = self.entries.iter().position(|e| e.node_raw == node_raw) {
            self.entries[idx].last_tick = tick;
            return (&mut self.entries[idx].value, false);
        }
        if self.entries.len() < self.max_entries {
            self.entries.push(NodeScratchEntry {
                node_raw,
                last_tick: tick,
                value: T::default(),
            });
            let idx = self.entries.len() - 1;
            return (&mut self.entries[idx].value, true);
        }
        let victim = self
            .entries
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| e.last_tick)
            .map_or(0, |(i, _)| i);
        let entry = &mut self.entries[victim];
        entry.node_raw = node_raw;
        entry.last_tick = tick;
        (&mut entry.value, true)
    }

    /// Takes ownership of the scratch value for `node_raw` (leaving `T::default()` in the slot)
    /// and returns `(value, is_rebound)` so callers can drop any surrounding mutex before invoking
    /// user callbacks, GPU work, or painting.
    pub fn take_slot(&mut self, node_raw: u32) -> (T, bool) {
        let (slot, rebound) = self.slot_for(node_raw);
        (std::mem::take(slot), rebound)
    }

    /// Restores a scratch value previously taken via [`Self::take_slot`] into `node_raw`'s slot
    /// with zero steady-state allocations.
    pub fn put_slot(&mut self, node_raw: u32, value: T) {
        let (slot, _) = self.slot_for(node_raw);
        *slot = value;
    }

    /// Leases `node_raw`'s scratch slot out of `pool` without holding `pool`'s mutex while the
    /// returned [`PoolSlotLease`] is alive, automatically restoring it on drop (zero steady-state
    /// allocations).
    pub fn lease(pool: &Mutex<Self>, node_raw: u32) -> (PoolSlotLease<'_, T>, bool) {
        let (value, rebound) = pool
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take_slot(node_raw);
        (
            PoolSlotLease {
                pool,
                node_raw,
                value,
            },
            rebound,
        )
    }
}

/// Lock-free-paint RAII lease returned by [`NodeScratchPool::lease`].
///
/// The pool mutex is locked briefly to swap the slot out and briefly on [`Drop`] to swap it back,
/// so external user callbacks, GPU drivers, and `TuiPainter` calls never run under the lock.
pub struct PoolSlotLease<'a, T: Default> {
    pool: &'a Mutex<NodeScratchPool<T>>,
    node_raw: u32,
    value: T,
}

impl<T: Default> Deref for PoolSlotLease<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.value
    }
}

impl<T: Default> DerefMut for PoolSlotLease<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.value
    }
}

impl<T: Default> Drop for PoolSlotLease<'_, T> {
    fn drop(&mut self) {
        let val = std::mem::take(&mut self.value);
        self.pool
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .put_slot(self.node_raw, val);
    }
}

/// Lock-free-paint RAII lease taking a `T: Default` scratch buffer out of a `Mutex<T>` via
/// `std::mem::take` and swapping it back on [`Drop`] (zero steady-state allocations).
pub struct ScratchLease<'a, T: Default> {
    mutex: &'a Mutex<T>,
    value: T,
}

impl<'a, T: Default> ScratchLease<'a, T> {
    /// Briefly locks `mutex`, swaps out its value via `std::mem::take`, and unlocks immediately.
    #[inline]
    pub fn take(mutex: &'a Mutex<T>) -> Self {
        let value = std::mem::take(&mut *mutex.lock().unwrap_or_else(|e| e.into_inner()));
        Self { mutex, value }
    }
}

impl<T: Default> Deref for ScratchLease<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.value
    }
}

impl<T: Default> DerefMut for ScratchLease<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.value
    }
}

impl<T: Default> Drop for ScratchLease<'_, T> {
    fn drop(&mut self) {
        let val = std::mem::take(&mut self.value);
        *self.mutex.lock().unwrap_or_else(|e| e.into_inner()) = val;
    }
}
