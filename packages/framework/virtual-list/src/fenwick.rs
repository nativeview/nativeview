//! Dual-accumulator Fenwick tree (Binary Indexed Tree) for O(log N) variable-size list geometry.
//!
//! Each item is in one of three states:
//! - **Default-estimated**: unmeasured (`measured_bits[i] == 0`) with `sizes[i] == Px16::ZERO`.
//!   Contributes `(explicit = 0, default_count = 1)` to the BIT, so changing `default_estimate`
//!   updates every unmeasured default row in **O(1)** with zero tree rebuild.
//! - **Explicitly estimated**: unmeasured (`measured_bits[i] == 0`) with `sizes[i] != Px16::ZERO`,
//!   supporting heterogeneous per-type estimates in multi-type lists.
//! - **Measured**: `measured_bits[i] == 1` with exact `sizes[i]`.

use crate::px::{Px16, Px16Sum};

/// Dual-accumulator Fenwick tree storing `(explicit_sum: u64, default_count: u32)` per BIT node
/// alongside a compact `Vec<u64>` measured bitset (0.125 bytes/item).
#[derive(Clone, Debug)]
pub struct FenwickSizeTree {
    /// Per-item stored size. `Px16::ZERO` when unmeasured and following `default_estimate`.
    sizes: Vec<Px16>,
    /// Compact 1-bit-per-item measured flag (`0.125 B/item`).
    measured_bits: Vec<u64>,
    /// 1-indexed Fenwick tree of explicit sizes (measured + explicit per-item estimates).
    bit_explicit: Vec<u64>,
    /// 1-indexed Fenwick tree of default-estimated item counts.
    bit_default: Vec<u32>,
    /// Cached sum of all explicit sizes for O(1) `total_extent`.
    total_explicit: u64,
    /// Cached count of default-estimated items for O(1) `total_extent`.
    total_default: u32,
    /// Cached count of measured items (`measured_bits` popcount).
    measured_count: usize,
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
            sizes: Vec::new(),
            measured_bits: Vec::new(),
            bit_explicit: Vec::new(),
            bit_default: Vec::new(),
            total_explicit: 0,
            total_default: 0,
            measured_count: 0,
        };
        tree.reset(len);
        tree
    }

    /// Resets the tree to `len` unmeasured default-estimated items, reusing existing allocations.
    pub fn reset(&mut self, len: usize) {
        self.sizes.clear();
        self.sizes.resize(len, Px16::ZERO);

        let words = words_for_bits(len);
        self.measured_bits.clear();
        self.measured_bits.resize(words, 0);

        self.bit_explicit.clear();
        self.bit_explicit.resize(len + 1, 0);

        self.bit_default.clear();
        self.bit_default.resize(len + 1, 0);
        for (i, slot) in self.bit_default.iter_mut().enumerate().skip(1) {
            // Node `i` in a 1-indexed BIT covers `lowbit(i)` entries.
            *slot = lowbit(i) as u32;
        }

        self.total_explicit = 0;
        self.total_default = len as u32;
        self.measured_count = 0;
    }

    /// Number of items tracked.
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    /// Returns `true` when the tree holds zero items.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    /// Number of items with a recorded measurement.
    #[inline(always)]
    pub fn measured_count(&self) -> usize {
        self.measured_count
    }

    /// Number of items without a recorded measurement.
    #[inline(always)]
    pub fn unmeasured_count(&self) -> usize {
        self.sizes.len().saturating_sub(self.measured_count)
    }

    /// Returns `true` if item `index` has been measured.
    #[inline]
    pub fn is_measured(&self, index: usize) -> bool {
        if index >= self.sizes.len() {
            return false;
        }
        get_bit(&self.measured_bits, index)
    }

    /// Effective size of item `index` in O(1), substituting `default_estimate` when needed.
    #[inline]
    pub fn size_of(&self, index: usize, default_estimate: Px16) -> Px16 {
        let Some(&stored) = self.sizes.get(index) else {
            return Px16::ZERO;
        };
        if self.uses_default(index, stored) {
            default_estimate
        } else {
            stored
        }
    }

    /// Total extent of all items in **O(1)** time.
    ///
    /// Changing `default_estimate` updates every default-estimated item immediately with zero
    /// tree modifications.
    #[inline(always)]
    pub fn total_extent(&self, default_estimate: Px16) -> Px16Sum {
        let default_sum = u64::from(self.total_default).saturating_mul(u64::from(default_estimate.0));
        Px16Sum(self.total_explicit.saturating_add(default_sum))
    }

    /// Cumulative sum of items `0..count` in **O(log N)** time with zero allocations.
    #[inline]
    pub fn prefix_sum(&self, count: usize, default_estimate: Px16) -> Px16Sum {
        let clamped = count.min(self.sizes.len());
        let (explicit, default_cnt) = self.prefix_raw(clamped);
        let default_sum = u64::from(default_cnt).saturating_mul(u64::from(default_estimate.0));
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
        let len = self.sizes.len();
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

        let mut idx = 0usize;
        let mut acc_explicit = 0u64;
        let mut acc_default = 0u64;

        let mut step = highest_power_of_two(len);
        while step > 0 {
            let next = idx + step;
            if next < len {
                let cand_explicit = acc_explicit.saturating_add(self.bit_explicit[next]);
                let cand_default = acc_default + u64::from(self.bit_default[next]);
                let cand_sum = cand_explicit
                    .saturating_add(cand_default.saturating_mul(est))
                    .saturating_add((next as u64).saturating_mul(gap));
                if cand_sum <= target_px16.0 {
                    idx = next;
                    acc_explicit = cand_explicit;
                    acc_default = cand_default;
                }
            }
            step >>= 1;
        }

        let base_offset = acc_explicit
            .saturating_add(acc_default.saturating_mul(est))
            .saturating_add((idx as u64).saturating_mul(gap));

        (idx, Px16Sum(base_offset))
    }

    /// Records a measured size for `index` in **O(log N)** with **0 heap allocations**.
    ///
    /// Returns the previous stored `Px16` (`Px16::ZERO` if it was default-estimated), or `None`
    /// if `index` is out of bounds.
    pub fn set_measured(&mut self, index: usize, size: Px16) -> Option<Px16> {
        if index >= self.sizes.len() {
            return None;
        }
        let prev_stored = self.sizes[index];
        let was_measured = get_bit(&self.measured_bits, index);
        let was_default = !was_measured && prev_stored.0 == 0;

        let old_explicit = if was_default { 0u64 } else { u64::from(prev_stored.0) };
        let new_explicit = u64::from(size.0);

        self.sizes[index] = size;
        if !was_measured {
            set_bit(&mut self.measured_bits, index, true);
            self.measured_count += 1;
        }

        let explicit_delta = new_explicit as i64 - old_explicit as i64;
        let default_delta = if was_default { -1i32 } else { 0i32 };
        if explicit_delta != 0 || default_delta != 0 {
            self.bit_add(index, explicit_delta, default_delta);
        }
        Some(prev_stored)
    }

    /// Sets a per-item explicit estimate (without marking `index` measured) in **O(log N)**,
    /// 0 allocations.
    ///
    /// Passing `Px16::ZERO` restores `index` to follow the dynamic `default_estimate`.
    /// Does nothing and returns `false` if `index` is out of bounds or already measured.
    pub fn set_estimated(&mut self, index: usize, size: Px16) -> bool {
        if index >= self.sizes.len() || get_bit(&self.measured_bits, index) {
            return false;
        }
        let prev_stored = self.sizes[index];
        if prev_stored == size {
            return true;
        }
        let was_default = prev_stored.0 == 0;
        let now_default = size.0 == 0;

        let old_explicit = if was_default { 0u64 } else { u64::from(prev_stored.0) };
        let new_explicit = if now_default { 0u64 } else { u64::from(size.0) };

        self.sizes[index] = size;
        let explicit_delta = new_explicit as i64 - old_explicit as i64;
        let default_delta = match (was_default, now_default) {
            (true, false) => -1i32,
            (false, true) => 1i32,
            _ => 0i32,
        };
        if explicit_delta != 0 || default_delta != 0 {
            self.bit_add(index, explicit_delta, default_delta);
        }
        true
    }

    /// Clears the measured flag on `index` and reverts it to the dynamic `default_estimate`
    /// in **O(log N)** with zero allocations.
    pub fn clear_measured(&mut self, index: usize) -> bool {
        if index >= self.sizes.len() {
            return false;
        }
        let was_measured = get_bit(&self.measured_bits, index);
        let prev_stored = self.sizes[index];
        let was_default = !was_measured && prev_stored.0 == 0;
        if was_default {
            return true;
        }

        let old_explicit = u64::from(prev_stored.0);
        self.sizes[index] = Px16::ZERO;
        if was_measured {
            set_bit(&mut self.measured_bits, index, false);
            self.measured_count = self.measured_count.saturating_sub(1);
        }
        self.bit_add(index, -(old_explicit as i64), 1);
        true
    }

    /// Resets every item to unmeasured default-estimated while preserving `len` and capacities.
    pub fn clear_all_measurements(&mut self) {
        let len = self.sizes.len();
        self.reset(len);
    }

    /// Appends `count` unmeasured default-estimated items.
    ///
    /// Uses amortized O(1) per appended element when `count` is small relative to `len`,
    /// or O(N) linear rebuild for bulk appends.
    pub fn append(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let old_len = self.sizes.len();
        let new_len = old_len + count;
        self.sizes.resize(new_len, Px16::ZERO);
        self.measured_bits.resize(words_for_bits(new_len), 0);

        if count > old_len / 4 + 64 {
            self.rebuild_bit();
            return;
        }

        self.bit_explicit.reserve(count);
        self.bit_default.reserve(count);
        for i in (old_len + 1)..=new_len {
            let lb = lowbit(i);
            let mut sum_exp = 0u64;
            let mut sum_def = 1u32;
            let mut k = 1usize;
            while k < lb {
                sum_exp += self.bit_explicit[i - k];
                sum_def += self.bit_default[i - k];
                k <<= 1;
            }
            self.bit_explicit.push(sum_exp);
            self.bit_default.push(sum_def);
        }
        self.total_default = self.total_default.saturating_add(count as u32);
    }

    /// Prepends `count` unmeasured default-estimated items at index `0`.
    pub fn prepend(&mut self, count: usize) {
        self.insert_at(0, count);
    }

    /// Inserts `count` unmeasured default-estimated items at `index` (clamped to `len`).
    pub fn insert_at(&mut self, index: usize, count: usize) {
        if count == 0 {
            return;
        }
        let old_len = self.sizes.len();
        let pos = index.min(old_len);
        if pos == old_len {
            self.append(count);
            return;
        }

        let new_len = old_len + count;
        self.sizes.resize(new_len, Px16::ZERO);
        self.sizes.copy_within(pos..old_len, pos + count);
        self.sizes[pos..pos + count].fill(Px16::ZERO);

        bitset_insert_zeros(&mut self.measured_bits, old_len, pos, count);
        self.rebuild_bit();
    }

    /// Removes `count` items starting at `index`.
    pub fn remove_at(&mut self, index: usize, count: usize) {
        let old_len = self.sizes.len();
        if count == 0 || index >= old_len {
            return;
        }
        let actual = count.min(old_len - index);
        if index + actual == old_len {
            self.truncate(index);
            return;
        }

        let removed_measured = bitset_count_range(&self.measured_bits, index, index + actual);
        self.measured_count = self.measured_count.saturating_sub(removed_measured);

        self.sizes.drain(index..index + actual);
        bitset_remove(&mut self.measured_bits, old_len, index, actual);
        self.rebuild_bit();
    }

    /// Truncates the tree to `new_len` items in O(log N + removed/64) time.
    pub fn truncate(&mut self, new_len: usize) {
        let old_len = self.sizes.len();
        if new_len >= old_len {
            return;
        }
        let removed_measured = bitset_count_range(&self.measured_bits, new_len, old_len);
        self.measured_count = self.measured_count.saturating_sub(removed_measured);

        self.sizes.truncate(new_len);
        bitset_truncate(&mut self.measured_bits, new_len);
        self.bit_explicit.truncate(new_len + 1);
        self.bit_default.truncate(new_len + 1);

        let (explicit, default_cnt) = self.prefix_raw(new_len);
        self.total_explicit = explicit;
        self.total_default = default_cnt;
    }

    /// Empties the tree while retaining allocated buffers.
    pub fn clear(&mut self) {
        self.sizes.clear();
        self.measured_bits.clear();
        self.bit_explicit.truncate(1);
        self.bit_default.truncate(1);
        if self.bit_explicit.is_empty() {
            self.bit_explicit.push(0);
            self.bit_default.push(0);
        } else {
            self.bit_explicit[0] = 0;
            self.bit_default[0] = 0;
        }
        self.total_explicit = 0;
        self.total_default = 0;
        self.measured_count = 0;
    }

    #[inline(always)]
    fn uses_default(&self, index: usize, stored: Px16) -> bool {
        stored.0 == 0 && !get_bit(&self.measured_bits, index)
    }

    #[inline]
    fn prefix_raw(&self, count: usize) -> (u64, u32) {
        let mut i = count;
        let mut sum_explicit = 0u64;
        let mut sum_default = 0u32;
        while i > 0 {
            sum_explicit += self.bit_explicit[i];
            sum_default += self.bit_default[i];
            i &= i - 1;
        }
        (sum_explicit, sum_default)
    }

    #[inline]
    fn bit_add(&mut self, index: usize, explicit_delta: i64, default_delta: i32) {
        let len = self.sizes.len();
        let mut i = index + 1;
        while i <= len {
            self.bit_explicit[i] = self.bit_explicit[i].wrapping_add_signed(explicit_delta);
            self.bit_default[i] = self.bit_default[i].wrapping_add_signed(default_delta);
            i += lowbit(i);
        }
        self.total_explicit = self.total_explicit.wrapping_add_signed(explicit_delta);
        self.total_default = self.total_default.wrapping_add_signed(default_delta);
    }

    /// Rebuilds the BIT arrays in strict O(N) time from `sizes` and `measured_bits`.
    fn rebuild_bit(&mut self) {
        let len = self.sizes.len();
        self.bit_explicit.clear();
        self.bit_explicit.resize(len + 1, 0);
        self.bit_default.clear();
        self.bit_default.resize(len + 1, 0);

        let mut total_exp = 0u64;
        let mut total_def = 0u32;
        for idx in 0..len {
            let stored = self.sizes[idx];
            let measured = get_bit(&self.measured_bits, idx);
            let i = idx + 1;
            if !measured && stored.0 == 0 {
                self.bit_default[i] = 1;
                total_def += 1;
            } else {
                let val = u64::from(stored.0);
                self.bit_explicit[i] = val;
                total_exp += val;
            }
        }
        for i in 1..=len {
            let parent = i + lowbit(i);
            if parent <= len {
                self.bit_explicit[parent] += self.bit_explicit[i];
                self.bit_default[parent] += self.bit_default[i];
            }
        }
        self.total_explicit = total_exp;
        self.total_default = total_def;
    }
}

#[inline(always)]
const fn lowbit(i: usize) -> usize {
    i.isolate_lowest_one()
}

#[inline(always)]
const fn highest_power_of_two(n: usize) -> usize {
    if n == 0 {
        0
    } else {
        1usize << (usize::BITS - 1 - n.leading_zeros())
    }
}

#[inline(always)]
pub(crate) const fn words_for_bits(len: usize) -> usize {
    len.div_ceil(64)
}

#[inline(always)]
pub(crate) fn get_bit(bits: &[u64], index: usize) -> bool {
    let word = index >> 6;
    let bit = index & 63;
    word < bits.len() && ((bits[word] >> bit) & 1) != 0
}

#[inline(always)]
pub(crate) fn set_bit(bits: &mut [u64], index: usize, value: bool) {
    let word = index >> 6;
    let bit = index & 63;
    if word < bits.len() {
        if value {
            bits[word] |= 1u64 << bit;
        } else {
            bits[word] &= !(1u64 << bit);
        }
    }
}

pub(crate) fn bitset_count_range(bits: &[u64], start: usize, end: usize) -> usize {
    if start >= end || bits.is_empty() {
        return 0;
    }
    let start_word = start >> 6;
    let end_word = (end - 1) >> 6;
    let start_mask = !0u64 << (start & 63);
    let end_bit = end & 63;
    let end_mask = if end_bit == 0 {
        !0u64
    } else {
        (1u64 << end_bit) - 1
    };

    if start_word == end_word {
        return (bits[start_word] & start_mask & end_mask).count_ones() as usize;
    }
    let mut count = (bits[start_word] & start_mask).count_ones() as usize;
    for &w in &bits[(start_word + 1)..end_word] {
        count += w.count_ones() as usize;
    }
    count += (bits[end_word] & end_mask).count_ones() as usize;
    count
}

pub(crate) fn bitset_truncate(bits: &mut Vec<u64>, new_len: usize) {
    let words = words_for_bits(new_len);
    bits.truncate(words);
    let rem = new_len & 63;
    if rem != 0
        && let Some(last) = bits.last_mut()
    {
        *last &= (1u64 << rem) - 1;
    }
}

pub(crate) fn bitset_insert_zeros(
    bits: &mut Vec<u64>,
    old_len: usize,
    index: usize,
    count: usize,
) {
    if count == 0 {
        return;
    }
    let new_len = old_len + count;
    bits.resize(words_for_bits(new_len), 0);
    // Copy suffix `index..old_len` to `index + count..new_len` from high to low.
    let mut src = old_len;
    while src > index {
        src -= 1;
        let bit = get_bit(bits, src);
        set_bit(bits, src + count, bit);
    }
    // Zero the inserted gap `index..index + count`.
    for i in index..(index + count) {
        set_bit(bits, i, false);
    }
}

pub(crate) fn bitset_remove(bits: &mut Vec<u64>, old_len: usize, index: usize, count: usize) {
    if count == 0 || index >= old_len {
        return;
    }
    let actual = count.min(old_len - index);
    let new_len = old_len - actual;
    for dst in index..new_len {
        let bit = get_bit(bits, dst + actual);
        set_bit(bits, dst, bit);
    }
    bitset_truncate(bits, new_len);
}
