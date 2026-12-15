//! Double-ended dual-accumulator Fenwick tree (Binary Indexed Tree) for O(log N) variable-size
//! list geometry and amortized **O(1)** appends **and** prepends.
//!
//! Each item is in one of three states:
//! - **Default-estimated**: unmeasured (`measured_bits[i] == 0`) with `sizes[i] == Px16::ZERO`.
//!   Contributes `(explicit = 0, default_count = 1)` to the BIT, so changing `default_estimate`
//!   updates every unmeasured default row in **O(1)** with zero tree rebuild.
//! - **Explicitly estimated**: unmeasured (`measured_bits[i] == 0`) with `sizes[i] != Px16::ZERO`,
//!   supporting heterogeneous per-type estimates in multi-type lists.
//! - **Measured**: `measured_bits[i] == 1` with exact `sizes[i]`.
//!
//! Internally the sequence is split into two halves — a reversed `front` half (handling prepends
//! and front removals at its tail in amortized O(1) / O(log F)) and a normal `back` half (handling
//! appends and tail truncations in amortized O(1) / O(log B)). When no prepends have occurred,
//! `front` stays empty with zero heap allocations and queries execute directly on `back`.

mod bitset;
mod half;

pub(crate) use bitset::SplitBitset;
use half::FenwickHalf;

use crate::px::{Px16, Px16Sum};

/// Double-ended dual-accumulator Fenwick tree storing `(explicit_sum: u64, default_count: u32)`
/// per BIT node alongside compact `Vec<u64>` measured bitsets (0.125 bytes/item).
#[derive(Clone, Debug)]
pub struct FenwickSizeTree {
    /// Prepended prefix `0..front.len()` stored in reverse order: logical `i` lives at
    /// `front.len() - 1 - i`. Empty (zero allocations) until the first `prepend` / `insert_at(0)`.
    front: FenwickHalf,
    /// Main suffix `front.len()..len()` stored in forward order: logical `i` lives at
    /// `i - front.len()`.
    back: FenwickHalf,
}

impl Default for FenwickSizeTree {
    fn default() -> Self {
        Self::new(0)
    }
}

impl FenwickSizeTree {
    /// Creates a tree of `len` unmeasured items following `default_estimate` in O(N) time.
    pub fn new(len: usize) -> Self {
        let mut tree = Self {
            front: FenwickHalf::new_empty(),
            back: FenwickHalf::new_empty(),
        };
        tree.reset(len);
        tree
    }

    /// Resets the tree to `len` unmeasured default-estimated items, reusing existing allocations.
    pub fn reset(&mut self, len: usize) {
        self.front.clear();
        self.back.reset(len);
    }

    /// Number of items tracked.
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.front.len() + self.back.len()
    }

    /// Returns `true` when the tree holds zero items.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.front.is_empty() && self.back.is_empty()
    }

    /// Number of items with a recorded measurement.
    #[inline(always)]
    pub fn measured_count(&self) -> usize {
        self.front.measured_count + self.back.measured_count
    }

    /// Number of items without a recorded measurement.
    #[inline(always)]
    pub fn unmeasured_count(&self) -> usize {
        self.len().saturating_sub(self.measured_count())
    }

    /// Returns `true` if item `index` has been measured.
    #[inline]
    pub fn is_measured(&self, index: usize) -> bool {
        let f = self.front.len();
        if index < f {
            self.front.is_measured(f - 1 - index)
        } else {
            self.back.is_measured(index - f)
        }
    }

    /// Effective size of item `index` in O(1), substituting `default_estimate` when needed.
    #[inline]
    pub fn size_of(&self, index: usize, default_estimate: Px16) -> Px16 {
        let f = self.front.len();
        if index < f {
            self.front.size_of(f - 1 - index, default_estimate)
        } else {
            self.back.size_of(index - f, default_estimate)
        }
    }

    /// Total extent of all items in **O(1)** time.
    ///
    /// Changing `default_estimate` updates every default-estimated item immediately with zero
    /// tree modifications.
    #[inline(always)]
    pub fn total_extent(&self, default_estimate: Px16) -> Px16Sum {
        let total_explicit = self
            .front
            .total_explicit
            .saturating_add(self.back.total_explicit);
        let total_default =
            u64::from(self.front.total_default) + u64::from(self.back.total_default);
        let default_sum = total_default.saturating_mul(u64::from(default_estimate.0));
        Px16Sum(total_explicit.saturating_add(default_sum))
    }

    /// Cumulative sum of items `0..count` in **O(log N)** time with zero allocations.
    #[inline]
    pub fn prefix_sum(&self, count: usize, default_estimate: Px16) -> Px16Sum {
        let len = self.len();
        let clamped = count.min(len);
        if clamped == 0 {
            return Px16Sum::ZERO;
        }
        let f = self.front.len();
        let (explicit, default_cnt) = if f == 0 {
            let (e, d) = self.back.prefix_raw(clamped);
            (e, u64::from(d))
        } else if clamped <= f {
            let (tail_e, tail_d) = self.front.prefix_raw(f - clamped);
            (
                self.front.total_explicit - tail_e,
                u64::from(self.front.total_default) - u64::from(tail_d),
            )
        } else {
            let (back_e, back_d) = self.back.prefix_raw(clamped - f);
            (
                self.front.total_explicit.saturating_add(back_e),
                u64::from(self.front.total_default) + u64::from(back_d),
            )
        };
        let default_sum = default_cnt.saturating_mul(u64::from(default_estimate.0));
        Px16Sum(explicit.saturating_add(default_sum))
    }

    /// Alias for [`Self::prefix_sum`]: logical start offset of `index` (excluding gaps/padding).
    #[inline]
    pub fn offset_of(&self, index: usize, default_estimate: Px16) -> Px16Sum {
        self.prefix_sum(index, default_estimate)
    }

    /// O(log N) binary-lifting lower bound without inter-item gaps.
    ///
    /// Returns `(index, offset_of(index))` for the first item whose end offset exceeds
    /// `offset_px16`. When `offset_px16 == 0`, returns `(0, 0)`. When `offset_px16 >= total`,
    /// returns `(len, total)`.
    #[inline]
    pub fn lower_bound_with_offset(
        &self,
        offset_px16: Px16Sum,
        default_estimate: Px16,
    ) -> (usize, Px16Sum) {
        self.lower_bound_with_gap(offset_px16, default_estimate, Px16::ZERO)
    }

    /// O(log N) binary-lifting lower bound accounting for a uniform inter-item `gap_px16`.
    ///
    /// Item `i` occupies `[prefix(i) + i * gap, prefix(i + 1) + i * gap)` followed by a gap of
    /// `gap` (for `i + 1 < len`). Returns `(index, start_offset_excluding_padding)` with zero
    /// heap allocations.
    pub fn lower_bound_with_gap(
        &self,
        target_px16: Px16Sum,
        default_estimate: Px16,
        gap_px16: Px16,
    ) -> (usize, Px16Sum) {
        let f = self.front.len();
        let b = self.back.len();
        let len = f + b;
        if len == 0 || target_px16.0 == 0 {
            return (0, Px16Sum::ZERO);
        }

        let est = u64::from(default_estimate.0);
        let gap = u64::from(gap_px16.0);
        let total_gaps = (len.saturating_sub(1) as u64).saturating_mul(gap);
        let total = self.total_extent(default_estimate).0.saturating_add(total_gaps);
        if target_px16.0 >= total {
            return (len, Px16Sum(total));
        }

        if f == 0 {
            let (idx, off) = self.back.lower_bound_le(target_px16.0, est, gap);
            return (idx, Px16Sum(off));
        }

        let front_exp = self.front.total_explicit;
        let front_def = u64::from(self.front.total_default);
        let front_extent = front_exp.saturating_add(front_def.saturating_mul(est));
        let offset_at_f = front_extent.saturating_add((f as u64).saturating_mul(gap));

        if b > 0 && target_px16.0 >= offset_at_f {
            let rem = target_px16.0 - offset_at_f;
            let (j, back_off) = self.back.lower_bound_le(rem, est, gap);
            return (f + j, Px16Sum(offset_at_f.saturating_add(back_off)));
        }

        // Target lies inside `front`: find the largest logical `idx` in `0..f` such that
        // `prefix(idx) + idx * gap <= target`, which is equivalent to the smallest `r = f - idx`
        // in `1..=f` with `front.prefix(r) + r * gap >= offset_at_f - target`.
        let need = offset_at_f - target_px16.0;
        let (r0, acc_exp, acc_def) = self.front.lower_bound_lt(need, est, gap);
        let idx = f - 1 - r0;
        let (item_exp, item_def) = self.front.item_contrib(r0);
        let logical_exp = front_exp - (acc_exp + item_exp);
        let logical_def = front_def - (acc_def + item_def);
        let base_offset = logical_exp
            .saturating_add(logical_def.saturating_mul(est))
            .saturating_add((idx as u64).saturating_mul(gap));
        (idx, Px16Sum(base_offset))
    }

    /// Records a measured size for `index` in **O(log N)** with **0 heap allocations**.
    ///
    /// Returns the previous stored `Px16` (`Px16::ZERO` if it was default-estimated), or `None`
    /// if `index` is out of bounds.
    pub fn set_measured(&mut self, index: usize, size: Px16) -> Option<Px16> {
        let f = self.front.len();
        if index < f {
            self.front.set_measured(f - 1 - index, size)
        } else {
            self.back.set_measured(index - f, size)
        }
    }

    /// Sets a per-item explicit estimate (without marking `index` measured) in **O(log N)**,
    /// 0 allocations.
    ///
    /// Passing `Px16::ZERO` restores `index` to follow the dynamic `default_estimate`.
    /// Does nothing and returns `false` if `index` is out of bounds or already measured.
    pub fn set_estimated(&mut self, index: usize, size: Px16) -> bool {
        let f = self.front.len();
        if index < f {
            self.front.set_estimated(f - 1 - index, size)
        } else {
            self.back.set_estimated(index - f, size)
        }
    }

    /// Clears the measured flag on `index` and reverts it to the dynamic `default_estimate`
    /// in **O(log N)** with zero allocations.
    pub fn clear_measured(&mut self, index: usize) -> bool {
        let f = self.front.len();
        if index < f {
            self.front.clear_measured(f - 1 - index)
        } else {
            self.back.clear_measured(index - f)
        }
    }

    /// Resets every item to unmeasured default-estimated while preserving `len` and capacities.
    pub fn clear_all_measurements(&mut self) {
        let len = self.len();
        self.reset(len);
    }

    /// Appends `count` unmeasured default-estimated items in amortized **O(1)** per element
    /// (or O(count) linear rebuild for large bulk appends).
    pub fn append(&mut self, count: usize) {
        self.back.append(count);
    }

    /// Prepends `count` unmeasured default-estimated items at index `0` in amortized **O(1)**
    /// per element without shifting or rebuilding existing suffix items.
    pub fn prepend(&mut self, count: usize) {
        self.front.append(count);
    }

    /// Inserts `count` unmeasured default-estimated items at `index` (clamped to `len`).
    ///
    /// Both `index == 0` (`prepend`) and `index >= len` (`append`) run in amortized **O(1)** per
    /// inserted item.
    pub fn insert_at(&mut self, index: usize, count: usize) {
        if count == 0 {
            return;
        }
        let len = self.len();
        let pos = index.min(len);
        if pos == 0 {
            self.prepend(count);
            return;
        }
        if pos == len {
            self.append(count);
            return;
        }
        let f = self.front.len();
        if pos < f {
            self.front.insert_at(f - pos, count);
        } else if pos == f && f <= self.back.len() {
            self.front.insert_at(0, count);
        } else {
            self.back.insert_at(pos - f, count);
        }
    }

    /// Removes `count` items starting at `index`.
    ///
    /// Removals from the front prefix (`index == 0, count <= front_len`) or tail run in
    /// **O(log N)** without rebuilding the remaining half.
    pub fn remove_at(&mut self, index: usize, count: usize) {
        let old_len = self.len();
        if count == 0 || index >= old_len {
            return;
        }
        let actual = count.min(old_len - index);
        let f = self.front.len();
        if index + actual <= f {
            let rev_start = f - index - actual;
            self.front.remove_at(rev_start, actual);
        } else if index >= f {
            self.back.remove_at(index - f, actual);
        } else {
            let front_del = f - index;
            let back_del = actual - front_del;
            if index == 0 {
                self.front.clear();
            } else {
                self.front.remove_at(0, front_del);
            }
            if back_del == self.back.len() {
                self.back.clear();
            } else {
                self.back.remove_at(0, back_del);
            }
        }
    }

    /// Truncates the tree to `new_len` items.
    pub fn truncate(&mut self, new_len: usize) {
        if new_len >= self.len() {
            return;
        }
        let f = self.front.len();
        if new_len >= f {
            self.back.truncate(new_len - f);
        } else {
            self.back.clear();
            self.front.remove_at(0, f - new_len);
        }
    }

    /// Empties the tree while retaining allocated buffers.
    pub fn clear(&mut self) {
        self.front.clear();
        self.back.clear();
    }
}

#[cfg(test)]
mod tests;
