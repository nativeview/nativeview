//! Compact 1-bit-per-item bitset helpers and double-ended [`SplitBitset`] with amortized O(1)
//! prepend and append.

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

/// Inserts `count` zero bits at `index` in a packed bitset of `old_len` bits using word-level
/// shifts.
pub(crate) fn bitset_insert_zeros(
    bits: &mut Vec<u64>,
    old_len: usize,
    index: usize,
    count: usize,
) {
    if count == 0 {
        return;
    }
    let pos = index.min(old_len);
    let new_len = old_len + count;
    let new_words = words_for_bits(new_len);
    bits.resize(new_words, 0);
    if pos == old_len {
        return;
    }

    let word_shift = count >> 6;
    let bit_shift = count & 63;
    let start_word = pos >> 6;
    let start_bit = pos & 63;
    let prefix_mask = if start_bit == 0 {
        0u64
    } else {
        (1u64 << start_bit) - 1
    };
    let saved_prefix = bits[start_word] & prefix_mask;
    // Temporarily clear the untouched low bits of `start_word` so the shift only moves `pos..`.
    bits[start_word] &= !prefix_mask;

    let last_src_word = (old_len - 1) >> 6;
    if bit_shift == 0 {
        for w in (start_word..=last_src_word).rev() {
            bits[w + word_shift] = bits[w];
            if w < start_word + word_shift {
                bits[w] = 0;
            }
        }
        for slot in &mut bits[start_word..(start_word + word_shift).min(new_words)] {
            *slot = 0;
        }
    } else {
        let inv = 64 - bit_shift;
        for w in (start_word..=last_src_word).rev() {
            let val = bits[w];
            bits[w] = 0;
            let dst = w + word_shift;
            if dst + 1 < new_words {
                bits[dst + 1] |= val >> inv;
            }
            bits[dst] |= val << bit_shift;
        }
    }

    // Restore untouched low prefix bits in `start_word` and mask off any trailing bits past `new_len`.
    bits[start_word] |= saved_prefix;
    bitset_truncate(bits, new_len);
}

/// Removes `count` bits starting at `index` from a packed bitset of `old_len` bits using
/// word-level shifts.
pub(crate) fn bitset_remove(bits: &mut Vec<u64>, old_len: usize, index: usize, count: usize) {
    if count == 0 || index >= old_len {
        return;
    }
    let actual = count.min(old_len - index);
    let new_len = old_len - actual;
    if index + actual == old_len {
        bitset_truncate(bits, new_len);
        return;
    }

    let word_shift = actual >> 6;
    let bit_shift = actual & 63;
    let dst_start_word = index >> 6;
    let dst_start_bit = index & 63;
    let prefix_mask = if dst_start_bit == 0 {
        0u64
    } else {
        (1u64 << dst_start_bit) - 1
    };
    let saved_prefix = bits[dst_start_word] & prefix_mask;
    let old_words = words_for_bits(old_len);
    let new_words = words_for_bits(new_len);

    if bit_shift == 0 {
        for dst in dst_start_word..new_words {
            let src = dst + word_shift;
            let moved = if src < old_words { bits[src] } else { 0 };
            if dst == dst_start_word {
                bits[dst] = saved_prefix | (moved & !prefix_mask);
            } else {
                bits[dst] = moved;
            }
        }
    } else {
        let inv = 64 - bit_shift;
        for dst in dst_start_word..new_words {
            let src = dst + word_shift;
            let lo = if src < old_words {
                bits[src] >> bit_shift
            } else {
                0
            };
            let hi = if src + 1 < old_words {
                bits[src + 1] << inv
            } else {
                0
            };
            let moved = lo | hi;
            if dst == dst_start_word {
                bits[dst] = saved_prefix | (moved & !prefix_mask);
            } else {
                bits[dst] = moved;
            }
        }
    }

    bitset_truncate(bits, new_len);
}

/// Double-ended packed bitset storing prepended prefix bits in reversed `front` storage and
/// normal suffix bits in `back`, giving amortized **O(1)** `prepend` and `append` with zero-alloc
/// `get` and `set`.
#[derive(Clone, Debug, Default)]
pub(crate) struct SplitBitset {
    front: Vec<u64>,
    front_len: usize,
    back: Vec<u64>,
    back_len: usize,
}

impl SplitBitset {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            front: Vec::new(),
            front_len: 0,
            back: vec![0u64; words_for_bits(len)],
            back_len: len,
        }
    }

    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        self.front_len + self.back_len
    }

    pub(crate) fn reset(&mut self, len: usize) {
        self.front.clear();
        self.front_len = 0;
        self.back.clear();
        self.back.resize(words_for_bits(len), 0);
        self.back_len = len;
    }

    pub(crate) fn clear(&mut self) {
        self.front.clear();
        self.front_len = 0;
        self.back.clear();
        self.back_len = 0;
    }

    #[inline(always)]
    pub(crate) fn get(&self, index: usize) -> bool {
        if index < self.front_len {
            get_bit(&self.front, self.front_len - 1 - index)
        } else {
            let back_idx = index - self.front_len;
            back_idx < self.back_len && get_bit(&self.back, back_idx)
        }
    }

    #[inline(always)]
    pub(crate) fn set(&mut self, index: usize, value: bool) {
        if index < self.front_len {
            set_bit(&mut self.front, self.front_len - 1 - index, value);
        } else {
            let back_idx = index - self.front_len;
            if back_idx < self.back_len {
                set_bit(&mut self.back, back_idx, value);
            }
        }
    }

    #[inline]
    pub(crate) fn append(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        self.back_len += count;
        self.back.resize(words_for_bits(self.back_len), 0);
    }

    #[inline]
    pub(crate) fn prepend(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        self.front_len += count;
        self.front.resize(words_for_bits(self.front_len), 0);
    }

    pub(crate) fn insert_at(&mut self, index: usize, count: usize) {
        if count == 0 {
            return;
        }
        let pos = index.min(self.len());
        if pos == 0 {
            self.prepend(count);
            return;
        }
        if pos == self.len() {
            self.append(count);
            return;
        }
        if pos < self.front_len {
            let rev_pos = self.front_len - pos;
            bitset_insert_zeros(&mut self.front, self.front_len, rev_pos, count);
            self.front_len += count;
        } else if pos == self.front_len && self.front_len <= self.back_len {
            bitset_insert_zeros(&mut self.front, self.front_len, 0, count);
            self.front_len += count;
        } else {
            let back_pos = pos - self.front_len;
            bitset_insert_zeros(&mut self.back, self.back_len, back_pos, count);
            self.back_len += count;
        }
    }

    pub(crate) fn remove_at(&mut self, index: usize, count: usize) {
        let total = self.len();
        if count == 0 || index >= total {
            return;
        }
        let actual = count.min(total - index);
        let f = self.front_len;
        if index + actual <= f {
            let rev_start = f - index - actual;
            if rev_start + actual == f {
                self.front_len -= actual;
                bitset_truncate(&mut self.front, self.front_len);
            } else {
                bitset_remove(&mut self.front, f, rev_start, actual);
                self.front_len -= actual;
            }
        } else if index >= f {
            let back_idx = index - f;
            bitset_remove(&mut self.back, self.back_len, back_idx, actual);
            self.back_len -= actual;
        } else {
            let front_del = f - index;
            let back_del = actual - front_del;
            if index == 0 {
                self.front.clear();
                self.front_len = 0;
            } else {
                bitset_remove(&mut self.front, f, 0, front_del);
                self.front_len -= front_del;
            }
            if back_del == self.back_len {
                self.back.clear();
                self.back_len = 0;
            } else {
                bitset_remove(&mut self.back, self.back_len, 0, back_del);
                self.back_len -= back_del;
            }
        }
    }

    pub(crate) fn truncate(&mut self, new_len: usize) {
        if new_len >= self.len() {
            return;
        }
        if new_len >= self.front_len {
            self.back_len = new_len - self.front_len;
            bitset_truncate(&mut self.back, self.back_len);
        } else {
            self.back.clear();
            self.back_len = 0;
            let drop_from_front = self.front_len - new_len;
            bitset_remove(&mut self.front, self.front_len, 0, drop_from_front);
            self.front_len = new_len;
        }
    }
}
