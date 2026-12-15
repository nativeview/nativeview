//! Single-ended dual-accumulator Fenwick tree half used by [`super::FenwickSizeTree`].
//!
//! Stores `(explicit_sum: u64, default_count: u32)` per 1-indexed BIT node alongside a compact
//! `Vec<u64>` measured bitset. When empty, holds zero heap allocations until the first element is
//! added.

use crate::px::Px16;

use super::bitset::{
    bitset_count_range, bitset_insert_zeros, bitset_remove, bitset_truncate, get_bit, set_bit,
    words_for_bits,
};

#[derive(Clone, Debug, Default)]
pub(super) struct FenwickHalf {
    sizes: Vec<Px16>,
    measured_bits: Vec<u64>,
    bit_explicit: Vec<u64>,
    bit_default: Vec<u32>,
    pub(super) total_explicit: u64,
    pub(super) total_default: u32,
    pub(super) measured_count: usize,
}

impl FenwickHalf {
    pub(super) fn new_empty() -> Self {
        Self::default()
    }

    pub(super) fn reset(&mut self, len: usize) {
        self.sizes.clear();
        self.sizes.resize(len, Px16::ZERO);

        let words = words_for_bits(len);
        self.measured_bits.clear();
        self.measured_bits.resize(words, 0);

        self.bit_explicit.clear();
        self.bit_default.clear();
        if len > 0 {
            self.bit_explicit.resize(len + 1, 0);
            self.bit_default.resize(len + 1, 0);
            for (i, slot) in self.bit_default.iter_mut().enumerate().skip(1) {
                *slot = lowbit(i) as u32;
            }
        }

        self.total_explicit = 0;
        self.total_default = len as u32;
        self.measured_count = 0;
    }

    #[inline(always)]
    pub(super) fn len(&self) -> usize {
        self.sizes.len()
    }

    #[inline(always)]
    pub(super) fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    #[inline(always)]
    pub(super) fn is_measured(&self, index: usize) -> bool {
        index < self.sizes.len() && get_bit(&self.measured_bits, index)
    }

    #[inline(always)]
    pub(super) fn size_of(&self, index: usize, default_estimate: Px16) -> Px16 {
        let Some(&stored) = self.sizes.get(index) else {
            return Px16::ZERO;
        };
        if self.uses_default(index, stored) {
            default_estimate
        } else {
            stored
        }
    }

    #[inline(always)]
    pub(super) fn item_contrib(&self, index: usize) -> (u64, u64) {
        let stored = self.sizes[index];
        if self.uses_default(index, stored) {
            (0, 1)
        } else {
            (u64::from(stored.0), 0)
        }
    }

    #[inline]
    pub(super) fn prefix_raw(&self, count: usize) -> (u64, u32) {
        let mut i = count.min(self.sizes.len());
        let mut sum_explicit = 0u64;
        let mut sum_default = 0u32;
        while i > 0 {
            sum_explicit += self.bit_explicit[i];
            sum_default += self.bit_default[i];
            i &= i - 1;
        }
        (sum_explicit, sum_default)
    }

    /// Binary lifting for the largest `idx` in `0..len` such that
    /// `prefix(idx) + idx * gap <= target`, returning `(idx, prefix(idx) + idx * gap)`.
    ///
    /// Does NOT short-circuit `target == 0` so leading zero-extent items with `gap == 0` are
    /// traversed identically to a contiguous single BIT.
    pub(super) fn lower_bound_le(&self, target: u64, est: u64, gap: u64) -> (usize, u64) {
        let len = self.sizes.len();
        if len == 0 {
            return (0, 0);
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
                if cand_sum <= target {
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
        (idx, base_offset)
    }

    /// Binary lifting for the largest `r0` in `0..len` such that
    /// `prefix(r0) + r0 * gap < target`, returning `(r0, prefix_explicit(r0), prefix_default(r0))`.
    pub(super) fn lower_bound_lt(&self, target: u64, est: u64, gap: u64) -> (usize, u64, u64) {
        let len = self.sizes.len();
        if len == 0 {
            return (0, 0, 0);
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
                if cand_sum < target {
                    idx = next;
                    acc_explicit = cand_explicit;
                    acc_default = cand_default;
                }
            }
            step >>= 1;
        }
        (idx, acc_explicit, acc_default)
    }

    pub(super) fn set_measured(&mut self, index: usize, size: Px16) -> Option<Px16> {
        if index >= self.sizes.len() {
            return None;
        }
        let prev_stored = self.sizes[index];
        let was_measured = get_bit(&self.measured_bits, index);
        let was_default = !was_measured && prev_stored.0 == 0;

        let old_explicit = if was_default {
            0u64
        } else {
            u64::from(prev_stored.0)
        };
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

    pub(super) fn set_estimated(&mut self, index: usize, size: Px16) -> bool {
        if index >= self.sizes.len() || get_bit(&self.measured_bits, index) {
            return false;
        }
        let prev_stored = self.sizes[index];
        if prev_stored == size {
            return true;
        }
        let was_default = prev_stored.0 == 0;
        let now_default = size.0 == 0;

        let old_explicit = if was_default {
            0u64
        } else {
            u64::from(prev_stored.0)
        };
        let new_explicit = if now_default {
            0u64
        } else {
            u64::from(size.0)
        };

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

    pub(super) fn clear_measured(&mut self, index: usize) -> bool {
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

    /// Amortized O(1) per appended default-estimated element.
    pub(super) fn append(&mut self, count: usize) {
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

        if self.bit_explicit.is_empty() {
            self.bit_explicit.reserve(new_len + 1);
            self.bit_default.reserve(new_len + 1);
            self.bit_explicit.push(0);
            self.bit_default.push(0);
        } else {
            self.bit_explicit.reserve(count);
            self.bit_default.reserve(count);
        }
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

    pub(super) fn insert_at(&mut self, index: usize, count: usize) {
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

    pub(super) fn remove_at(&mut self, index: usize, count: usize) {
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

    pub(super) fn truncate(&mut self, new_len: usize) {
        let old_len = self.sizes.len();
        if new_len >= old_len {
            return;
        }
        if new_len == 0 {
            self.clear();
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

    pub(super) fn clear(&mut self) {
        self.sizes.clear();
        self.measured_bits.clear();
        if !self.bit_explicit.is_empty() {
            self.bit_explicit.truncate(1);
            self.bit_explicit[0] = 0;
        }
        if !self.bit_default.is_empty() {
            self.bit_default.truncate(1);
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

    fn rebuild_bit(&mut self) {
        let len = self.sizes.len();
        self.bit_explicit.clear();
        self.bit_default.clear();
        if len == 0 {
            self.total_explicit = 0;
            self.total_default = 0;
            return;
        }
        self.bit_explicit.resize(len + 1, 0);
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
