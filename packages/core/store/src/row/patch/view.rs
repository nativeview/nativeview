//! Zero-copy borrowed views ([`RowPatchView`], [`TableOpsView`]), iterators, [`prop_written`],
//! and the [`FlatResource`] implementation for [`RowPatch`].

use nativeview_abi::table::{TableKey, Word, MAX_TABLE_WORDS};
use nativeview_abi::{ColorRgba, Key64};

use crate::id::ResourceId;
use crate::resource::FlatResource;
use crate::resource::ingress::ValidatedWords;
use crate::table::{NvTable, Prop, ResProp, ScalarField};
use crate::tokens::{SemanticColorSlot, SEMANTIC_COLOR_COUNT};
use crate::value::Rgba;

use super::{
    RowPatch, WordMask, WordOp, WordOpKind, MAX_PATCH_TABLES, WORD_OP_RESOURCE, WORD_OP_SCALAR,
    WORD_OP_SEMANTIC_COLOR,
};

/// Zero-copy borrowed view over flat `RowPatch` `u32` words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowPatchView<'a>(&'a [u32]);

impl<'a> RowPatchView<'a> {
    /// Static empty patch view containing zero tables.
    pub const EMPTY: Self = Self(&[0]);

    /// Validates `words` via [`RowPatch::validate`] and returns a zero-copy view on success.
    #[inline]
    pub fn from_words(words: &'a [u32]) -> Option<Self> {
        RowPatch::validate(words).then_some(Self(words))
    }

    #[doc(hidden)]
    #[inline(always)]
    pub const fn from_validated_words(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// Returns the underlying flat `u32` word slice.
    #[inline(always)]
    pub const fn raw_words(self) -> &'a [u32] {
        self.0
    }

    /// Returns the number of distinct tables encoded in this patch.
    #[inline(always)]
    pub const fn table_count(self) -> usize {
        if self.0.is_empty() {
            0
        } else {
            self.0[0] as usize
        }
    }

    /// Returns `true` if this patch encodes zero tables.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.table_count() == 0
    }

    /// Returns an iterator over each per-table [`TableOpsView`] in this patch.
    #[inline]
    pub fn tables(self) -> TableOpsIter<'a> {
        let count = self.table_count();
        TableOpsIter {
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: count,
        }
    }

    /// Finds the operations for table `key`, if present.
    #[inline]
    pub fn table_ops(self, key: TableKey) -> Option<TableOpsView<'a>> {
        self.tables().find(|t| t.key() == key)
    }

    /// Returns `true` if this patch targets table `T`.
    #[inline]
    pub fn has_table<T: NvTable>(self) -> bool {
        self.table_ops(T::DESC.key).is_some()
    }

    /// Branchless masked apply onto `out` for table `T`. Returns `true` if `T` was present.
    #[inline]
    pub fn apply_table<T: NvTable>(self, out: &mut [Word]) -> bool {
        self.apply_table_with_palette::<T>(None, out)
    }

    /// Palette-aware masked apply onto `out` for table `T`, resolving [`WordOpKind::SemanticColor`]
    /// ops against `palette` in O(1) with zero heap allocations. Returns `true` if `T` was present.
    #[inline]
    pub fn apply_table_with_palette<T: NvTable>(
        self,
        palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        out: &mut [Word],
    ) -> bool {
        let Some(t) = self.table_ops(T::DESC.key) else {
            return false;
        };
        t.apply_checked::<T>(palette, out, None);
        true
    }

    /// Masked apply onto `out` for table `T`, also recording every written bit in `written_masks`.
    #[inline]
    pub fn apply_table_with_mask<T: NvTable>(
        self,
        out: &mut [Word],
        written_masks: &mut [u32],
    ) -> bool {
        self.apply_table_with_mask_and_palette::<T>(None, out, written_masks)
    }

    /// Palette-aware masked apply onto `out` for table `T`, recording every written bit in
    /// `written_masks` with zero heap allocations.
    #[inline]
    pub fn apply_table_with_mask_and_palette<T: NvTable>(
        self,
        palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        out: &mut [Word],
        written_masks: &mut [u32],
    ) -> bool {
        let Some(t) = self.table_ops(T::DESC.key) else {
            return false;
        };
        t.apply_checked::<T>(palette, out, Some(written_masks));
        true
    }

    /// Reads `prop` directly from this flat view if all its words/bits are patched.
    pub fn get_prop<T: NvTable, V: ScalarField>(self, prop: Prop<T, V>) -> Option<V> {
        self.get_prop_with_palette(prop, None)
    }

    /// Palette-aware counterpart to [`Self::get_prop`]: resolves [`WordOpKind::SemanticColor`]
    /// ops against `palette` in O(1) with zero heap allocations.
    pub fn get_prop_with_palette<T: NvTable, V: ScalarField>(
        self,
        prop: Prop<T, V>,
        palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    ) -> Option<V> {
        let t = self.table_ops(T::DESC.key)?;
        let mut row = [0u32; MAX_TABLE_WORDS];
        let mut masks = [0u32; MAX_TABLE_WORDS];
        let n = T::DESC.words();
        row[..n].copy_from_slice(T::DESC.defaults);
        t.apply_checked::<T>(palette, &mut row[..n], Some(&mut masks[..n]));
        if !prop_written(&masks[..n], prop) {
            return None;
        }
        Some(prop.get(&row[..n]))
    }

    /// Reads the live [`SemanticColorSlot`] bound to `prop` in this view, if present.
    #[inline]
    pub fn get_semantic_color<T: NvTable>(self, prop: Prop<T, Rgba>) -> Option<SemanticColorSlot> {
        let t = self.table_ops(T::DESC.key)?;
        t.ops()
            .find(|op| op.word == prop.word)
            .and_then(WordOp::semantic_color_slot)
    }

    /// Returns `true` if any operation in this patch encodes a [`WordOpKind::SemanticColor`].
    #[inline]
    pub fn has_semantic_colors(self) -> bool {
        self.tables()
            .any(|t| t.ops().any(WordOp::is_semantic_color))
    }

    /// Reads the patched [`ResourceId`] for `prop`, if set.
    pub fn get_res_id<T: NvTable, R: FlatResource>(
        self,
        prop: ResProp<T, R>,
    ) -> Option<ResourceId> {
        let t = self.table_ops(T::DESC.key)?;
        t.ops()
            .find(|op| op.word == prop.word && op.is_resource())
            .map(|op| ResourceId(op.set_bits))
    }

    /// Visits every non-none embedded [`ResourceId`] across all tables in this patch.
    pub fn visit_resources(self, visit: &mut dyn FnMut(ResourceId)) {
        for t in self.tables() {
            for op in t.ops() {
                if op.is_resource() {
                    let id = ResourceId(op.set_bits);
                    if !id.is_none() {
                        visit(id);
                    }
                }
            }
        }
    }
}

/// Zero-copy view of one table's masked word operations inside a [`RowPatchView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableOpsView<'a> {
    key: TableKey,
    op_words: &'a [u32],
}

impl<'a> TableOpsView<'a> {
    /// Returns the canonical [`TableKey`] targeted by these word operations.
    #[inline(always)]
    pub const fn key(self) -> TableKey {
        self.key
    }

    /// Returns the number of [`WordOp`] entries for this table.
    #[inline(always)]
    pub const fn len(self) -> usize {
        self.op_words.len() / 3
    }

    /// Returns `true` if this table section has zero operations.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.op_words.is_empty()
    }

    /// Returns an iterator yielding each decoded [`WordOp`] in order.
    #[inline]
    pub fn ops(self) -> WordOpsIter<'a> {
        WordOpsIter {
            words: self.op_words,
            pos: 0,
        }
    }

    #[inline]
    fn apply_checked<T: NvTable>(
        self,
        palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        out: &mut [Word],
        written_masks: Option<&mut [u32]>,
    ) {
        apply_ops_iter_with_palette::<T>(self.ops(), palette, out, written_masks);
    }
}

/// Zero-alloc iterator over [`TableOpsView`] sections in a [`RowPatchView`].
#[derive(Debug, Clone)]
pub struct TableOpsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for TableOpsIter<'a> {
    type Item = TableOpsView<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let key_lo = *self.words.get(self.pos)?;
        let key_hi = *self.words.get(self.pos + 1)?;
        let op_count = *self.words.get(self.pos + 2)? as usize;
        let ops_start = self.pos + 3;
        let ops_end = ops_start.checked_add(op_count.checked_mul(3)?)?;
        let op_words = self.words.get(ops_start..ops_end)?;
        self.pos = ops_end;
        self.remaining -= 1;
        Some(TableOpsView {
            key: Key64::from_halves(key_lo, key_hi),
            op_words,
        })
    }
}

/// Zero-alloc iterator over [`WordOp`]s inside one [`TableOpsView`].
#[derive(Debug, Clone)]
pub struct WordOpsIter<'a> {
    words: &'a [u32],
    pos: usize,
}

impl Iterator for WordOpsIter<'_> {
    type Item = WordOp;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let wf = *self.words.get(self.pos)?;
        let clear_mask = WordMask(*self.words.get(self.pos + 1)?);
        let set_bits = *self.words.get(self.pos + 2)?;
        self.pos += 3;
        let word = wf & 0xFFFF;
        let flags = (wf >> 16) as u16;
        if word as usize >= MAX_TABLE_WORDS {
            return None;
        }
        let kind = match flags {
            WORD_OP_SCALAR => WordOpKind::Scalar,
            WORD_OP_RESOURCE => WordOpKind::Resource,
            WORD_OP_SEMANTIC_COLOR => WordOpKind::SemanticColor,
            _ => return None,
        };
        Some(WordOp::from_validated_raw(
            word as u8,
            kind,
            clear_mask,
            set_bits,
        ))
    }
}

#[inline]
fn apply_ops_iter_with_palette<T: NvTable>(
    ops: impl Iterator<Item = WordOp>,
    palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    out: &mut [Word],
    mut written_masks: Option<&mut [u32]>,
) {
    let str_mask = T::DESC.str_words | (T::DESC.str_words << 1);
    let res_mask = T::DESC.resource_words;
    let inherited = T::DESC.inherited;
    let mut explicit_op: Option<WordOp> = None;
    let mut skipped_words_mask = 0u32;
    let mut applied_masks = [0u32; MAX_TABLE_WORDS];
    for op in ops {
        let w = op.word() as usize;
        if w >= out.len() || w >= MAX_TABLE_WORDS {
            continue;
        }
        let bit = 1u32 << w;
        if (str_mask & bit) != 0 {
            skipped_words_mask |= bit;
            continue;
        }
        if inherited && w == 0 {
            if op.kind() == WordOpKind::Scalar {
                explicit_op = Some(op);
            } else {
                skipped_words_mask |= 1;
            }
            continue;
        }
        match op.kind() {
            WordOpKind::Scalar => {
                if (res_mask & bit) != 0 {
                    skipped_words_mask |= bit;
                    continue;
                }
                out[w] = op.clear_mask().apply(out[w], op.set_bits());
            }
            WordOpKind::Resource => {
                if (res_mask & bit) == 0 {
                    skipped_words_mask |= bit;
                    continue;
                }
                out[w] = op.clear_mask().apply(out[w], op.set_bits());
            }
            WordOpKind::SemanticColor => {
                if (res_mask & bit) != 0 {
                    skipped_words_mask |= bit;
                    continue;
                }
                let Some(pal) = palette else {
                    skipped_words_mask |= bit;
                    continue;
                };
                let Some(color) = op.semantic_color_slot().and_then(|slot| slot.resolve(pal)) else {
                    skipped_words_mask |= bit;
                    continue;
                };
                out[w] = Rgba::from(color).0;
            }
        }
        let m = op.clear_mask().raw();
        applied_masks[w] |= m;
        if let Some(wm) = written_masks.as_deref_mut()
            && w < wm.len()
        {
            wm[w] |= m;
        }
    }
    if let Some(op) = explicit_op
        && !out.is_empty()
    {
        let effective_clear =
            effective_inherited_explicit_clear(&T::DESC, op, skipped_words_mask, &applied_masks);
        if effective_clear != 0 {
            let effective_set = op.set_bits() & effective_clear;
            out[0] = WordMask(effective_clear).apply(out[0], effective_set);
            if let Some(wm) = written_masks.as_deref_mut()
                && !wm.is_empty()
            {
                wm[0] |= effective_clear;
            }
        }
    }
}

#[inline]
pub(super) fn apply_ops_checked<T: NvTable>(
    ops: &[WordOp],
    palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    out: &mut [Word],
    written_masks: Option<&mut [u32]>,
) {
    apply_ops_iter_with_palette::<T>(ops.iter().copied(), palette, out, written_masks);
}

/// Returns `true` iff every word/bit required by `prop` is covered by `written_masks`.
#[inline]
pub fn prop_written<T: NvTable, V: ScalarField>(written_masks: &[u32], prop: Prop<T, V>) -> bool {
    let w = prop.word as usize;
    if w >= written_masks.len() || (written_masks[w] & prop.mask) != prop.mask {
        return false;
    }
    if prop.val_word != nativeview_abi::table::NO_VAL_WORD {
        let vw = prop.val_word as usize;
        return vw < written_masks.len() && written_masks[vw] == u32::MAX;
    }
    if V::BITS == 64 {
        let w1 = w + 1;
        return w1 < written_masks.len() && written_masks[w1] == u32::MAX;
    }
    true
}

/// Computes the safe word-0 explicit-mask `clear_mask` for an `#[nv_table(inherited)]` patch op,
/// masking out undeclared bits, any field with a skipped word, and any set bit whose field's
/// complete bit/word mask was not written in `applied_masks` (mirroring [`prop_written`]).
pub(crate) fn effective_inherited_explicit_clear(
    desc: &nativeview_abi::table::TableDesc,
    op: WordOp,
    skipped_words_mask: u32,
    applied_masks: &[u32; MAX_TABLE_WORDS],
) -> u32 {
    let words_len = desc.words().min(MAX_TABLE_WORDS);
    let set_bits = op.set_bits();
    let field_count = desc.fields.len().min(32);
    let valid_field_bits = if field_count == 32 {
        u32::MAX
    } else {
        (1u32 << field_count) - 1
    };
    let mut masked_explicit_bits = 0u32;
    for (b, f) in desc.fields.iter().take(32).enumerate() {
        let fw = usize::from(f.word);
        let mut field_words = if fw < words_len { 1u32 << fw } else { 0 };
        if f.val_word != nativeview_abi::table::NO_VAL_WORD {
            let vw = usize::from(f.val_word);
            if vw < words_len {
                field_words |= 1u32 << vw;
            }
        }
        if f.bits == 64 && fw + 1 < words_len {
            field_words |= 1u32 << (fw + 1);
        }
        let explicit_bit = 1u32 << b;
        let any_skipped = (skipped_words_mask & field_words) != 0;
        let fully_applied = if f.bits == 64 {
            fw + 1 < words_len && applied_masks[fw] == u32::MAX && applied_masks[fw + 1] == u32::MAX
        } else if f.val_word != nativeview_abi::table::NO_VAL_WORD {
            let vw = usize::from(f.val_word);
            fw < words_len
                && vw < words_len
                && f.shift < 32
                && (applied_masks[fw] & (1u32 << f.shift)) != 0
                && applied_masks[vw] == u32::MAX
        } else if f.bits > 0 && f.bits <= 32 && usize::from(f.shift) + usize::from(f.bits) <= 32 {
            let field_mask = if f.bits == 32 {
                u32::MAX
            } else {
                ((1u32 << f.bits) - 1) << f.shift
            };
            fw < words_len && (applied_masks[fw] & field_mask) == field_mask
        } else {
            false
        };
        if any_skipped || ((set_bits & explicit_bit) != 0 && !fully_applied) {
            masked_explicit_bits |= explicit_bit;
        }
    }
    op.clear_mask().raw() & valid_field_bits & !masked_explicit_bits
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
    /// least one [`WordOpKind::SemanticColor`] operation.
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
        RowPatchView(words.as_slice())
    }

    fn child_resources(words: &[u32], visit: &mut dyn FnMut(ResourceId)) {
        RowPatchView(words).visit_resources(visit);
    }
}
