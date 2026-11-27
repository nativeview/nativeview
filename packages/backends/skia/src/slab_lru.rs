//! Pre-allocated intrusive doubly-linked LRU cache (`SlabLru`) with O(1) touch/eviction,
//! strict `max_entries` + `max_bytes` caps, and zero heap allocations on hit.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

const NONE: u32 = u32::MAX;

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
/// Lookup (`get_mut` / `get`) updates recency purely via `u32` slot indices with zero heap
/// allocations. Used across text shaping caches, decoded image LRU, and Skia GPU resource caches.
#[derive(Debug)]
pub struct SlabLru<K, V> {
    slots: Vec<Option<OccupiedSlot<K, V>>>,
    free: Vec<u32>,
    index: HashMap<K, u32>,
    head: u32,
    tail: u32,
    len: usize,
    max_entries: usize,
    max_bytes: usize,
    live_bytes: usize,
    evictions: u64,
}

impl<K, V> SlabLru<K, V>
where
    K: Eq + Hash + Clone,
{
    /// Creates an empty [`SlabLru`] bounded by `max_entries` and `max_bytes`.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self::with_initial_capacity(max_entries, max_bytes, 0)
    }

    /// Creates an empty [`SlabLru`] with pre-allocated slot and index storage.
    pub fn with_initial_capacity(max_entries: usize, max_bytes: usize, initial_cap: usize) -> Self {
        let max_entries = max_entries.max(1);
        let max_bytes = max_bytes.max(1);
        let cap = initial_cap.min(max_entries);
        Self {
            slots: Vec::with_capacity(cap),
            free: Vec::with_capacity(cap),
            index: HashMap::with_capacity(cap),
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
        if let Some(&existing_idx) = self.index.get(&key) {
            self.unlink(existing_idx);
            if let Some(old) = self.slots[existing_idx as usize].take() {
                self.live_bytes = self.live_bytes.saturating_sub(old.bytes);
                self.len = self.len.saturating_sub(1);
            }
            self.index.remove(&key);
            self.free.push(existing_idx);
        }

        if bytes > self.max_bytes {
            return 0;
        }

        let mut evicted = 0usize;
        while self.len > 0
            && (self.len >= self.max_entries
                || self.live_bytes.saturating_add(bytes) > self.max_bytes)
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
        self.live_bytes = self.live_bytes.saturating_add(bytes);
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
    use super::*;

    #[test]
    fn lru_evicts_least_recently_used_under_entry_and_byte_caps() {
        let mut lru: SlabLru<u32, u32> = SlabLru::new(3, 100);
        lru.insert(1, 10, 30);
        lru.insert(2, 20, 30);
        lru.insert(3, 30, 30);
        assert_eq!(lru.len(), 3);
        assert_eq!(lru.live_bytes(), 90);

        // Touch 1 so 2 becomes LRU.
        assert_eq!(lru.get_mut(&1), Some(&mut 10));
        assert_eq!(lru.insert(4, 40, 30), 1);
        assert!(lru.peek(&2).is_none());
        assert_eq!(lru.peek(&1), Some(&10));
        assert_eq!(lru.peek(&3), Some(&30));
        assert_eq!(lru.peek(&4), Some(&40));
        assert_eq!(lru.live_bytes(), 90);

        // Byte cap forces multiple evictions when inserting a larger item.
        assert_eq!(lru.insert(5, 50, 70), 2);
        assert_eq!(lru.len(), 2);
        assert_eq!(lru.live_bytes(), 100);
        assert_eq!(lru.peek(&4), Some(&40));
        assert_eq!(lru.peek(&5), Some(&50));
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
    fn retain_and_10k_churn_stay_strictly_bounded() {
        let mut lru: SlabLru<u32, (u32, bool)> = SlabLru::with_initial_capacity(32, 4096, 32);
        for i in 0..10_000u32 {
            lru.insert(i, (i, i % 2 == 0), 128);
            assert!(lru.len() <= 32);
            assert!(lru.live_bytes() <= 4096);
        }
        assert_eq!(lru.len(), 32);
        assert_eq!(lru.live_bytes(), 32 * 128);

        let dropped = lru.retain(|_, (_, keep)| *keep);
        assert_eq!(dropped, 16);
        assert_eq!(lru.len(), 16);
        assert_eq!(lru.live_bytes(), 16 * 128);

        let cleared = lru.clear();
        assert_eq!(cleared, 16);
        assert!(lru.is_empty());
        assert_eq!(lru.live_bytes(), 0);
    }
}
