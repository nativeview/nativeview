//! Small-wave-optimized priority queue for deterministic reactive effect flushing.
//!
//! Typical UI frames flush either 1 effect or a small wave of effects pushed in ascending
//! `(scope_depth, creation_order)` order (matching subscriber registration order):
//! - **Monotonic fast path (`Mode::SortedAsc`)**: `push` verifies `key >= prev` in 1 comparison
//!   and `pop` advances a `head` cursor in `O(1)` with 0 comparisons and 0 swaps.
//! - **Small unordered path (`Mode::Flat`, `len <= FLAT_THRESHOLD`)**: flat L1-resident linear
//!   min-scan + `swap_remove` with zero heapify overhead.
//! - **Large unordered path (`Mode::Heap`, `len > FLAT_THRESHOLD`)**: in-place Floyd min-heapify
//!   (0 allocations) with `O(log N)` push and pop so large or dynamically growing waves stay
//!   strictly `O(N log N)`.

use crate::effect::WaveKey;

/// Unordered waves up to this length use a flat L1-resident scan instead of a binary heap.
const FLAT_THRESHOLD: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    SortedAsc,
    Flat,
    Heap,
}

/// Deterministic min-priority queue over [`WaveKey`] backed by a single reusable `Vec`.
pub(crate) struct WaveQueue {
    items: Vec<WaveKey>,
    head: usize,
    mode: Mode,
}

impl WaveQueue {
    /// Creates an empty queue with pre-allocated capacity for steady-state 0-alloc flushing.
    #[inline]
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            items: Vec::with_capacity(capacity),
            head: 0,
            mode: Mode::SortedAsc,
        }
    }

    /// Returns `true` if no effects are queued.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.head >= self.items.len()
    }

    /// Borrows the currently queued [`WaveKey`] entries without allocating.
    #[inline]
    pub(crate) fn active_slice(&self) -> &[WaveKey] {
        &self.items[self.head..]
    }

    /// Enqueues a [`WaveKey`]. `O(1)` in sorted/flat modes; `O(log N)` in heap mode.
    #[inline]
    pub(crate) fn push(&mut self, key: WaveKey) {
        match self.mode {
            Mode::SortedAsc => {
                if self.head < self.items.len() && key < self.items[self.items.len() - 1] {
                    self.compact_head();
                    self.mode = Mode::Flat;
                } else if self.head > 0 && self.items.len() == self.items.capacity() {
                    self.compact_head();
                }
                self.items.push(key);
            }
            Mode::Flat => {
                self.items.push(key);
            }
            Mode::Heap => {
                self.items.push(key);
                let idx = self.items.len() - 1;
                self.sift_up(idx);
            }
        }
    }

    /// Promotes all entries from `next_wave` into this queue with 0 allocations.
    ///
    /// When `self` is empty (the standard wave transition), swaps the backing buffers in `O(1)`.
    #[inline]
    pub(crate) fn promote_from(&mut self, next_wave: &mut Vec<WaveKey>) {
        if next_wave.is_empty() {
            return;
        }
        if self.is_empty() {
            self.items.clear();
            self.head = 0;
            core::mem::swap(&mut self.items, next_wave);
            self.mode = if self.items.len() <= 1 {
                Mode::SortedAsc
            } else {
                Mode::Flat
            };
            return;
        }
        self.compact_head();
        self.items.append(next_wave);
        if self.mode == Mode::Heap {
            self.build_heap();
        } else {
            self.mode = Mode::Flat;
        }
    }

    /// Pops the minimum [`WaveKey`] (smallest `(scope_depth, creation_order, effect_id)`).
    #[inline]
    pub(crate) fn pop(&mut self) -> Option<WaveKey> {
        let rem = self.items.len() - self.head;
        if rem == 0 {
            return None;
        }
        if rem == 1 {
            let out = self.items[self.head];
            self.items.clear();
            self.head = 0;
            self.mode = Mode::SortedAsc;
            return Some(out);
        }
        match self.mode {
            Mode::SortedAsc => {
                let out = self.items[self.head];
                self.head += 1;
                Some(out)
            }
            Mode::Flat => {
                debug_assert_eq!(self.head, 0);
                if rem <= FLAT_THRESHOLD {
                    let mut min_idx = 0usize;
                    for i in 1..rem {
                        if self.items[i] < self.items[min_idx] {
                            min_idx = i;
                        }
                    }
                    return Some(self.items.swap_remove(min_idx));
                }
                self.build_heap();
                self.mode = Mode::Heap;
                Some(self.pop_heap_non_empty())
            }
            Mode::Heap => {
                debug_assert_eq!(self.head, 0);
                Some(self.pop_heap_non_empty())
            }
        }
    }

    #[inline]
    fn compact_head(&mut self) {
        if self.head > 0 {
            let len = self.items.len();
            self.items.copy_within(self.head..len, 0);
            self.items.truncate(len - self.head);
            self.head = 0;
        }
    }

    #[inline]
    fn pop_heap_non_empty(&mut self) -> WaveKey {
        let out = self.items.swap_remove(0);
        if self.items.len() <= 1 {
            self.mode = Mode::SortedAsc;
        } else {
            self.sift_down(0);
        }
        out
    }

    fn build_heap(&mut self) {
        let len = self.items.len();
        for i in (0..len / 2).rev() {
            self.sift_down(i);
        }
    }

    #[inline]
    fn sift_up(&mut self, mut idx: usize) {
        while idx > 0 {
            let parent = (idx - 1) >> 1;
            if self.items[idx] < self.items[parent] {
                self.items.swap(idx, parent);
                idx = parent;
            } else {
                break;
            }
        }
    }

    #[inline]
    fn sift_down(&mut self, mut idx: usize) {
        let len = self.items.len();
        loop {
            let left = (idx << 1) + 1;
            if left >= len {
                break;
            }
            let right = left + 1;
            let smallest = if right < len && self.items[right] < self.items[left] {
                right
            } else {
                left
            };
            if self.items[smallest] < self.items[idx] {
                self.items.swap(idx, smallest);
                idx = smallest;
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    use crate::effect::WaveKey;
    use crate::ids::EffectSlotId;

    use super::{Mode, WaveQueue, FLAT_THRESHOLD};

    fn key(depth: u32, order: u64) -> WaveKey {
        WaveKey {
            scope_depth: depth,
            creation_order: order,
            effect_id: EffectSlotId::new(order as u32, 1),
        }
    }

    #[test]
    fn single_monotonic_and_small_unordered_waves_match_binary_heap() {
        let mut q = WaveQueue::with_capacity(32);
        assert!(q.is_empty());
        assert_eq!(q.pop(), None);

        // Single element fast path.
        q.push(key(2, 10));
        assert!(!q.is_empty());
        assert_eq!(q.pop(), Some(key(2, 10)));
        assert!(q.is_empty());

        // Monotonic ascending wave stays in SortedAsc mode with O(1) pops.
        for i in 1..=16u64 {
            q.push(key(0, i));
        }
        assert_eq!(q.mode, Mode::SortedAsc);
        for i in 1..=16u64 {
            assert_eq!(q.pop(), Some(key(0, i)));
        }
        assert!(q.is_empty());

        // Partial monotonic drain followed by out-of-order push compacts head and preserves order.
        for i in 1..=6u64 {
            q.push(key(1, i));
        }
        assert_eq!(q.pop(), Some(key(1, 1)));
        assert_eq!(q.pop(), Some(key(1, 2)));
        q.push(key(0, 99)); // smaller depth than remaining keys
        assert_eq!(q.mode, Mode::Flat);
        assert_eq!(q.pop(), Some(key(0, 99)));
        for i in 3..=6u64 {
            assert_eq!(q.pop(), Some(key(1, i)));
        }
        assert!(q.is_empty());

        // Exact flat-threshold unordered wave.
        let mut ref_heap = BinaryHeap::new();
        for i in 0..FLAT_THRESHOLD {
            let k = key(((i * 7) % 5) as u32, (FLAT_THRESHOLD - i) as u64);
            q.push(k);
            ref_heap.push(Reverse(k));
        }
        while let Some(Reverse(expected)) = ref_heap.pop() {
            assert_eq!(q.pop(), Some(expected));
        }
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn large_wave_and_interleaved_push_pop_match_binary_heap() {
        let mut q = WaveQueue::with_capacity(32);
        let mut ref_heap = BinaryHeap::new();

        // Deterministic xorshift64 sequence spanning SortedAsc -> Flat -> Heap -> SortedAsc.
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut next_u64 = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut order = 1u64;
        for round in 0..64 {
            let push_count = match round % 4 {
                0 => 1,
                1 => 6,
                2 => FLAT_THRESHOLD + 12,
                _ => 40,
            };
            for _ in 0..push_count {
                let k = key((next_u64() % 12) as u32, order);
                order += 1;
                q.push(k);
                ref_heap.push(Reverse(k));
            }
            for _ in 0..(push_count / 2) {
                let expected = ref_heap.pop().map(|Reverse(k)| k);
                assert_eq!(q.pop(), expected);
            }
            for _ in 0..5 {
                let k = key((next_u64() % 12) as u32, order);
                order += 1;
                q.push(k);
                ref_heap.push(Reverse(k));
            }
            while let Some(Reverse(expected)) = ref_heap.pop() {
                assert_eq!(q.pop(), Some(expected));
            }
            assert!(q.is_empty());
            assert_eq!(q.mode, Mode::SortedAsc);
        }
    }

    #[test]
    fn promote_from_empty_and_non_empty_preserves_order_and_capacity() {
        let mut q = WaveQueue::with_capacity(32);
        let mut next = Vec::with_capacity(32);
        next.push(key(3, 5));
        next.push(key(1, 2));
        next.push(key(1, 1));

        q.promote_from(&mut next);
        assert!(next.is_empty());
        assert!(next.capacity() >= 32);
        assert_eq!(q.pop(), Some(key(1, 1)));

        // Promote into non-empty queue (including across heap transition).
        for i in 0..20u64 {
            next.push(key((i % 4) as u32, 100 + i));
        }
        q.promote_from(&mut next);
        assert!(next.is_empty());

        let mut prev = q.pop().expect("first");
        while let Some(cur) = q.pop() {
            assert!(prev <= cur, "out of order: {prev:?} > {cur:?}");
            prev = cur;
        }
    }
}
