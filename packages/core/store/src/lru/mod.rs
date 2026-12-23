//! Pre-allocated intrusive doubly-linked LRU cache (`SlabLru`) with O(1) touch/eviction,
//! strict `max_entries` + `max_bytes` caps, pluggable `BuildHasher` (`IdentityU64BuildHasher` /
//! `FastBuildHasher`), and zero heap allocations on hit.

mod hasher;

pub use hasher::{FastBuildHasher, FastKeyHasher, IdentityU64BuildHasher, IdentityU64Hasher};

use std::borrow::Borrow;
use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hash};

const NONE: u32 = u32::MAX;
const MAX_VALID_ENTRIES: usize = (NONE - 1) as usize;

#[derive(Debug, Clone)]
struct OccupiedSlot<K, V> {
    key: K,
    value: V,
    bytes: usize,
    prev: u32,
    next: u32,
}

/// Bounded `O(1)` intrusive doubly-linked LRU cache backed by a dense slot slab.
///
/// Lookup (`get` / `get_mut` / `peek`) updates recency purely via `u32` slot indices with zero
/// heap allocations. Used across text shaping caches, decoded image LRU, Skia GPU resource caches,
/// retained view sets, dropped-file registries, and compiled WASM module caches.
#[derive(Debug, Clone)]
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

    /// Creates an empty entry-count-bounded [`SlabLru`] (`max_entries` clamped to `>= 1`,
    /// `max_bytes = usize::MAX`).
    pub fn bounded(max_entries: usize) -> Self {
        Self::bounded_with_hasher(max_entries, RandomState::new())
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
    /// Creates an empty entry-count-bounded [`SlabLru`] with an explicit `BuildHasher`
    /// (`max_entries` clamped to `>= 1`).
    pub fn bounded_with_hasher(max_entries: usize, hash_builder: S) -> Self {
        Self::with_initial_capacity_and_hasher(max_entries, usize::MAX, 0, hash_builder)
    }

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

    /// Returns the number of live cached entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` if the cache holds zero live entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the total byte weight of all currently cached entries.
    #[inline]
    pub fn live_bytes(&self) -> usize {
        self.live_bytes
    }

    /// Returns the configured maximum number of live entries before eviction.
    #[inline]
    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// Returns the configured maximum byte budget before eviction.
    #[inline]
    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Returns the cumulative number of entries evicted due to capacity or byte limits.
    #[inline]
    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Returns the total number of backing slots allocated (live + recycled free slots).
    #[inline]
    pub fn slot_len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` if `key` is present without modifying recency order.
    #[inline]
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.index.contains_key(key)
    }

    /// Iterates over all live values in slot order without mutating recency.
    #[inline]
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.slots.iter().filter_map(|s| s.as_ref().map(|o| &o.value))
    }

    /// Iterates over all live `(key, value)` pairs from least-recently-used to most-recently-used
    /// without mutating recency.
    #[inline]
    pub fn iter_lru(&self) -> impl Iterator<Item = (&K, &V)> {
        let mut cursor = self.tail;
        core::iter::from_fn(move || {
            if cursor == NONE {
                return None;
            }
            let slot = self.slots[cursor as usize].as_ref()?;
            cursor = slot.prev;
            Some((&slot.key, &slot.value))
        })
    }

    /// Looks up `key`, promoting it to MRU head in O(1) with zero heap allocations.
    #[inline]
    pub fn get<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_mut(key).map(|v| &*v)
    }

    /// Looks up `key`, promoting it to MRU head in O(1) with zero heap allocations.
    #[inline]
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_slot_and_value_mut(key).map(|(_, v)| v)
    }

    /// Looks up `key`, returning its stable dense slot index and mutable value while promoting it
    /// to MRU head in O(1) with zero heap allocations.
    #[inline]
    pub fn get_slot_and_value_mut<Q>(&mut self, key: &Q) -> Option<(u32, &mut V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = *self.index.get(key)?;
        self.move_to_front(idx);
        self.slots[idx as usize]
            .as_mut()
            .map(|s| (idx, &mut s.value))
    }

    /// Looks up `key` without modifying recency order.
    #[inline]
    pub fn peek<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.peek_slot_and_value(key).map(|(_, v)| v)
    }

    /// Looks up `key`, returning its stable dense slot index and value without modifying recency.
    #[inline]
    pub fn peek_slot_and_value<Q>(&self, key: &Q) -> Option<(u32, &V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let idx = *self.index.get(key)?;
        self.slots[idx as usize].as_ref().map(|s| (idx, &s.value))
    }

    /// Inserts `(key, value)` as MRU with zero byte weight under `max_entries`.
    ///
    /// Returns the displaced `(old_key, old_value)` if `key` was already present, or the evicted
    /// LRU tail `(key, value)` if the cache was at `max_entries`, so callers holding a lock can
    /// drop displaced values outside the critical section.
    pub fn put(&mut self, key: K, value: V) -> Option<(K, V)> {
        if let Some(&idx) = self.index.get(&key) {
            self.move_to_front(idx);
            let slot = self.slots[idx as usize]
                .as_mut()
                .expect("indexed slot occupied");
            self.live_bytes = self.live_bytes.saturating_sub(slot.bytes);
            slot.bytes = 0;
            let old_key = core::mem::replace(&mut slot.key, key);
            let old_val = core::mem::replace(&mut slot.value, value);
            return Some((old_key, old_val));
        }

        let evicted = if self.len >= self.max_entries {
            self.evict_tail_kv().map(|(_, k, v)| (k, v))
        } else {
            None
        };

        let idx = self.alloc_slot();
        self.slots[idx as usize] = Some(OccupiedSlot {
            key: key.clone(),
            value,
            bytes: 0,
            prev: NONE,
            next: NONE,
        });
        self.index.insert(key, idx);
        self.push_front(idx);
        self.len += 1;
        evicted
    }

    /// Inserts `(key, value)` accounting for `bytes` under both `max_entries` and `max_bytes`.
    ///
    /// If `bytes > max_bytes`, any previous entry for `key` is removed and the oversized entry is
    /// skipped so existing smaller entries are not wiped. Returns the number of evicted entries.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) -> usize {
        self.insert_with_slot(key, value, bytes).1
    }

    /// Inserts `(key, value)` and returns `(Option<slot>, evicted_count)`. When `key` already
    /// exists and `bytes <= max_bytes`, its existing dense slot index is preserved in-place.
    pub fn insert_with_slot(&mut self, key: K, value: V, bytes: usize) -> (Option<u32>, usize) {
        self.insert_with_slot_and_evict(key, value, bytes, |_| {})
    }

    /// Inserts `(key, value)`, invoking `on_evict(slot_idx)` for every slot cleared by eviction
    /// or oversized replacement. Preserves `key`'s existing dense slot index when overwritten
    /// in-place with `bytes <= max_bytes`.
    pub fn insert_with_slot_and_evict(
        &mut self,
        key: K,
        value: V,
        bytes: usize,
        on_evict: impl FnMut(u32),
    ) -> (Option<u32>, usize) {
        self.insert_with_slot_and_second_chance(key, value, bytes, |_| false, on_evict)
    }

    /// Inserts `(key, value)` with a CLOCK second-chance predicate: before evicting `tail`,
    /// `give_second_chance(tail_idx)` is consulted (up to `self.len` steps); if it returns
    /// `true`, the tail slot is promoted to MRU head instead of evicted, restoring LRU recency
    /// for lock-free fast-path hits.
    pub fn insert_with_slot_and_second_chance(
        &mut self,
        key: K,
        value: V,
        bytes: usize,
        give_second_chance: impl FnMut(u32) -> bool,
        mut on_evict: impl FnMut(u32),
    ) -> (Option<u32>, usize) {
        self.insert_with_slot_and_second_chance_kv(
            key,
            value,
            bytes,
            give_second_chance,
            |slot, _, _| on_evict(slot),
        )
    }

    /// Inserts `(key, value)` with CLOCK second-chance promotion and an eviction callback receiving
    /// `(slot_idx, key, value)` for every displaced or evicted entry.
    pub fn insert_with_slot_and_second_chance_kv(
        &mut self,
        key: K,
        value: V,
        bytes: usize,
        mut give_second_chance: impl FnMut(u32) -> bool,
        mut on_evict: impl FnMut(u32, K, V),
    ) -> (Option<u32>, usize) {
        let mut reuse_idx: Option<u32> = None;
        if let Some(existing_idx) = self.index.remove(&key) {
            self.unlink(existing_idx);
            let old = self.slots[existing_idx as usize].take();
            if let Some(old) = old {
                self.live_bytes = self.live_bytes.saturating_sub(old.bytes);
                self.len = self.len.saturating_sub(1);
                if bytes <= self.max_bytes {
                    reuse_idx = Some(existing_idx);
                } else {
                    self.free.push(existing_idx);
                    on_evict(existing_idx, old.key, old.value);
                }
            }
        }

        if bytes > self.max_bytes {
            return (None, 0);
        }

        // `bytes <= self.max_bytes` guarantees `self.max_bytes - bytes` cannot underflow and
        // stays exact even when `self.max_bytes == usize::MAX`.
        let max_live_before_insert = self.max_bytes - bytes;
        let mut evicted = 0usize;
        while self.len > 0
            && (self.len >= self.max_entries || self.live_bytes > max_live_before_insert)
        {
            // CLOCK second-chance scan: promote recently fast-hit tails up to once per eviction.
            let mut promoted = 0usize;
            while promoted < self.len && self.tail != NONE {
                let candidate = self.tail;
                if give_second_chance(candidate) {
                    self.move_to_front(candidate);
                    promoted += 1;
                } else {
                    break;
                }
            }
            let Some((evicted_idx, old_k, old_v)) = self.evict_tail_kv() else {
                break;
            };
            on_evict(evicted_idx, old_k, old_v);
            evicted += 1;
        }

        let idx = reuse_idx.unwrap_or_else(|| self.alloc_slot());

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
        (Some(idx), evicted)
    }

    /// Removes and returns the least-recently-used `(key, value)` pair in O(1), or `None` if empty.
    /// Like [`Self::remove`], this does not count as an eviction.
    #[inline]
    pub fn pop_lru(&mut self) -> Option<(K, V)> {
        self.remove_tail().map(|(_, k, v)| (k, v))
    }

    /// Evicts LRU tail entries until `self.live_bytes <= target_bytes`, returning evicted count.
    pub fn trim_to_bytes(&mut self, target_bytes: usize) -> usize {
        self.trim_to_bytes_with_evict(target_bytes, |_, _, _| {})
    }

    /// Evicts LRU tail entries until `self.live_bytes <= target_bytes`, notifying `on_evict`.
    pub fn trim_to_bytes_with_evict(
        &mut self,
        target_bytes: usize,
        mut on_evict: impl FnMut(u32, K, V),
    ) -> usize {
        let mut evicted = 0usize;
        while self.live_bytes > target_bytes {
            let Some((idx, k, v)) = self.evict_tail_kv() else {
                break;
            };
            on_evict(idx, k, v);
            evicted += 1;
        }
        evicted
    }

    /// Walks from LRU tail toward head, evicting entries where `should_evict(&k, &v)` is `true`
    /// until `self.live_bytes <= target_bytes` or all entries are scanned.
    pub fn evict_where_until_bytes(
        &mut self,
        target_bytes: usize,
        mut should_evict: impl FnMut(&K, &V) -> bool,
        mut on_evict: impl FnMut(u32, K, V),
    ) -> usize {
        let mut evicted = 0usize;
        let mut cursor = self.tail;
        while cursor != NONE && self.live_bytes > target_bytes {
            let (prev, matched) = match self.slots[cursor as usize].as_ref() {
                Some(slot) => (slot.prev, should_evict(&slot.key, &slot.value)),
                None => break,
            };
            if matched && let Some(old) = self.remove_slot(cursor) {
                self.evictions = self.evictions.saturating_add(1);
                on_evict(cursor, old.key, old.value);
                evicted += 1;
            }
            cursor = prev;
        }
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
    pub fn retain(&mut self, keep: impl FnMut(&K, &V) -> bool) -> usize {
        let dropped = self.prune_where(keep, |_, _| {});
        self.evictions = self.evictions.saturating_add(dropped as u64);
        dropped
    }

    /// Removes every entry for which `keep(k, v)` returns `false` and appends it to `out` in
    /// oldest-first order without allocating a temporary key buffer.
    pub fn drain_where(&mut self, keep: impl FnMut(&K, &V) -> bool, out: &mut Vec<(K, V)>) {
        self.prune_where(keep, |k, v| out.push((k, v)));
    }

    fn prune_where(
        &mut self,
        mut keep: impl FnMut(&K, &V) -> bool,
        mut on_removed: impl FnMut(K, V),
    ) -> usize {
        let mut dropped = 0usize;
        let mut cursor = self.tail;
        while cursor != NONE {
            let (prev, should_keep) = match self.slots[cursor as usize].as_ref() {
                Some(slot) => (slot.prev, keep(&slot.key, &slot.value)),
                None => break,
            };
            if !should_keep && let Some(old) = self.remove_slot(cursor) {
                on_removed(old.key, old.value);
                dropped += 1;
            }
            cursor = prev;
        }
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

    #[inline]
    fn alloc_slot(&mut self) -> u32 {
        if let Some(free_idx) = self.free.pop() {
            free_idx
        } else {
            let next_idx = self.slots.len() as u32;
            self.slots.push(None);
            next_idx
        }
    }

    #[inline]
    fn remove_slot(&mut self, idx: u32) -> Option<OccupiedSlot<K, V>> {
        self.unlink(idx);
        let old = self.slots[idx as usize].take()?;
        self.index.remove(&old.key);
        self.live_bytes = self.live_bytes.saturating_sub(old.bytes);
        self.len = self.len.saturating_sub(1);
        self.free.push(idx);
        Some(old)
    }

    fn evict_tail_kv(&mut self) -> Option<(u32, K, V)> {
        let evicted = self.remove_tail()?;
        self.evictions = self.evictions.saturating_add(1);
        Some(evicted)
    }

    fn remove_tail(&mut self) -> Option<(u32, K, V)> {
        let idx = self.tail;
        if idx == NONE {
            return None;
        }
        let old = self.remove_slot(idx)?;
        Some((idx, old.key, old.value))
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
mod tests;
