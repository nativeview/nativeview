//! Shared flat-list encoding, validation, reading, and child-resource traversal helpers for
//! [`crate::FlatResource`] implementations.
//!
//! Factors out two recurring flat-word container layouts across `nativeview-store` and
//! `nativeview-tables`:
//! - [`FlatStrideList`]: fixed-stride `[count: u32, (item_words[STRIDE])*]` lists (e.g.
//!   `BoxShadows`, `FontSettings`).
//! - [`FlatRuleList`]: count-prefixed variable-length rule lists `[count: u32, (predicate...,
//!   patch_len: u32, row_patch_words...)*]` (e.g. `ResponsiveRules`, `StateRules`,
//!   `ContainerRules`, and Style IR v2 `StyleRules`).

use crate::id::ResourceId;
use crate::resource::FlatResource;
use crate::row::patch::{RowPatch, RowPatchView};

/// Helpers for fixed-stride count-prefixed flat lists: `[count: u32, (words[STRIDE])*]`.
pub struct FlatStrideList<const STRIDE: usize>;

impl<const STRIDE: usize> FlatStrideList<STRIDE> {
    /// Returns the bounded item count from a validated (or defensive) `[count, items...]` slice.
    #[inline(always)]
    pub const fn len(words: &[u32]) -> usize {
        if words.is_empty() || STRIDE == 0 {
            return 0;
        }
        let max_fit = (words.len() - 1) / STRIDE;
        let count = words[0] as usize;
        if count < max_fit { count } else { max_fit }
    }

    /// Returns the `STRIDE`-word slice for element `index`, or `None` if out of bounds.
    #[inline(always)]
    pub fn get(words: &[u32], index: usize) -> Option<&[u32; STRIDE]> {
        if index >= Self::len(words) {
            return None;
        }
        let start = 1 + index * STRIDE;
        words.get(start..start + STRIDE)?.try_into().ok()
    }

    /// Encodes `items` as `[count: u32, (encode(item))*]`, pre-validating every item before
    /// reserving or writing into `out` (zero reserve on invalid input) and rolling back on failure.
    ///
    /// `encode` is invoked twice per item (once to pre-validate before reserving, once to write)
    /// and must be pure/deterministic. Returns `false` when `STRIDE == 0` or `items.len() > max_items`.
    #[inline]
    pub fn write<T>(
        out: &mut Vec<u32>,
        items: &[T],
        max_items: usize,
        mut encode: impl FnMut(&T) -> Option<[u32; STRIDE]>,
    ) -> bool {
        if STRIDE == 0 || items.len() > max_items {
            return false;
        }
        let Ok(count_u32) = u32::try_from(items.len()) else {
            return false;
        };
        let Some(total) = items.len().checked_mul(STRIDE).and_then(|n| n.checked_add(1)) else {
            return false;
        };
        // Pre-validate every item before reserving/writing `out` so rejected inputs never allocate.
        for item in items {
            if encode(item).is_none() {
                return false;
            }
        }
        let start = out.len();
        out.reserve(total);
        out.push(count_u32);
        for item in items {
            let Some(chunk) = encode(item) else {
                out.truncate(start);
                return false;
            };
            out.extend_from_slice(&chunk);
        }
        true
    }

    /// Validates `[count: u32, (words[STRIDE])*]`: checks `STRIDE > 0`, `count <= max_items`,
    /// exact word length with checked arithmetic, and runs `item_ok` on every `STRIDE`-word chunk.
    #[inline]
    pub fn validate(
        words: &[u32],
        max_items: usize,
        mut item_ok: impl FnMut(&[u32; STRIDE]) -> bool,
    ) -> bool {
        if STRIDE == 0 {
            return false;
        }
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > max_items {
            return false;
        }
        let Some(expected) = count.checked_mul(STRIDE).and_then(|n| n.checked_add(1)) else {
            return false;
        };
        if words.len() != expected {
            return false;
        }
        let (chunks, rem) = words[1..].as_chunks::<STRIDE>();
        rem.is_empty() && chunks.iter().all(&mut item_ok)
    }
}

/// Helpers for count-prefixed variable-length rule lists embedding length-prefixed [`RowPatch`]
/// payloads (`[count: u32, (rule_predicate..., patch_len: u32, row_patch_words...)*]`).
pub struct FlatRuleList;

impl FlatRuleList {
    /// Returns the leading `count: u32` from `words` (`0` if empty).
    #[inline(always)]
    pub const fn len(words: &[u32]) -> usize {
        if words.is_empty() { 0 } else { words[0] as usize }
    }

    /// Encodes a count-prefixed rule list `[count: u32, (rule)*]`, pre-validating every item via
    /// `pre_check` before pushing/reserving into `out` (zero reserve on rejected input) and
    /// rolling back `out` if `write_rule` returns `false`.
    #[inline]
    pub fn write<T>(
        out: &mut Vec<u32>,
        items: &[T],
        max_items: usize,
        mut pre_check: impl FnMut(&T) -> bool,
        mut write_rule: impl FnMut(&T, &mut Vec<u32>) -> bool,
    ) -> bool {
        if items.len() > max_items {
            return false;
        }
        let Ok(count_u32) = u32::try_from(items.len()) else {
            return false;
        };
        if !items.iter().all(&mut pre_check) {
            return false;
        }
        let start = out.len();
        out.push(count_u32);
        for item in items {
            if !write_rule(item, out) {
                out.truncate(start);
                return false;
            }
        }
        true
    }

    /// Appends `[patch_len: u32, patch_words...]` to `out`, verifying `check` on the encoded
    /// [`RowPatchView`] and rolling back `out` on failure.
    #[inline]
    pub fn write_patch(
        out: &mut Vec<u32>,
        patch: &RowPatch,
        check: impl FnOnce(RowPatchView<'_>) -> bool,
    ) -> bool {
        let len_idx = out.len();
        out.push(0);
        let patch_start = out.len();
        if !patch.write_words(out) {
            out.truncate(len_idx);
            return false;
        }
        let patch_words = &out[patch_start..];
        let Ok(plen_u32) = u32::try_from(patch_words.len()) else {
            out.truncate(len_idx);
            return false;
        };
        if !check(RowPatchView::from_validated_words(patch_words)) {
            out.truncate(len_idx);
            return false;
        }
        out[len_idx] = plen_u32;
        true
    }

    /// Validates a count-prefixed rule list `[count: u32, (rule)*]`, enforcing `count <= max_items`,
    /// running `validate_rule(words, &mut pos)` for each entry, and requiring exact consumption
    /// (`pos == words.len()`).
    #[inline]
    pub fn validate(
        words: &[u32],
        max_items: usize,
        mut validate_rule: impl FnMut(&[u32], &mut usize) -> bool,
    ) -> bool {
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > max_items {
            return false;
        }
        let mut pos = 1usize;
        for _ in 0..count {
            if !validate_rule(words, &mut pos) {
                return false;
            }
        }
        pos == words.len()
    }

    /// Validates `[patch_len: u32, patch_words...]` at `words[*pos..]`, runs [`RowPatch::validate`],
    /// advances `*pos` past the patch, and returns the validated [`RowPatchView`].
    #[inline]
    pub fn validate_patch<'a>(words: &'a [u32], pos: &mut usize) -> Option<RowPatchView<'a>> {
        let plen = *words.get(*pos)? as usize;
        let start = pos.checked_add(1)?;
        let end = start.checked_add(plen)?;
        let patch_words = words.get(start..end)?;
        if !RowPatch::validate(patch_words) {
            return None;
        }
        *pos = end;
        Some(RowPatchView::from_validated_words(patch_words))
    }

    /// Reads an ingress-validated `[patch_len: u32, patch_words...]` at `words[*pos..]` without
    /// re-running [`RowPatch::validate`], advancing `*pos` past the patch.
    #[inline]
    pub fn read_patch<'a>(words: &'a [u32], pos: &mut usize) -> Option<RowPatchView<'a>> {
        let plen = *words.get(*pos)? as usize;
        let start = pos.checked_add(1)?;
        let end = start.checked_add(plen)?;
        let patch_words = words.get(start..end)?;
        *pos = end;
        Some(RowPatchView::from_validated_words(patch_words))
    }

    /// Visits every non-none child [`ResourceId`] across all rule [`RowPatchView`]s yielded by
    /// `patches`.
    #[inline]
    pub fn visit_child_resources<'a>(
        patches: impl Iterator<Item = RowPatchView<'a>>,
        visit: &mut dyn FnMut(ResourceId),
    ) {
        for patch in patches {
            patch.visit_resources(visit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_stride_list_round_trip_and_bounds() {
        let items = [(1u32, 2u32), (3, 4), (5, 6)];
        let mut buf = Vec::new();
        assert!(FlatStrideList::<2>::write(&mut buf, &items, 8, |&(a, b)| Some([a, b])));
        assert_eq!(FlatStrideList::<2>::len(&buf), 3);
        assert_eq!(FlatStrideList::<2>::get(&buf, 0), Some(&[1, 2]));
        assert_eq!(FlatStrideList::<2>::get(&buf, 2), Some(&[5, 6]));
        assert_eq!(FlatStrideList::<2>::get(&buf, 3), None);
        assert!(FlatStrideList::<2>::validate(&buf, 8, |w| w[0] < w[1]));
        assert!(!FlatStrideList::<2>::validate(&buf, 2, |_| true));
        assert!(!FlatStrideList::<2>::validate(&[1, 10], 8, |_| true));
        // STRIDE == 0 must return false without panicking in `as_chunks::<0>()`.
        assert!(!FlatStrideList::<0>::validate(&[0], 8, |_| true));
        let mut z_out = Vec::new();
        assert!(!FlatStrideList::<0>::write(&mut z_out, &[()], 8, |_| Some([])));
        assert_eq!(z_out.capacity(), 0);

        // Zero-reserve on invalid input and rollback on non-empty buffer.
        let mut empty_out = Vec::new();
        assert!(!FlatStrideList::<2>::write(&mut empty_out, &items, 8, |&(a, b)| {
            (a != 3).then_some([a, b])
        }));
        assert_eq!(empty_out.capacity(), 0);
        let mut rollback = vec![99u32];
        assert!(!FlatStrideList::<2>::write(&mut rollback, &items, 8, |&(a, b)| {
            (a != 3).then_some([a, b])
        }));
        assert_eq!(rollback, vec![99u32]);
    }

    #[test]
    fn flat_rule_list_round_trip_and_rollback() {
        let p1 = RowPatch::new();
        let mut buf = Vec::new();
        assert!(FlatRuleList::write(
            &mut buf,
            &[7u32, 8u32],
            4,
            |&tag| tag >= 7,
            |&tag, out| {
                out.push(tag);
                FlatRuleList::write_patch(out, &p1, |_| true)
            },
        ));
        assert_eq!(FlatRuleList::len(&buf), 2);
        assert!(FlatRuleList::validate(&buf, 4, |words, pos| {
            let Some(&tag) = words.get(*pos) else { return false };
            *pos += 1;
            tag >= 7 && FlatRuleList::validate_patch(words, pos).is_some()
        }));

        // Zero-reserve when pre_check rejects an element.
        let mut empty_out = Vec::new();
        assert!(!FlatRuleList::write(
            &mut empty_out,
            &[1u32, 2u32],
            4,
            |&tag| tag == 1,
            |&tag, out| {
                out.push(tag);
                FlatRuleList::write_patch(out, &p1, |_| true)
            },
        ));
        assert_eq!(empty_out.capacity(), 0);

        // Rollback when write_rule rejects.
        let mut rollback = vec![42u32];
        assert!(!FlatRuleList::write(
            &mut rollback,
            &[1u32, 2u32],
            4,
            |_| true,
            |&tag, out| {
                out.push(tag);
                FlatRuleList::write_patch(out, &p1, |_| tag == 1)
            },
        ));
        assert_eq!(rollback, vec![42u32]);
    }
}
