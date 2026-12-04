//! In-place `String` (`SpanPool<u8>`) and `Vec<T>` (`SpanPool<u32>`) slab mutators.

use nativeview_store::Span;

use super::flat_state::{FlatState, FlatStateOwned};
use super::StateSlab;

impl StateSlab {
    /// Zero-alloc in-place `&str` replacement for `Signal<String>`.
    #[inline]
    pub(crate) fn set_str_in_place(&mut self, slot_idx: u32, text: &str) -> bool {
        let i = slot_idx as usize;
        let old_span = self.meta[i].byte_span;
        if self.bytes.get(old_span) == text.as_bytes() {
            return false;
        }
        let new_span = self.bytes.replace(old_span, text.as_bytes());
        self.meta[i].byte_span = new_span;
        self.headers[i].offset = new_span.off();
        self.headers[i].len = new_span.len();
        true
    }

    /// Appends `suffix` to a `Signal<String>` in `SpanPool<u8>`.
    pub(crate) fn push_str_in_place(&mut self, slot_idx: u32, suffix: &str) -> bool {
        if suffix.is_empty() {
            return false;
        }
        let i = slot_idx as usize;
        let old_span = self.meta[i].byte_span;
        self.scratch_bytes.clear();
        self.scratch_bytes.extend_from_slice(self.bytes.get(old_span));
        self.scratch_bytes.extend_from_slice(suffix.as_bytes());
        self.write_slot_raw_bytes(slot_idx)
    }

    /// Clears a `Signal<String>` in place.
    #[inline]
    pub(crate) fn clear_str_in_place(&mut self, slot_idx: u32) -> bool {
        let i = slot_idx as usize;
        let old_span = self.meta[i].byte_span;
        if old_span.is_empty() {
            return false;
        }
        self.bytes.free(old_span);
        self.meta[i].byte_span = Span::EMPTY;
        self.headers[i].offset = 0;
        self.headers[i].len = 0;
        true
    }

    /// Pushes one element onto a `Signal<Vec<T>>` directly in `SpanPool<u32>`.
    pub(crate) fn vec_push<T: FlatState>(&mut self, slot_idx: u32, item: &T) -> bool {
        let i = slot_idx as usize;
        let cur = self.words.get(self.meta[i].word_span);
        self.scratch_words.clear();
        if let Some(w) = T::FIXED_WORDS {
            let count = cur.first().copied().unwrap_or(0);
            self.scratch_words
                .push(count.checked_add(1).expect("FlatVec len overflow"));
            if cur.len() > 1 {
                self.scratch_words.extend_from_slice(&cur[1..]);
            }
            let before = self.scratch_words.len();
            item.encode_words(&mut self.scratch_words);
            debug_assert_eq!(self.scratch_words.len() - before, w);
        } else {
            let old_count = cur.first().copied().unwrap_or(0) as usize;
            let new_count = old_count + 1;
            let old_hdr_end = 1 + old_count * 2;
            let new_hdr_end = 1 + new_count * 2;
            let shift = (new_hdr_end - old_hdr_end) as u32;
            self.scratch_words
                .push(u32::try_from(new_count).expect("FlatVec len overflow"));
            for idx in 0..old_count {
                self.scratch_words.push(cur[1 + idx * 2] + shift);
                self.scratch_words.push(cur[1 + idx * 2 + 1]);
            }
            let new_dir_pos = self.scratch_words.len();
            self.scratch_words.push(0);
            self.scratch_words.push(0);
            if cur.len() > old_hdr_end {
                self.scratch_words.extend_from_slice(&cur[old_hdr_end..]);
            }
            let elem_off = self.scratch_words.len();
            item.encode_words(&mut self.scratch_words);
            let elem_len = self.scratch_words.len() - elem_off;
            self.scratch_words[new_dir_pos] = elem_off as u32;
            self.scratch_words[new_dir_pos + 1] = elem_len as u32;
        }
        self.write_slot_raw_words(slot_idx)
    }

    /// Pops the last element from a `Signal<Vec<T>>`, returning `Some(T)` when `T: FlatStateOwned`.
    pub(crate) fn vec_pop<T: FlatStateOwned>(&mut self, slot_idx: u32) -> Option<T> {
        let i = slot_idx as usize;
        let cur = self.words.get(self.meta[i].word_span);
        let old_count = cur.first().copied().unwrap_or(0) as usize;
        if old_count == 0 {
            return None;
        }
        let new_count = old_count - 1;
        let popped = if let Some(w) = T::FIXED_WORDS {
            let start = 1 + new_count * w;
            let (val, _) = T::decode_words(&cur[start..start + w])?;
            self.scratch_words.clear();
            self.scratch_words.push(new_count as u32);
            self.scratch_words.extend_from_slice(&cur[1..start]);
            val
        } else {
            let dir_idx = 1 + new_count * 2;
            let off = cur[dir_idx] as usize;
            let len = cur[dir_idx + 1] as usize;
            let (val, _) = T::decode_words(&cur[off..off + len])?;
            self.scratch_words.clear();
            self.scratch_words.push(new_count as u32);
            let new_dir_start = self.scratch_words.len();
            self.scratch_words.resize(new_dir_start + new_count * 2, 0);
            for k in 0..new_count {
                let ko = cur[1 + k * 2] as usize;
                let kl = cur[1 + k * 2 + 1] as usize;
                let dst_off = self.scratch_words.len() as u32;
                self.scratch_words.extend_from_slice(&cur[ko..ko + kl]);
                self.scratch_words[new_dir_start + k * 2] = dst_off;
                self.scratch_words[new_dir_start + k * 2 + 1] = kl as u32;
            }
            val
        };
        let _ = self.write_slot_raw_words(slot_idx);
        Some(popped)
    }

    /// Replaces element at `index` inside a `Signal<Vec<T>>`. Returns `true` iff modified.
    pub(crate) fn vec_set_at<T: FlatState>(
        &mut self,
        slot_idx: u32,
        index: usize,
        item: &T,
    ) -> bool {
        let i = slot_idx as usize;
        let cur = self.words.get(self.meta[i].word_span);
        let count = cur.first().copied().unwrap_or(0) as usize;
        if index >= count {
            return false;
        }
        self.scratch_words.clear();
        if let Some(w) = T::FIXED_WORDS {
            if w == 0 {
                return false;
            }
            let start = 1 + index * w;
            self.scratch_words.extend_from_slice(cur);
            let cur_len = self.scratch_words.len();
            item.encode_words(&mut self.scratch_words);
            debug_assert_eq!(self.scratch_words.len() - cur_len, w);
            if self.scratch_words[start..start + w] == self.scratch_words[cur_len..cur_len + w] {
                return false;
            }
            self.scratch_words
                .copy_within(cur_len..cur_len + w, start);
            self.scratch_words.truncate(cur_len);
        } else {
            self.scratch_words.push(count as u32);
            let dir_start = self.scratch_words.len();
            self.scratch_words.resize(dir_start + count * 2, 0);
            for k in 0..count {
                let dst_off = self.scratch_words.len();
                if k == index {
                    item.encode_words(&mut self.scratch_words);
                } else {
                    let ko = cur[1 + k * 2] as usize;
                    let kl = cur[1 + k * 2 + 1] as usize;
                    self.scratch_words.extend_from_slice(&cur[ko..ko + kl]);
                }
                let dst_len = self.scratch_words.len() - dst_off;
                self.scratch_words[dir_start + k * 2] = dst_off as u32;
                self.scratch_words[dir_start + k * 2 + 1] = dst_len as u32;
            }
        }
        self.write_slot_raw_words(slot_idx)
    }

    /// Clears a `Signal<Vec<T>>` to empty (`len == 0`).
    pub(crate) fn vec_clear(&mut self, slot_idx: u32) -> bool {
        let i = slot_idx as usize;
        let cur = self.words.get(self.meta[i].word_span);
        if cur.first().copied().unwrap_or(0) == 0 {
            return false;
        }
        self.scratch_words.clear();
        self.scratch_words.push(0);
        self.write_slot_raw_words(slot_idx)
    }
}
