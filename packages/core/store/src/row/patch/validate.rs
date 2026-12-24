//! Compile-time (`const fn`) validation and [`FlatResource`] serialization for [`RowPatch`].

use nativeview_abi::Key64;
use nativeview_abi::table::{FieldKind, TableDesc, MAX_TABLE_WORDS};

use crate::id::ResourceId;
use crate::resource::ingress::ValidatedWords;
use crate::resource::FlatResource;
use crate::tokens::SemanticColorSlot;

use super::view::RowPatchView;
use super::{
    RowPatch, MAX_PATCH_TABLES, WORD_OP_RESOURCE, WORD_OP_SEMANTIC_COLOR,
};

/// Compile-time 32-bit mask of word indices in `desc` occupied by a full 32-bit `FieldKind::Color`
/// field (excluding word 0 on `#[nv_table(inherited)]` tables).
pub(crate) const fn table_color_words_mask(desc: &TableDesc) -> u32 {
    let mut mask = 0u32;
    let mut i = 0usize;
    while i < desc.fields.len() {
        let f = &desc.fields[i];
        let wi = f.word as usize;
        if matches!(f.kind, FieldKind::Color)
            && f.bits == 32
            && wi < MAX_TABLE_WORDS
            && !(desc.inherited && wi == 0)
        {
            mask |= 1u32 << (wi as u32);
        }
        i += 1;
    }
    mask
}

impl RowPatch {
    /// Returns `true` iff [`FlatResource::write_words`] will succeed without exceeding table/op
    /// limits (used by [`crate::FlatRuleList::write`] pre-validation to avoid reserving on error).
    #[inline]
    pub fn can_write_words(&self) -> bool {
        self.tables.len() <= MAX_PATCH_TABLES
            && self
                .tables
                .iter()
                .all(|tp| !tp.ops.is_empty() && tp.ops.len() <= MAX_TABLE_WORDS)
    }

    /// Compile-time (`const fn`) validator for canonical flat `[u32]` [`RowPatch`] words.
    pub const fn validate_words(words: &[u32]) -> bool {
        if words.is_empty() {
            return false;
        }
        let table_count = words[0] as usize;
        if table_count > MAX_PATCH_TABLES {
            return false;
        }
        let mut pos = 1usize;
        let mut has_prev_key = false;
        let mut prev_key = 0u64;
        let mut t = 0usize;
        while t < table_count {
            if pos + 3 > words.len() {
                return false;
            }
            let key_lo = words[pos];
            let key_hi = words[pos + 1];
            let op_count = words[pos + 2] as usize;
            let key = Key64::from_halves(key_lo, key_hi).0;
            if has_prev_key && key <= prev_key {
                return false;
            }
            has_prev_key = true;
            prev_key = key;
            if op_count == 0 || op_count > MAX_TABLE_WORDS {
                return false;
            }
            pos += 3;
            let ops_words = match op_count.checked_mul(3) {
                Some(n) => n,
                None => return false,
            };
            let ops_end = match pos.checked_add(ops_words) {
                Some(e) => e,
                None => return false,
            };
            if ops_end > words.len() {
                return false;
            }
            let mut has_prev_word = false;
            let mut prev_word = 0u32;
            let mut oi = 0usize;
            while oi < op_count {
                let wf = words[pos];
                let clear_mask = words[pos + 1];
                let set_bits = words[pos + 2];
                pos += 3;
                let word_idx = wf & 0xFFFF;
                let flags = (wf >> 16) as u16;
                if word_idx as usize >= MAX_TABLE_WORDS || (has_prev_word && word_idx <= prev_word)
                {
                    return false;
                }
                has_prev_word = true;
                prev_word = word_idx;
                if flags > WORD_OP_SEMANTIC_COLOR
                    || clear_mask == 0
                    || (set_bits & !clear_mask) != 0
                {
                    return false;
                }
                if flags == WORD_OP_RESOURCE && clear_mask != u32::MAX {
                    return false;
                }
                if flags == WORD_OP_SEMANTIC_COLOR
                    && (clear_mask != u32::MAX
                        || (set_bits >> 16) != 0
                        || SemanticColorSlot::from_bound_raw(set_bits as u16).is_none())
                {
                    return false;
                }
                oi += 1;
            }
            t += 1;
        }
        pos == words.len()
    }

    /// Compile-time (`const fn`) scan returning `true` when validated flat `words` contain at
    /// least one [`super::WordOpKind::SemanticColor`] operation.
    pub const fn words_have_semantic_colors(words: &[u32]) -> bool {
        if words.is_empty() {
            return false;
        }
        let table_count = words[0] as usize;
        let mut pos = 1usize;
        let mut t = 0usize;
        while t < table_count {
            if pos + 3 > words.len() {
                return false;
            }
            let op_count = words[pos + 2] as usize;
            pos += 3;
            let mut oi = 0usize;
            while oi < op_count {
                if pos + 3 > words.len() {
                    return false;
                }
                let flags = (words[pos] >> 16) as u16;
                if flags == WORD_OP_SEMANTIC_COLOR {
                    return true;
                }
                pos += 3;
                oi += 1;
            }
            t += 1;
        }
        false
    }
}

impl FlatResource for RowPatch {
    const KIND: Key64 = Key64::of("nv.res.row_patch");
    type View<'a> = RowPatchView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.tables.len() > MAX_PATCH_TABLES {
            return false;
        }
        let mut needed = 1usize;
        for tp in &self.tables {
            if tp.ops.is_empty() || tp.ops.len() > MAX_TABLE_WORDS {
                return false;
            }
            needed += 3 + tp.ops.len() * 3;
        }
        out.reserve(needed);
        out.push(self.tables.len() as u32);
        for tp in &self.tables {
            out.push(tp.key.lo());
            out.push(tp.key.hi());
            out.push(tp.ops.len() as u32);
            for op in &tp.ops {
                out.push(u32::from(op.word()) | (u32::from(op.kind() as u16) << 16));
                out.push(op.clear_mask().raw());
                out.push(op.set_bits());
            }
        }
        true
    }

    #[inline]
    fn validate(words: &[u32]) -> bool {
        Self::validate_words(words)
    }

    #[inline(always)]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        RowPatchView::from_validated_words(words.as_slice())
    }

    fn child_resources(words: &[u32], visit: &mut dyn FnMut(ResourceId)) {
        RowPatchView::from_validated_words(words).visit_resources(visit);
    }
}
