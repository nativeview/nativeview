//! Transactional [`RowPatchView`] application onto live `NodeStore` rows.

use crate::id::{NodeId, ResourceId};
use crate::row::patch::{RowPatchView, WordMask, WordOp, WordOpKind};

use super::{writer_at, TxCore};

impl TxCore<'_> {
    /// Applies every valid table operation in `patch` onto live node `id`, attaching a touched
    /// table only when at least one non-metadata op passes word, liveness, and resource-kind
    /// checks. On `#[nv_table(inherited)]` tables, explicit bits belonging to skipped ops or
    /// forged/orphan word-0 set bits lacking all accompanying data-word ops are masked out before
    /// updating word 0 so rejected or unpatched fields never override inherited values.
    pub fn apply_row_patch(&mut self, id: NodeId, patch: RowPatchView<'_>) {
        assert!(self.store.is_live(id), "NodeStore: write to dead node {id:?}");
        for table in patch.tables() {
            let Some(slot) = crate::table::slot_of(table.key()) else {
                continue;
            };
            let desc = crate::table::desc(slot);
            let words_len = desc.words().min(nativeview_abi::table::MAX_TABLE_WORDS);
            let str_mask = desc.str_words | (desc.str_words << 1);
            let res_mask = desc.resource_words;
            let inherited = desc.inherited;
            let has_valid = table.ops().any(|op| {
                let wi = op.word() as usize;
                let bit = 1u32 << (wi & 31);
                if wi >= words_len
                    || (str_mask & bit) != 0
                    || op.is_resource() != ((res_mask & bit) != 0)
                {
                    return false;
                }
                if inherited && wi == 0 {
                    return false;
                }
                match op.kind() {
                    WordOpKind::Scalar => true,
                    WordOpKind::Resource => {
                        let rid = ResourceId(op.set_bits());
                        rid.is_none()
                            || desc
                                .resource_kind(wi)
                                .is_some_and(|k| self.store.resources.is_live_with_kind(rid, k))
                    }
                    WordOpKind::SemanticColor => op
                        .semantic_color_slot()
                        .and_then(|slot| self.store.resolve_semantic_color(id, slot))
                        .is_some(),
                }
            });
            if !has_valid {
                continue;
            }
            let palette_colors = table
                .ops()
                .any(WordOp::is_semantic_color)
                .then(|| self.store.resolve_node_palette(id).map(|p| p.colors))
                .flatten();
            let mut w = writer_at(self.store, id.node_index(), slot);
            let mut explicit_op: Option<WordOp> = None;
            let mut skipped_words_mask = 0u32;
            let mut applied_masks = [0u32; nativeview_abi::table::MAX_TABLE_WORDS];
            for op in table.ops() {
                let wi = op.word() as usize;
                let bit = 1u32 << (wi & 31);
                if wi >= words_len
                    || (str_mask & bit) != 0
                    || op.is_resource() != ((res_mask & bit) != 0)
                {
                    if wi < words_len {
                        skipped_words_mask |= bit;
                    }
                    continue;
                }
                if inherited && wi == 0 {
                    if op.kind() == WordOpKind::Scalar {
                        explicit_op = Some(op);
                    } else {
                        skipped_words_mask |= 1;
                    }
                } else if op.is_resource() {
                    let rid = ResourceId(op.set_bits());
                    if rid.is_none()
                        || desc
                            .resource_kind(wi)
                            .is_some_and(|k| w.resources.is_live_with_kind(rid, k))
                    {
                        w.put_resource_id_wire(wi, rid);
                        applied_masks[wi] |= op.clear_mask().raw();
                    } else {
                        skipped_words_mask |= bit;
                    }
                } else if op.is_semantic_color() {
                    if let Some(color) = palette_colors
                        .as_ref()
                        .and_then(|pal| op.semantic_color_slot().and_then(|s| s.resolve(pal)))
                    {
                        let rgba = crate::value::Rgba::from(color).0;
                        w.put(wi, 0, u32::MAX, rgba);
                        applied_masks[wi] |= u32::MAX;
                    } else {
                        skipped_words_mask |= bit;
                    }
                } else {
                    w.put(wi, 0, op.clear_mask().raw(), op.set_bits());
                    applied_masks[wi] |= op.clear_mask().raw();
                }
            }
            if let Some(op) = explicit_op {
                let effective_clear = crate::row::patch::effective_inherited_explicit_clear(
                    desc,
                    op,
                    skipped_words_mask,
                    &applied_masks,
                );
                if effective_clear != 0 {
                    let effective_set = op.set_bits() & effective_clear;
                    let merged = WordMask(effective_clear).apply(w.words()[0], effective_set);
                    w.put_explicit_word(merged);
                }
            }
        }
    }
}
