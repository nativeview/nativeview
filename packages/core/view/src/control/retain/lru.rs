//! [`LruMap`]: hash map that remembers insertion order, with O(1) amortized insert, remove, and
//! pop-oldest and no steady-state allocation.

use core::hash::Hash;
use std::collections::VecDeque;

use rustc_hash::FxHashMap;

/// Stamp of entries exempt from eviction.
const PINNED: u64 = u64::MAX;

struct Entry<V> {
    value: V,
    stamp: u64,
}

/// Map whose unpinned entries pop in insertion order.
///
/// `order` keeps `(key, stamp)` per insertion; a removed or re-inserted key leaves a stale record
/// (stamp mismatch) that `pop_oldest` skips and `compact` drops, so removal from the middle stays
/// O(1).
pub(super) struct LruMap<K, V> {
    map: FxHashMap<K, Entry<V>>,
    order: VecDeque<(K, u64)>,
    pinned: Vec<K>,
    next_stamp: u64,
    unpinned: usize,
}

impl<K: Eq + Hash + Clone, V> LruMap<K, V> {
    pub(super) fn new() -> Self {
        Self {
            map: FxHashMap::default(),
            order: VecDeque::new(),
            pinned: Vec::new(),
            next_stamp: 0,
            unpinned: 0,
        }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.map.len()
    }

    /// Number of entries `pop_oldest` can return.
    #[inline]
    pub(super) fn unpinned(&self) -> usize {
        self.unpinned
    }

    #[inline]
    pub(super) fn contains(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    #[inline]
    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|e| &e.value)
    }

    /// Inserts `value` as the newest entry (replacing and returning any previous value of `key`).
    pub(super) fn insert(&mut self, key: K, value: V, pinned: bool) -> Option<V> {
        let previous = self.remove(&key);
        let stamp = if pinned {
            self.pinned.push(key.clone());
            PINNED
        } else {
            if self.order.len() == self.order.capacity() && self.order.len() > self.unpinned {
                self.compact_now();
            }
            let stamp = self.next_stamp;
            self.next_stamp += 1;
            self.order.push_back((key.clone(), stamp));
            self.unpinned += 1;
            stamp
        };
        self.map.insert(key, Entry { value, stamp });
        self.compact();
        previous
    }

    pub(super) fn remove(&mut self, key: &K) -> Option<V> {
        let entry = self.map.remove(key)?;
        if entry.stamp == PINNED {
            if let Some(pos) = self.pinned.iter().position(|k| k == key) {
                self.pinned.swap_remove(pos);
            }
        } else {
            self.unpinned -= 1;
        }
        Some(entry.value)
    }

    /// Removes and returns the oldest unpinned entry.
    pub(super) fn pop_oldest(&mut self) -> Option<(K, V)> {
        while let Some((key, stamp)) = self.order.pop_front() {
            if self.map.get(&key).is_some_and(|e| e.stamp == stamp)
                && let Some(entry) = self.map.remove(&key)
            {
                self.unpinned -= 1;
                return Some((key, entry.value));
            }
        }
        None
    }

    /// Entries oldest first, pinned entries last.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let live = self.order.iter().filter_map(|(key, stamp)| {
            self.map
                .get(key)
                .filter(|e| e.stamp == *stamp)
                .map(|e| (key, &e.value))
        });
        let pinned = self
            .pinned
            .iter()
            .filter_map(|key| self.map.get(key).map(|e| (key, &e.value)));
        live.chain(pinned)
    }

    /// Removes every entry for which `keep` returns `false`, appending it to `out`.
    pub(super) fn drain_where(&mut self, mut keep: impl FnMut(&K, &V) -> bool, out: &mut Vec<(K, V)>) {
        let doomed: Vec<K> = self
            .map
            .iter()
            .filter(|(k, e)| !keep(k, &e.value))
            .map(|(k, _)| k.clone())
            .collect();
        for key in doomed {
            if let Some(value) = self.remove(&key) {
                out.push((key, value));
            }
        }
    }

    /// Drops stale `order` records once they outnumber live ones (in place, no allocation).
    fn compact(&mut self) {
        if self.order.len() <= 2 * self.unpinned + 32 {
            return;
        }
        self.compact_now();
    }

    fn compact_now(&mut self) {
        let map = &self.map;
        self.order
            .retain(|(key, stamp)| map.get(key).is_some_and(|e| e.stamp == *stamp));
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
    fn churn_keeps_order_records_bounded() {
        let mut m = LruMap::new();
        for round in 0..10_000u32 {
            m.insert(round % 8, round, false);
            if round % 3 == 0 {
                m.remove(&(round % 8));
            }
        }
        assert!(m.order.len() <= 2 * m.unpinned() + 33);
        let mut drained = Vec::new();
        m.drain_where(|k, _| k % 2 == 0, &mut drained);
        assert!(drained.iter().all(|(k, _)| k % 2 == 1));
        assert!(m.iter().all(|(k, _)| k % 2 == 0));
    }
}
