//! Pre-allocated intrusive doubly-linked LRU cache (`SlabLru`) with O(1) touch/eviction,
//! strict `max_entries` + `max_bytes` caps, pluggable `BuildHasher` (`IdentityU64BuildHasher` /
//! `FastBuildHasher`), and zero heap allocations on hit.

use std::borrow::Borrow;
use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hash, Hasher};

use nve_abi::Xxh64Hasher;

const NONE: u32 = u32::MAX;
const MAX_VALID_ENTRIES: usize = (NONE - 1) as usize;

/// Zero-overhead identity hasher for keys that are already uniformly distributed `u64` digests
/// (such as pre-computed `xxh64` hashes).
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityU64Hasher(u64);

impl Hasher for IdentityU64Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.0 = nve_abi::xxh64(bytes, self.0);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = u64::from(i);
    }
}

/// [`BuildHasher`] producing [`IdentityU64Hasher`] (zero SipHash overhead on pre-hashed keys).
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityU64BuildHasher;

impl BuildHasher for IdentityU64BuildHasher {
    type Hasher = IdentityU64Hasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        IdentityU64Hasher(0)
    }
}

/// Fast non-cryptographic `Hasher` backed by `nve_abi::Xxh64Hasher` (zero SipHash/FNV overhead
/// for small struct cache keys).
#[derive(Debug, Clone)]
pub struct FastKeyHasher(Xxh64Hasher);

impl Default for FastKeyHasher {
    #[inline]
    fn default() -> Self {
        Self(Xxh64Hasher::new(0))
    }
}

impl Hasher for FastKeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0.digest()
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0.update_u32(i);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0.update_u64(i);
    }
}

/// [`BuildHasher`] producing [`FastKeyHasher`] (`XXH64`).
#[derive(Debug, Default, Clone, Copy)]
pub struct FastBuildHasher;

impl BuildHasher for FastBuildHasher {
    type Hasher = FastKeyHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        FastKeyHasher::default()
    }
}

#[derive(Debug)]
struct OccupiedSlot<K, V> {
    key: K,
    value: V,
    bytes: usize,
    prev: u32,
    next: u32,
}

/// Bounded `O(1)` intrusive doubly-linked LRU cache backed by a dense slot slab.
///
/// Lookup (`get_mut` / `peek`) updates recency purely via `u32` slot indices with zero heap
/// allocations. Used across text shaping caches, decoded image LRU, and Skia GPU resource caches.
#[derive(Debug)]
pub struct SlabLru<K, V, S = RandomState> {
    slots: Vec<Option<OccupiedSlot<K, V>>>,
    free: Vec<u32>,
    index: HashMap<K, u32, S>,
    head: u32,
    tail: u32,
    len: usize,
    max_entries: usize,
    max_bytes: usize,
    live_bytes: usize,
    evictions: u64,
}

impl<K, V> SlabLru<K, V, RandomState>
where
    K: Eq + Hash + Clone,
{
    /// Creates an empty [`SlabLru`] bounded by `max_entries` and `max_bytes`.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self::with_initial_capacity(max_entries, max_bytes, 0)
    }

    /// Creates an empty [`SlabLru`] with pre-allocated slot and index storage.
    pub fn with_initial_capacity(max_entries: usize, max_bytes: usize, initial_cap: usize) -> Self {
        Self::with_initial_capacity_and_hasher(
            max_entries,
            max_bytes,
            initial_cap,
            RandomState::new(),
        )
    }
}

impl<K, V, S> SlabLru<K, V, S>
where
    K: Eq + Hash + Clone,
    S: BuildHasher,
{
    /// Creates an empty [`SlabLru`] with pre-allocated storage and an explicit `BuildHasher`.
    pub fn with_initial_capacity_and_hasher(
        max_entries: usize,
        max_bytes: usize,
        initial_cap: usize,
        hash_builder: S,
    ) -> Self {
        let max_entries = max_entries.clamp(1, MAX_VALID_ENTRIES);
        let max_bytes = max_bytes.max(1);
        let cap = initial_cap.min(max_entries);
        Self {
            slots: Vec::with_capacity(cap),
            free: Vec::with_capacity(cap),
            index: HashMap::with_capacity_and_hasher(cap, hash_builder),
            head: NONE,
            tail: NONE,
            len: 0,
            max_entries,
            max_bytes,
            live_bytes: 0,
            evictions: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn live_bytes(&self) -> usize {
        self.live_bytes
    }

    #[inline]
    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    #[inline]
    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    #[inline]
    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    #[inline]
    pub fn slot_len(&self) -> usize {
        self.slots.len()
    }

    /// Looks up `key`, promoting it to MRU head in O(1) with zero heap allocations.
    #[inline]
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = *self.index.get(key)?;
        self.move_to_front(idx);
        self.slots[idx as usize].as_mut().map(|s| &mut s.value)
    }

    /// Looks up `key` without modifying recency order.
    #[inline]
    pub fn peek<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = *self.index.get(key)?;
        self.slots[idx as usize].as_ref().map(|s| &s.value)
    }

    /// Inserts `(key, value)` accounting for `bytes` under both `max_entries` and `max_bytes`.
    ///
    /// If `bytes > max_bytes`, any previous entry for `key` is removed and the oversized entry is
    /// skipped so existing smaller entries are not wiped. Returns the number of evicted entries.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) -> usize {
        if let Some(existing_idx) = self.index.remove(&key) {
            self.unlink(existing_idx);
            if let Some(old) = self.slots[existing_idx as usize].take() {
                self.live_bytes = self.live_bytes.saturating_sub(old.bytes);
                self.len = self.len.saturating_sub(1);
            }
            self.free.push(existing_idx);
        }

        if bytes > self.max_bytes {
            return 0;
        }

        // `bytes <= self.max_bytes` guarantees `self.max_bytes - bytes` cannot underflow and
        // stays exact even when `self.max_bytes == usize::MAX`.
        let max_live_before_insert = self.max_bytes - bytes;
        let mut evicted = 0usize;
        while self.len > 0
            && (self.len >= self.max_entries || self.live_bytes > max_live_before_insert)
        {
            if !self.evict_tail() {
                break;
            }
            evicted += 1;
        }

        let idx = if let Some(free_idx) = self.free.pop() {
            free_idx
        } else {
            let next_idx = self.slots.len() as u32;
            self.slots.push(None);
            next_idx
        };

        self.slots[idx as usize] = Some(OccupiedSlot {
            key: key.clone(),
            value,
            bytes,
            prev: NONE,
            next: NONE,
        });
        self.index.insert(key, idx);
        self.push_front(idx);
        self.len += 1;
        self.live_bytes += bytes;
        evicted
    }

    /// Removes `key` if present, returning its value.
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = self.index.remove(key)?;
        self.unlink(idx);
        let old = self.slots[idx as usize].take()?;
        self.live_bytes = self.live_bytes.saturating_sub(old.bytes);
        self.len = self.len.saturating_sub(1);
        self.free.push(idx);
        Some(old.value)
    }

    /// Drops every entry for which `keep(k, v)` returns `false`, updating `live_bytes` and
    /// `evictions` in place without allocating. Returns the number of dropped entries.
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) -> usize {
        let mut dropped = 0usize;
        let mut cursor = self.head;
        while cursor != NONE {
            let (next, should_keep) = match self.slots[cursor as usize].as_ref() {
                Some(slot) => (slot.next, keep(&slot.key, &slot.value)),
                None => break,
            };
            if !should_keep {
                self.unlink(cursor);
                if let Some(old) = self.slots[cursor as usize].take() {
                    self.index.remove(&old.key);
                    self.live_bytes = self.live_bytes.saturating_sub(old.bytes);
                    self.len = self.len.saturating_sub(1);
                    self.free.push(cursor);
                    dropped += 1;
                }
            }
            cursor = next;
        }
        self.evictions = self.evictions.saturating_add(dropped as u64);
        dropped
    }

    /// Drops all entries, returning how many were cleared.
    pub fn clear(&mut self) -> usize {
        let prev_len = self.len;
        let mut cursor = self.head;
        while cursor != NONE {
            let next = self.slots[cursor as usize]
                .as_ref()
                .map_or(NONE, |s| s.next);
            self.slots[cursor as usize] = None;
            self.free.push(cursor);
            cursor = next;
        }
        self.index.clear();
        self.head = NONE;
        self.tail = NONE;
        self.len = 0;
        self.live_bytes = 0;
        prev_len
    }

    fn evict_tail(&mut self) -> bool {
        let tail_idx = self.tail;
        if tail_idx == NONE {
            return false;
        }
        self.unlink(tail_idx);
        if let Some(old) = self.slots[tail_idx as usize].take() {
            self.index.remove(&old.key);
            self.live_bytes = self.live_bytes.saturating_sub(old.bytes);
            self.len = self.len.saturating_sub(1);
            self.free.push(tail_idx);
            self.evictions = self.evictions.saturating_add(1);
            true
        } else {
            false
        }
    }

    #[inline]
    fn move_to_front(&mut self, idx: u32) {
        if self.head == idx {
            return;
        }
        self.unlink(idx);
        self.push_front(idx);
    }

    #[inline]
    fn push_front(&mut self, idx: u32) {
        let old_head = self.head;
        if let Some(slot) = self.slots[idx as usize].as_mut() {
            slot.prev = NONE;
            slot.next = old_head;
        }
        if old_head != NONE
            && let Some(head_slot) = self.slots[old_head as usize].as_mut()
        {
            head_slot.prev = idx;
        }
        self.head = idx;
        if self.tail == NONE {
            self.tail = idx;
        }
    }

    #[inline]
    fn unlink(&mut self, idx: u32) {
        let (prev, next) = match self.slots[idx as usize].as_mut() {
            Some(slot) => {
                let pair = (slot.prev, slot.next);
                slot.prev = NONE;
                slot.next = NONE;
                pair
            }
            None => return,
        };
        if prev != NONE {
            if let Some(p) = self.slots[prev as usize].as_mut() {
                p.next = next;
            }
        } else if self.head == idx {
            self.head = next;
        }
        if next != NONE {
            if let Some(n) = self.slots[next as usize].as_mut() {
                n.prev = prev;
            }
        } else if self.tail == idx {
            self.tail = prev;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    fn collect_mru_to_lru<K: Copy + Eq + Hash, V, S: BuildHasher>(
        lru: &SlabLru<K, V, S>,
    ) -> Vec<(K, usize)> {
        let mut out = Vec::new();
        let mut cursor = lru.head;
        let mut prev = NONE;
        while cursor != NONE {
            let slot = lru.slots[cursor as usize]
                .as_ref()
                .expect("linked node must be occupied");
            assert_eq!(slot.prev, prev, "broken prev pointer at slot {cursor}");
            out.push((slot.key, slot.bytes));
            prev = cursor;
            cursor = slot.next;
        }
        assert_eq!(prev, lru.tail, "tail pointer mismatch");
        assert_eq!(out.len(), lru.len());
        assert_eq!(out.len(), lru.index.len());
        let sum_bytes: usize = out.iter().map(|(_, b)| *b).sum();
        assert_eq!(sum_bytes, lru.live_bytes());
        out
    }

    #[test]
    fn lru_evicts_least_recently_used_under_entry_and_byte_caps() {
        let mut lru: SlabLru<u32, u32, IdentityU64BuildHasher> =
            SlabLru::with_initial_capacity_and_hasher(3, 100, 3, IdentityU64BuildHasher);
        lru.insert(1, 10, 30);
        lru.insert(2, 20, 30);
        lru.insert(3, 30, 30);
        assert_eq!(lru.len(), 3);
        assert_eq!(lru.live_bytes(), 90);
        assert_eq!(lru.slot_len(), 3);

        // Promote single/middle entry and verify LRU eviction order.
        assert_eq!(lru.get_mut(&1), Some(&mut 10));
        assert_eq!(lru.insert(4, 40, 30), 1);
        assert!(lru.peek(&2).is_none());
        assert_eq!(lru.peek(&1), Some(&10));
        assert_eq!(lru.peek(&3), Some(&30));
        assert_eq!(lru.peek(&4), Some(&40));
        assert_eq!(lru.live_bytes(), 90);
        assert!(lru.slot_len() <= 3, "free-list must reuse evicted slots");

        // Overwrite existing key with a different byte size.
        assert_eq!(lru.insert(4, 44, 50), 1); // 90 - 30 = 60, +50 = 110 > 100 => evicts LRU (3)
        assert_eq!(lru.peek(&4), Some(&44));
        assert!(lru.peek(&3).is_none());
        assert_eq!(lru.live_bytes(), 80);

        // Byte cap forces multiple evictions when inserting a larger item.
        assert_eq!(lru.insert(5, 50, 70), 2);
        assert_eq!(lru.len(), 1);
        assert_eq!(lru.live_bytes(), 70);
        assert_eq!(lru.peek(&5), Some(&50));
        // Promoting the sole entry keeps links intact.
        assert_eq!(lru.get_mut(&5), Some(&mut 50));
        assert_eq!(collect_mru_to_lru(&lru), vec![(5, 70)]);
    }

    #[test]
    fn remove_and_retain_head_tail_preserve_links_and_slot_reuse() {
        let mut lru: SlabLru<u32, u32, FastBuildHasher> =
            SlabLru::with_initial_capacity_and_hasher(4, 400, 4, FastBuildHasher);
        for i in 1..=4u32 {
            lru.insert(i, i * 10, 50);
        }
        // Order MRU->LRU: 4, 3, 2, 1. Remove middle (3), then retain dropping head (4) and tail (1).
        assert_eq!(lru.remove(&3), Some(30));
        assert_eq!(collect_mru_to_lru(&lru), vec![(4, 50), (2, 50), (1, 50)]);
        assert_eq!(lru.remove(&999), None);

        let dropped = lru.retain(|&k, _| k == 2);
        assert_eq!(dropped, 2);
        assert_eq!(collect_mru_to_lru(&lru), vec![(2, 50)]);

        // Re-inserting 100 items never grows slots beyond max_entries.
        for i in 10..110u32 {
            lru.insert(i, i, 50);
            assert!(lru.slot_len() <= 4, "slots leaked past max_entries: {}", lru.slot_len());
        }
    }

    #[test]
    fn max_bytes_usize_max_evicts_without_overflow_and_keeps_exact_byte_sum() {
        let mut lru: SlabLru<u32, u32> = SlabLru::new(usize::MAX, usize::MAX);
        assert_eq!(lru.max_entries(), MAX_VALID_ENTRIES);
        let big = usize::MAX - 100;
        assert_eq!(lru.insert(1, 1, big), 0);
        assert_eq!(lru.live_bytes(), big);

        // Second insert of 200 bytes overflows `usize::MAX` unless key 1 is evicted!
        assert_eq!(lru.insert(2, 2, 200), 1);
        assert!(lru.peek(&1).is_none());
        assert_eq!(lru.peek(&2), Some(&2));
        assert_eq!(lru.live_bytes(), 200);
        assert_eq!(collect_mru_to_lru(&lru), vec![(2, 200)]);
    }

    #[test]
    fn oversized_item_does_not_wipe_existing_entries() {
        let mut lru: SlabLru<u32, u32> = SlabLru::new(4, 64);
        lru.insert(1, 10, 32);
        assert_eq!(lru.insert(2, 20, 128), 0);
        assert_eq!(lru.len(), 1);
        assert_eq!(lru.live_bytes(), 32);
        assert_eq!(lru.peek(&1), Some(&10));
    }

    #[test]
    fn seeded_random_operations_match_vecdeque_lru_oracle() {
        const MAX_ENTRIES: usize = 8;
        const MAX_BYTES: usize = 256;
        let mut lru: SlabLru<u16, u32, IdentityU64BuildHasher> =
            SlabLru::with_initial_capacity_and_hasher(
                MAX_ENTRIES,
                MAX_BYTES,
                MAX_ENTRIES,
                IdentityU64BuildHasher,
            );
        // Oracle stores (key, value, bytes) in MRU -> LRU order.
        let mut oracle: VecDeque<(u16, u32, usize)> = VecDeque::new();
        let mut rng = 0x5EED_CAFE_1234_5678u64;
        let mut next_u64 = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        for step in 0..5_000u32 {
            let op = next_u64() % 10;
            let key = (next_u64() % 16) as u16;
            match op {
                0..=4 => {
                    let bytes = ((next_u64() % 18) as usize) * 16;
                    let val = step;
                    lru.insert(key, val, bytes);

                    if let Some(pos) = oracle.iter().position(|(k, _, _)| *k == key) {
                        oracle.remove(pos);
                    }
                    if bytes <= MAX_BYTES {
                        let mut live: usize = oracle.iter().map(|(_, _, b)| *b).sum();
                        while !oracle.is_empty()
                            && (oracle.len() >= MAX_ENTRIES || live > MAX_BYTES - bytes)
                        {
                            if let Some((_, _, b)) = oracle.pop_back() {
                                live -= b;
                            }
                        }
                        oracle.push_front((key, val, bytes));
                    }
                }
                5..=7 => {
                    let got = lru.get_mut(&key).copied();
                    let expected = if let Some(pos) = oracle.iter().position(|(k, _, _)| *k == key)
                    {
                        let item = oracle.remove(pos).expect("valid pos");
                        oracle.push_front(item);
                        Some(item.1)
                    } else {
                        None
                    };
                    assert_eq!(got, expected, "get_mut mismatch at step {step}");
                }
                8 => {
                    let got = lru.remove(&key);
                    let expected = oracle
                        .iter()
                        .position(|(k, _, _)| *k == key)
                        .and_then(|pos| oracle.remove(pos))
                        .map(|(_, v, _)| v);
                    assert_eq!(got, expected, "remove mismatch at step {step}");
                }
                _ => {
                    let parity = (next_u64() & 1) as u16;
                    lru.retain(|&k, _| (k & 1) == parity);
                    oracle.retain(|(k, _, _)| (*k & 1) == parity);
                }
            }

            let actual = collect_mru_to_lru(&lru);
            let expected: Vec<(u16, usize)> = oracle.iter().map(|&(k, _, b)| (k, b)).collect();
            assert_eq!(actual, expected, "LRU order diverged at step {step}");
            assert!(lru.slot_len() <= MAX_ENTRIES);
            assert!(lru.live_bytes() <= MAX_BYTES);
        }
    }
}
