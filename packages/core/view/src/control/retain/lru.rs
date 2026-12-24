//! [`LruMap`]: insertion-ordered map with pinned entries exempt from eviction, backed by
//! [`SlabLru`] for O(1) insert, remove, and pop-oldest with zero steady-state allocations.

use core::hash::Hash;

use nativeview_store::lru::{FastBuildHasher, SlabLru};

/// Map whose unpinned entries pop in insertion order while pinned entries remain exempt.
pub(super) struct LruMap<K, V> {
    unpinned: SlabLru<K, V, FastBuildHasher>,
    pinned: SlabLru<K, V, FastBuildHasher>,
}

impl<K: Eq + Hash + Clone, V> LruMap<K, V> {
    pub(super) fn new() -> Self {
        Self {
            unpinned: SlabLru::bounded_with_hasher(usize::MAX, FastBuildHasher),
            pinned: SlabLru::bounded_with_hasher(usize::MAX, FastBuildHasher),
        }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.unpinned.len() + self.pinned.len()
    }

    /// Number of entries `pop_oldest` can return.
    #[inline]
    pub(super) fn unpinned(&self) -> usize {
        self.unpinned.len()
    }

    #[inline]
    pub(super) fn contains(&self, key: &K) -> bool {
        self.unpinned.contains_key(key) || self.pinned.contains_key(key)
    }

    #[inline]
    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.unpinned.peek(key).or_else(|| self.pinned.peek(key))
    }

    /// Inserts `value` as the newest entry (replacing and returning any previous value of `key`).
    pub(super) fn insert(&mut self, key: K, value: V, pinned: bool) -> Option<V> {
        // Only the other partition needs a removal: `put` overwrites in place, without re-cloning
        // the key, and both partitions are unbounded, so it returns nothing but `key`'s old entry.
        let (target, other) = if pinned {
            (&mut self.pinned, &mut self.unpinned)
        } else {
            (&mut self.unpinned, &mut self.pinned)
        };
        let moved = other.remove(&key);
        moved.or(target.put(key, value).map(|(_, previous)| previous))
    }

    #[inline]
    pub(super) fn remove(&mut self, key: &K) -> Option<V> {
        self.unpinned
            .remove(key)
            .or_else(|| self.pinned.remove(key))
    }

    /// Removes and returns the oldest unpinned entry.
    #[inline]
    pub(super) fn pop_oldest(&mut self) -> Option<(K, V)> {
        self.unpinned.pop_lru()
    }

    /// Entries oldest first, pinned entries last.
    #[inline]
    pub(super) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.unpinned.iter_lru().chain(self.pinned.iter_lru())
    }

    /// Removes every entry for which `keep` returns `false`, appending it to `out`.
    pub(super) fn drain_where(&mut self, mut keep: impl FnMut(&K, &V) -> bool, out: &mut Vec<(K, V)>) {
        self.unpinned.drain_where(&mut keep, out);
        self.pinned.drain_where(keep, out);
    }
}

#[cfg(test)]
mod tests {
    use super::LruMap;

    #[test]
    fn pops_oldest_unpinned_skipping_removed_and_reinserted_keys() {
        let mut m = LruMap::new();
        for k in 0..5u32 {
            m.insert(k, k * 10, false);
        }
        m.insert(9, 90, true);
        assert_eq!(m.remove(&1), Some(10));
        // Re-inserting 0 makes it the newest entry.
        assert_eq!(m.insert(0, 1, false), Some(0));
        assert_eq!(m.unpinned(), 4);
        let order: Vec<u32> = m.iter().map(|(k, _)| *k).collect();
        assert_eq!(order, vec![2, 3, 4, 0, 9]);
        assert_eq!(m.pop_oldest(), Some((2, 20)));
        assert_eq!(m.pop_oldest(), Some((3, 30)));
        assert_eq!(m.pop_oldest(), Some((4, 40)));
        assert_eq!(m.pop_oldest(), Some((0, 1)));
        assert_eq!(m.pop_oldest(), None, "pinned entries never pop");
        assert_eq!(m.len(), 1);
        assert_eq!(m.remove(&9), Some(90));
        assert_eq!(m.len(), 0);
    }

    #[test]
    fn reinserting_moves_a_key_between_partitions() {
        let mut m = LruMap::new();
        assert_eq!(m.insert(1u32, 10, false), None);
        assert_eq!(m.insert(2, 20, true), None);
        // Unpinned -> pinned: never popped again, and held once.
        assert_eq!(m.insert(1, 11, true), Some(10));
        assert_eq!((m.len(), m.unpinned()), (2, 0));
        assert_eq!(m.pop_oldest(), None);
        // Pinned -> unpinned, then overwritten in place.
        assert_eq!(m.insert(2, 21, false), Some(20));
        assert_eq!(m.insert(2, 22, false), Some(21));
        assert_eq!((m.len(), m.unpinned()), (2, 1));
        assert_eq!(m.get(&2), Some(&22));
        assert_eq!(m.pop_oldest(), Some((2, 22)));
        // Pinned overwritten in place.
        assert_eq!(m.insert(1, 12, true), Some(11));
        assert_eq!(m.remove(&1), Some(12));
        assert_eq!(m.len(), 0);
    }

    #[test]
    fn churn_keeps_backing_slots_bounded() {
        let mut m = LruMap::new();
        for round in 0..10_000u32 {
            m.insert(round % 8, round, false);
            if round % 3 == 0 {
                m.remove(&(round % 8));
            }
        }
        assert!(m.unpinned.slot_len() <= 8);
        let mut drained = Vec::new();
        m.drain_where(|k, _| k % 2 == 0, &mut drained);
        assert!(drained.iter().all(|(k, _)| k % 2 == 1));
        assert!(m.iter().all(|(k, _)| k % 2 == 0));
    }
}
