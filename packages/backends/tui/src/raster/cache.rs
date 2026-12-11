//! Bounded content-hash upload table (`xxh64`) with recency-based eviction and stable slot reuse
//! for animated pixel surfaces.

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
        let id = self.next_id;
        // Keep ids within 24-bit positive range (1..=0x00FF_FFFF) so Kitty placeholders always fit
        // inline in 2 diacritics without needing a 3rd diacritic.
        self.next_id = if id >= 0x00FF_FFFF { 1 } else { id + 1 };
        RasterId(id)
    }

    /// Looks up an exact `(key, stable_key)` match, refreshing its recency tick with zero
    /// allocations.
    pub fn lookup(&mut self, key: UploadKey, stable_key: u64) -> Option<RasterId> {
        let tick = self.bump_tick();
        for entry in &mut self.entries {
            if entry.key == key && (stable_key == 0 || entry.stable_key == stable_key) {
                entry.last_tick = tick;
                return Some(entry.id);
            }
        }
        None
    }

    /// Looks up an existing entry by `stable_key` (`!= 0`) regardless of content hash (used to
    /// drop/coalesce animated updates under stdout backpressure or reuse the same Kitty slot ID).
    pub fn lookup_stable(&mut self, stable_key: u64, protocol_tag: u8) -> Option<RasterId> {
        if stable_key == 0 {
            return None;
        }
        let tick = self.bump_tick();
        for entry in &mut self.entries {
            if entry.stable_key == stable_key && entry.key.protocol_tag == protocol_tag {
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
            let id = self.entries[idx].id;
            self.evict_excess(Some(id));
            return id;
        }

        let id = self.alloc_id();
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
