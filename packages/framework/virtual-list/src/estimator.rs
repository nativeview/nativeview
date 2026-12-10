//! Item identity, layout signatures, per-type running averages, and signature-checked LRU cache.

use nativeview_hash::{PRIME1, Xxh64Hasher, xxh64};

use crate::px::{MIN_ITEM_PX16, Px16};

/// Stable 64-bit identity key for a virtual list item.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemKey(pub u64);

impl ItemKey {
    /// Wraps a raw `u64` identifier.
    #[inline(always)]
    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw `u64` identifier.
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Derives a deterministic key from arbitrary bytes using Cyan4973 `xxh64`.
    #[inline]
    pub const fn from_hash(bytes: &[u8]) -> Self {
        Self(xxh64(bytes, 0))
    }

    /// Derives a deterministic key from a UTF-8 string using Cyan4973 `xxh64`.
    #[inline]
    pub const fn from_str_hash(text: &str) -> Self {
        Self(xxh64(text.as_bytes(), 0))
    }
}

impl From<u64> for ItemKey {
    #[inline(always)]
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<&str> for ItemKey {
    #[inline]
    fn from(text: &str) -> Self {
        Self::from_str_hash(text)
    }
}

/// Item archetype / view type identifier used for per-type size estimation and slot recycling.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemType(pub u16);

impl ItemType {
    /// Default item type (`0`).
    pub const DEFAULT: Self = Self(0);

    /// Wraps a raw `u16` type tag.
    #[inline(always)]
    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    /// Returns the raw `u16` type tag.
    #[inline(always)]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

/// Deterministic `xxh64` hash of layout parameters that affect measured item sizes.
///
/// When cross-axis width, text scale, column count, gap, or axis changes, cached measurements
/// recorded under a previous [`LayoutSignature`] are automatically invalidated on lookup.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayoutSignature(pub u64);

impl LayoutSignature {
    /// Computes the signature for the active layout geometry.
    pub fn compute(
        cross_axis_px16: Px16,
        text_scale_q: u16,
        columns: u16,
        gap_px16: Px16,
        axis: u8,
    ) -> Self {
        let mut hasher = Xxh64Hasher::new(0);
        hasher.update(&cross_axis_px16.raw().to_le_bytes());
        hasher.update(&text_scale_q.to_le_bytes());
        hasher.update(&columns.to_le_bytes());
        hasher.update(&gap_px16.raw().to_le_bytes());
        hasher.update(&[axis]);
        Self(hasher.digest())
    }

    /// Returns the raw 64-bit signature digest.
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Default sliding-window sample count for [`AverageWindow`].
pub const DEFAULT_AVERAGE_WINDOW: usize = 16;

/// Maximum inline capacity of [`AverageWindow`].
pub const MAX_AVERAGE_WINDOW: usize = 32;

/// Fixed-capacity inline sliding-window running average (zero heap allocations).
#[derive(Clone, Copy, Debug)]
pub struct AverageWindow {
    samples: [u32; MAX_AVERAGE_WINDOW],
    window_size: u8,
    len: u8,
    cursor: u8,
    sum: u64,
    fallback: Px16,
}

impl AverageWindow {
    /// Creates a new sliding average window with `fallback` used before any sample is recorded.
    pub const fn new(fallback: Px16, window_size: usize) -> Self {
        let clamped_win = if window_size == 0 {
            1
        } else if window_size > MAX_AVERAGE_WINDOW {
            MAX_AVERAGE_WINDOW
        } else {
            window_size
        };
        let sanitized_fallback = if fallback.0 < MIN_ITEM_PX16.0 {
            MIN_ITEM_PX16
        } else {
            fallback
        };
        Self {
            samples: [0; MAX_AVERAGE_WINDOW],
            window_size: clamped_win as u8,
            len: 0,
            cursor: 0,
            sum: 0,
            fallback: sanitized_fallback,
        }
    }

    /// Creates a window with [`DEFAULT_AVERAGE_WINDOW`] (16) samples.
    pub const fn with_default_window(fallback: Px16) -> Self {
        Self::new(fallback, DEFAULT_AVERAGE_WINDOW)
    }

    /// Records a measured item size and returns the updated running average.
    #[inline]
    pub fn push(&mut self, measured: Px16) -> Px16 {
        let value = measured.max(MIN_ITEM_PX16).0;
        let idx = self.cursor as usize;
        if self.len == self.window_size {
            self.sum = self.sum.saturating_sub(u64::from(self.samples[idx]));
        } else {
            self.len += 1;
        }
        self.samples[idx] = value;
        self.sum = self.sum.saturating_add(u64::from(value));
        self.cursor = if idx + 1 >= self.window_size as usize {
            0
        } else {
            (idx + 1) as u8
        };
        self.average()
    }

    /// Returns the current running average, or `fallback` when no samples have been recorded.
    #[inline]
    pub const fn average(&self) -> Px16 {
        if self.len == 0 {
            return self.fallback;
        }
        let n = self.len as u64;
        let avg = (self.sum + (n / 2)) / n;
        if avg < MIN_ITEM_PX16.0 as u64 {
            MIN_ITEM_PX16
        } else if avg > u32::MAX as u64 {
            Px16::MAX
        } else {
            Px16(avg as u32)
        }
    }

    /// Number of samples currently in the window (`0..=window_size`).
    #[inline(always)]
    pub const fn sample_count(&self) -> usize {
        self.len as usize
    }

    /// Configured sliding window size.
    #[inline(always)]
    pub const fn window_size(&self) -> usize {
        self.window_size as usize
    }

    /// Clears recorded samples while preserving `fallback` and `window_size`.
    #[inline]
    pub fn reset(&mut self) {
        self.len = 0;
        self.cursor = 0;
        self.sum = 0;
    }

    /// Updates the fallback estimate used when `sample_count() == 0`.
    #[inline]
    pub fn set_fallback(&mut self, fallback: Px16) {
        self.fallback = fallback.max(MIN_ITEM_PX16);
    }
}

/// Per-[`ItemType`] running average estimator.
///
/// [`ItemType::DEFAULT`] is stored inline for zero-indirection homogeneous lists; additional
/// item types live in a small sorted flat vector.
#[derive(Clone, Debug)]
pub struct MultiTypeAverageWindow {
    default_window: AverageWindow,
    window_size: usize,
    extra: Vec<(ItemType, AverageWindow)>,
}

impl MultiTypeAverageWindow {
    /// Creates an estimator with `default_fallback` and `window_size` samples per type.
    pub fn new(default_fallback: Px16, window_size: usize) -> Self {
        Self {
            default_window: AverageWindow::new(default_fallback, window_size),
            window_size: window_size.clamp(1, MAX_AVERAGE_WINDOW),
            extra: Vec::new(),
        }
    }

    /// Creates an estimator with [`DEFAULT_AVERAGE_WINDOW`] (16) samples per type.
    pub fn with_default_window(default_fallback: Px16) -> Self {
        Self::new(default_fallback, DEFAULT_AVERAGE_WINDOW)
    }

    /// Sets an explicit initial fallback estimate for `item_type` before samples arrive.
    pub fn set_type_fallback(&mut self, item_type: ItemType, fallback: Px16) {
        if item_type == ItemType::DEFAULT {
            self.default_window.set_fallback(fallback);
            return;
        }
        match self.extra.binary_search_by_key(&item_type, |&(t, _)| t) {
            Ok(pos) => self.extra[pos].1.set_fallback(fallback),
            Err(pos) => self.extra.insert(
                pos,
                (item_type, AverageWindow::new(fallback, self.window_size)),
            ),
        }
    }

    /// Records a measured size for `item_type` and returns the updated estimate for that type.
    pub fn record(&mut self, item_type: ItemType, measured: Px16) -> Px16 {
        if item_type == ItemType::DEFAULT {
            return self.default_window.push(measured);
        }
        match self.extra.binary_search_by_key(&item_type, |&(t, _)| t) {
            Ok(pos) => self.extra[pos].1.push(measured),
            Err(pos) => {
                let mut win = AverageWindow::new(self.default_window.average(), self.window_size);
                let avg = win.push(measured);
                self.extra.insert(pos, (item_type, win));
                avg
            }
        }
    }

    /// Returns the running average for [`ItemType::DEFAULT`].
    #[inline(always)]
    pub const fn default_estimate(&self) -> Px16 {
        self.default_window.average()
    }

    /// Returns the current estimate for `item_type`, falling back to [`Self::default_estimate`].
    #[inline]
    pub fn estimate_for(&self, item_type: ItemType) -> Px16 {
        if item_type == ItemType::DEFAULT {
            return self.default_window.average();
        }
        match self.extra.binary_search_by_key(&item_type, |&(t, _)| t) {
            Ok(pos) => self.extra[pos].1.average(),
            Err(_) => self.default_window.average(),
        }
    }

    /// Returns `true` if `item_type` has an explicit per-type entry (samples or fallback).
    #[inline]
    pub fn has_type_override(&self, item_type: ItemType) -> bool {
        if item_type == ItemType::DEFAULT {
            return false;
        }
        self.extra
            .binary_search_by_key(&item_type, |&(t, _)| t)
            .is_ok()
    }

    /// Number of recorded samples for `item_type`.
    pub fn sample_count(&self, item_type: ItemType) -> usize {
        if item_type == ItemType::DEFAULT {
            return self.default_window.sample_count();
        }
        match self.extra.binary_search_by_key(&item_type, |&(t, _)| t) {
            Ok(pos) => self.extra[pos].1.sample_count(),
            Err(_) => 0,
        }
    }

    /// Resets samples across all item types while keeping configured fallbacks.
    pub fn reset_samples(&mut self) {
        self.default_window.reset();
        for (_, win) in &mut self.extra {
            win.reset();
        }
    }
}

/// Default LRU capacity for [`MeasuredSizeCache`].
pub const DEFAULT_CACHE_CAPACITY: usize = 4_096;

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
struct CacheNode {
    key: ItemKey,
    size: Px16,
    sig: LayoutSignature,
    prev: u32,
    next: u32,
}

impl Default for CacheNode {
    fn default() -> Self {
        Self {
            key: ItemKey(0),
            size: Px16::ZERO,
            sig: LayoutSignature(0),
            prev: NONE,
            next: NONE,
        }
    }
}

/// Bounded O(1) LRU cache mapping [`ItemKey`] to `(Px16, LayoutSignature)`.
///
/// Backed by a pre-allocated slab and tombstone-free open-addressing index table so steady-state
/// `get`, `insert`, eviction, and stale-signature invalidation perform **zero heap allocations**.
#[derive(Clone, Debug)]
pub struct MeasuredSizeCache {
    capacity: usize,
    nodes: Vec<CacheNode>,
    table: Vec<u32>,
    mask: usize,
    head: u32,
    tail: u32,
    free_head: u32,
    bump: u32,
    len: usize,
}

impl Default for MeasuredSizeCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_CAPACITY)
    }
}

impl MeasuredSizeCache {
    /// Creates a bounded LRU cache with `capacity` entries (`0` disables caching).
    pub fn new(capacity: usize) -> Self {
        if capacity == 0 {
            return Self {
                capacity: 0,
                nodes: Vec::new(),
                table: Vec::new(),
                mask: 0,
                head: NONE,
                tail: NONE,
                free_head: NONE,
                bump: 0,
                len: 0,
            };
        }
        let table_len = capacity.saturating_mul(2).next_power_of_two().max(4);
        Self {
            capacity,
            nodes: vec![CacheNode::default(); capacity],
            table: vec![NONE; table_len],
            mask: table_len - 1,
            head: NONE,
            tail: NONE,
            free_head: NONE,
            bump: 0,
            len: 0,
        }
    }

    /// Maximum number of entries retained before LRU eviction.
    #[inline(always)]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Number of currently cached entries.
    #[inline(always)]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when the cache holds zero entries.
    #[inline(always)]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Looks up `key` for `current_sig`, promoting hits to MRU.
    ///
    /// If an entry exists under a different [`LayoutSignature`], it is immediately discarded and
    /// `None` is returned.
    pub fn get(&mut self, key: ItemKey, current_sig: LayoutSignature) -> Option<Px16> {
        let bucket = self.find_bucket(key)?;
        let node_idx = self.table[bucket];
        let node = self.nodes[node_idx as usize];
        if node.sig != current_sig {
            self.remove_bucket_and_node(bucket, node_idx);
            return None;
        }
        self.move_to_front(node_idx);
        Some(node.size)
    }

    /// Non-mutating lookup that checks `current_sig` without updating LRU recency.
    pub fn peek(&self, key: ItemKey, current_sig: LayoutSignature) -> Option<Px16> {
        let bucket = self.find_bucket(key)?;
        let node = self.nodes[self.table[bucket] as usize];
        (node.sig == current_sig).then_some(node.size)
    }

    /// Inserts or updates `(key, size, sig)`, evicting the least recently used entry when full.
    pub fn insert(&mut self, key: ItemKey, size: Px16, sig: LayoutSignature) {
        if self.capacity == 0 {
            return;
        }
        if let Some(bucket) = self.find_bucket(key) {
            let node_idx = self.table[bucket];
            let node = &mut self.nodes[node_idx as usize];
            node.size = size;
            node.sig = sig;
            self.move_to_front(node_idx);
            return;
        }

        let node_idx = self.acquire_slot();
        self.nodes[node_idx as usize] = CacheNode {
            key,
            size,
            sig,
            prev: NONE,
            next: NONE,
        };
        self.insert_table(key, node_idx);
        self.push_front(node_idx);
        self.len += 1;
    }

    /// Removes `key` from the cache if present.
    pub fn remove(&mut self, key: ItemKey) -> Option<Px16> {
        let bucket = self.find_bucket(key)?;
        let node_idx = self.table[bucket];
        let size = self.nodes[node_idx as usize].size;
        self.remove_bucket_and_node(bucket, node_idx);
        Some(size)
    }

    /// Clears all cached entries while keeping pre-allocated slab/table buffers intact.
    pub fn clear(&mut self) {
        self.table.fill(NONE);
        self.head = NONE;
        self.tail = NONE;
        self.free_head = NONE;
        self.bump = 0;
        self.len = 0;
    }

    #[inline(always)]
    fn hash_bucket(&self, key: ItemKey) -> usize {
        let mixed = key.0.wrapping_mul(PRIME1);
        ((mixed ^ (mixed >> 32)) as usize) & self.mask
    }

    fn find_bucket(&self, key: ItemKey) -> Option<usize> {
        if self.len == 0 || self.table.is_empty() {
            return None;
        }
        let mut pos = self.hash_bucket(key);
        loop {
            let slot = self.table[pos];
            if slot == NONE {
                return None;
            }
            if self.nodes[slot as usize].key == key {
                return Some(pos);
            }
            pos = (pos + 1) & self.mask;
        }
    }

    fn insert_table(&mut self, key: ItemKey, node_idx: u32) {
        let mut pos = self.hash_bucket(key);
        while self.table[pos] != NONE {
            pos = (pos + 1) & self.mask;
        }
        self.table[pos] = node_idx;
    }

    fn remove_table_bucket(&mut self, mut hole: usize) {
        let mut cur = (hole + 1) & self.mask;
        while self.table[cur] != NONE {
            let cur_node = self.table[cur];
            let ideal = self.hash_bucket(self.nodes[cur_node as usize].key);
            if (hole.wrapping_sub(ideal) & self.mask) < (cur.wrapping_sub(ideal) & self.mask) {
                self.table[hole] = cur_node;
                hole = cur;
            }
            cur = (cur + 1) & self.mask;
        }
        self.table[hole] = NONE;
    }

    fn remove_bucket_and_node(&mut self, bucket: usize, node_idx: u32) {
        self.remove_table_bucket(bucket);
        self.unlink(node_idx);
        self.nodes[node_idx as usize].next = self.free_head;
        self.free_head = node_idx;
        self.len = self.len.saturating_sub(1);
    }

    fn acquire_slot(&mut self) -> u32 {
        if self.free_head != NONE {
            let slot = self.free_head;
            self.free_head = self.nodes[slot as usize].next;
            return slot;
        }
        if (self.bump as usize) < self.capacity {
            let slot = self.bump;
            self.bump += 1;
            return slot;
        }
        // Evict LRU tail.
        let victim = self.tail;
        let victim_key = self.nodes[victim as usize].key;
        if let Some(bucket) = self.find_bucket(victim_key) {
            self.remove_table_bucket(bucket);
        }
        self.unlink(victim);
        self.len = self.len.saturating_sub(1);
        victim
    }

    fn unlink(&mut self, node_idx: u32) {
        let idx = node_idx as usize;
        let prev = self.nodes[idx].prev;
        let next = self.nodes[idx].next;
        if prev != NONE {
            self.nodes[prev as usize].next = next;
        } else {
            self.head = next;
        }
        if next != NONE {
            self.nodes[next as usize].prev = prev;
        } else {
            self.tail = prev;
        }
        self.nodes[idx].prev = NONE;
        self.nodes[idx].next = NONE;
    }

    fn push_front(&mut self, node_idx: u32) {
        let idx = node_idx as usize;
        self.nodes[idx].prev = NONE;
        self.nodes[idx].next = self.head;
        if self.head != NONE {
            self.nodes[self.head as usize].prev = node_idx;
        } else {
            self.tail = node_idx;
        }
        self.head = node_idx;
    }

    fn move_to_front(&mut self, node_idx: u32) {
        if self.head == node_idx {
            return;
        }
        self.unlink(node_idx);
        self.push_front(node_idx);
    }
}
