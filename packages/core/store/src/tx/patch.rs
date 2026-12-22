//! Transactional [`RowPatchView`] application and word-level diff-clearing onto live `NodeStore`
//! rows, with full [`SemanticColorBindings`] (`TokenTable`) parity.

use nativeview_abi::table::{FieldKind, TableDesc, TableKey, MAX_TABLE_WORDS};
use nativeview_abi::{ColorRgba, Key64};

use crate::id::{NodeId, ResourceId};
use crate::row::patch::{RowPatchView, WordMask, WordOp, WordOpKind};
use crate::tokens::{SemanticColorBindings, SemanticColorSlot, SEMANTIC_COLOR_COUNT};

use super::{writer_at, TxCore};

const VISUAL_TABLE_KEY: TableKey = Key64::of("nv.visual");
const TYPOGRAPHY_TABLE_KEY: TableKey = Key64::of("nv.typography");

#[derive(Clone, Copy)]
enum SemanticChannel {
    Background,
    BorderColor,
    OutlineColor,
    TextColor,
}

#[inline]
fn is_semantic_binding_table(key: TableKey) -> bool {
    key == VISUAL_TABLE_KEY || key == TYPOGRAPHY_TABLE_KEY
}

/// Resolves `(table_desc, word_idx)` to the corresponding [`SemanticColorBindings`] channel
/// without hardcoding table word offsets.
#[inline]
fn semantic_channel_for(desc: &TableDesc, wi: usize) -> Option<SemanticChannel> {
    if desc.key == VISUAL_TABLE_KEY {
        for f in desc.fields {
            if f.word as usize == wi && f.kind == FieldKind::Color && f.bits == 32 {
                return match f.name {
                    "background" => Some(SemanticChannel::Background),
                    "border_color" => Some(SemanticChannel::BorderColor),
                    "outline_color" => Some(SemanticChannel::OutlineColor),
                    _ => None,
                };
            }
        }
    } else if desc.key == TYPOGRAPHY_TABLE_KEY {
        for f in desc.fields {
            if f.word as usize == wi && f.kind == FieldKind::Color && f.bits == 32 && f.name == "color" {
                return Some(SemanticChannel::TextColor);
            }
        }
    }
    None
}

#[inline]
fn set_binding_channel(
    bindings: &mut SemanticColorBindings,
    channel: SemanticChannel,
    slot: SemanticColorSlot,
) -> bool {
    let target = match channel {
        SemanticChannel::Background => &mut bindings.background,
        SemanticChannel::BorderColor => &mut bindings.border_color,
        SemanticChannel::OutlineColor => &mut bindings.outline_color,
        SemanticChannel::TextColor => &mut bindings.text_color,
    };
    if *target != slot {
        *target = slot;
        true
    } else {
        false
    }
}

impl TxCore<'_> {
    /// Applies every valid table operation in `patch` onto live node `id`, attaching a touched
    /// table only when at least one non-metadata op passes word, liveness, and resource-kind
    /// checks.
    ///
    /// Also maintains [`SemanticColorBindings`] parity in [`crate::TokenTable`]:
    /// - Applying [`WordOpKind::SemanticColor`] to a semantic color channel (`Visual::{background,
    ///   border_color, outline_color}`, `Typography::color`) resolves the active palette color AND
    ///   registers the live binding so subsequent theme/polarity flips re-resolve natively and Web
    ///   CSS emits `var(--nv-<role>)`.
    /// - Applying [`WordOpKind::Scalar`] (`clear_mask == WordMask::ALL`) to a previously bound
    ///   semantic color channel cleanly unbinds the stale binding.
    ///
    /// On `#[nv_table(inherited)]` tables, explicit bits belonging to skipped ops or forged/orphan
    /// word-0 set bits lacking all accompanying data-word ops are masked out before updating word 0
    /// so rejected or unpatched fields never override inherited values.
    #[inline]
    pub fn apply_row_patch(&mut self, id: NodeId, patch: RowPatchView<'_>) {
        self.apply_row_patch_with_palette(id, patch, None);
    }

    /// Applies `patch` onto `id` like [`Self::apply_row_patch`], falling back to `fallback_palette`
    /// when `id` has no active store-registered [`crate::TokenPalette`] (e.g. ambient theme mount
    /// without a `ScopedTheme`).
    pub fn apply_row_patch_with_palette(
        &mut self,
        id: NodeId,
        patch: RowPatchView<'_>,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    ) {
        self.apply_row_patch_inner(id, patch, fallback_palette, None);
    }

    /// Applies `patch` onto `id` while masking out every word bit filled in by `blocked_masks`
    /// (zero heap allocations). Used for `StyleOverrideMask`-aware `ConstPackedStyle` application.
    pub fn apply_row_patch_masked_with_palette(
        &mut self,
        id: NodeId,
        patch: RowPatchView<'_>,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        blocked_masks: &mut dyn FnMut(TableKey, &mut [u32; MAX_TABLE_WORDS]),
    ) {
        self.apply_row_patch_inner(id, patch, fallback_palette, Some(blocked_masks));
    }

    fn apply_row_patch_inner(
        &mut self,
        id: NodeId,
        patch: RowPatchView<'_>,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        mut blocked_masks: Option<&mut dyn FnMut(TableKey, &mut [u32; MAX_TABLE_WORDS])>,
    ) {
        assert!(self.store.is_live(id), "NodeStore: write to dead node {id:?}");
        for table in patch.tables() {
            let Some(slot) = crate::table::slot_of(table.key()) else {
                continue;
            };
            let desc = crate::table::desc(slot);
            let words_len = desc.words().min(MAX_TABLE_WORDS);
            let str_mask = desc.str_words | (desc.str_words << 1);
            let res_mask = desc.resource_words;
            let inherited = desc.inherited;

            let mut blocked = [0u32; MAX_TABLE_WORDS];
            let has_blocked = if let Some(ref mut cb) = blocked_masks {
                cb(table.key(), &mut blocked);
                blocked[..words_len].iter().any(|&m| m != 0)
            } else {
                false
            };

            let has_sem_op = table.ops().any(WordOp::is_semantic_color);
            let palette_colors = if has_sem_op {
                self.store
                    .resolve_node_palette(id)
                    .map(|p| p.colors)
                    .or_else(|| fallback_palette.copied())
            } else {
                None
            };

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
                if has_blocked && (op.clear_mask().raw() & !blocked[wi]) == 0 {
                    return false;
                }
                match op.kind() {
                    WordOpKind::Scalar => true,
                    WordOpKind::Resource => {
                        if has_blocked && blocked[wi] != 0 {
                            return false;
                        }
                        let rid = ResourceId(op.set_bits());
                        rid.is_none()
                            || desc
                                .resource_kind(wi)
                                .is_some_and(|k| self.store.resources.is_live_with_kind(rid, k))
                    }
                    WordOpKind::SemanticColor => {
                        if has_blocked && blocked[wi] != 0 {
                            return false;
                        }
                        palette_colors.as_ref().is_some_and(|pal| {
                            op.semantic_color_slot()
                                .and_then(|s| s.resolve(pal))
                                .is_some()
                        })
                    }
                }
            });
            if !has_valid {
                continue;
            }

            let track_sem = is_semantic_binding_table(table.key())
                && (has_sem_op || self.store.tokens.bindings(id).is_some());
            let mut sem_bindings = if track_sem {
                self.store
                    .tokens
                    .bindings(id)
                    .unwrap_or(SemanticColorBindings::EMPTY)
            } else {
                SemanticColorBindings::EMPTY
            };
            let mut sem_changed = false;

            {
                let mut w = writer_at(self.store, id.node_index(), slot);
                let mut explicit_op: Option<WordOp> = None;
                let mut skipped_words_mask = 0u32;
                let mut applied_masks = [0u32; MAX_TABLE_WORDS];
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
                        if has_blocked && blocked[wi] != 0 {
                            skipped_words_mask |= bit;
                            continue;
                        }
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
                        if has_blocked && blocked[wi] != 0 {
                            skipped_words_mask |= bit;
                            continue;
                        }
                        if let Some(sem_slot) = op.semantic_color_slot()
                            && let Some(color) = palette_colors
                                .as_ref()
                                .and_then(|pal| sem_slot.resolve(pal))
                        {
                            let rgba = crate::value::Rgba::from(color).0;
                            w.put(wi, 0, u32::MAX, rgba);
                            applied_masks[wi] |= u32::MAX;
                            if track_sem
                                && let Some(ch) = semantic_channel_for(desc, wi)
                                && set_binding_channel(&mut sem_bindings, ch, sem_slot)
                            {
                                sem_changed = true;
                            }
                        } else {
                            skipped_words_mask |= bit;
                        }
                    } else {
                        let eff_clear = if has_blocked {
                            op.clear_mask().raw() & !blocked[wi]
                        } else {
                            op.clear_mask().raw()
                        };
                        if eff_clear == 0 {
                            skipped_words_mask |= bit;
                            continue;
                        }
                        w.put(wi, 0, eff_clear, op.set_bits() & eff_clear);
                        applied_masks[wi] |= eff_clear;
                        if track_sem
                            && eff_clear == u32::MAX
                            && let Some(ch) = semantic_channel_for(desc, wi)
                            && set_binding_channel(&mut sem_bindings, ch, SemanticColorSlot::NONE)
                        {
                            sem_changed = true;
                        }
                    }
                }
                if let Some(op) = explicit_op {
                    let effective_clear = crate::row::patch::effective_inherited_explicit_clear(
                        desc,
                        op,
                        skipped_words_mask,
                        &applied_masks,
                    ) & if has_blocked { !blocked[0] } else { u32::MAX };
                    if effective_clear != 0 {
                        let effective_set = op.set_bits() & effective_clear;
                        let merged = WordMask(effective_clear).apply(w.words()[0], effective_set);
                        w.put_explicit_word(merged);
                    }
                }
            }

            if sem_changed {
                self.set_semantic_colors(id, sem_bindings);
            }
        }
    }

    /// Zero-allocation word-level diff-clear: resets every word bit written by `prev` that is not
    /// written by `next` and not masked by `blocked_masks` back to [`TableDesc::defaults`], clears
    /// dropped inherited word-0 explicit bits, unbinds dropped semantic color channels in
    /// [`crate::TokenTable`], and detaches tables permitted by `can_detach` when completely unused.
    pub fn clear_row_patch_diff(
        &mut self,
        id: NodeId,
        prev: RowPatchView<'_>,
        next: Option<RowPatchView<'_>>,
        mut blocked_masks: Option<&mut dyn FnMut(TableKey, &mut [u32; MAX_TABLE_WORDS])>,
        mut can_detach: Option<&mut dyn FnMut(TableKey) -> bool>,
    ) {
        assert!(self.store.is_live(id), "NodeStore: write to dead node {id:?}");
        for prev_t in prev.tables() {
            let key = prev_t.key();
            let Some(slot) = crate::table::slot_of(key) else {
                continue;
            };
            let desc = crate::table::desc(slot);
            let words_len = desc.words().min(MAX_TABLE_WORDS);
            let str_mask = desc.str_words | (desc.str_words << 1);
            let res_mask = desc.resource_words;
            let inherited = desc.inherited;

            let next_t = next.and_then(|nv| nv.table_ops(key));
            let mut next_masks = [0u32; MAX_TABLE_WORDS];
            if let Some(nt) = next_t {
                for op in nt.ops() {
                    let wi = op.word() as usize;
                    if wi < words_len {
                        next_masks[wi] |= op.clear_mask().raw();
                    }
                }
            }

            let mut blocked = [0u32; MAX_TABLE_WORDS];
            let has_blocked = if let Some(ref mut cb) = blocked_masks {
                cb(key, &mut blocked);
                blocked[..words_len].iter().any(|&m| m != 0)
            } else {
                false
            };

            let track_sem =
                is_semantic_binding_table(key) && self.store.tokens.bindings(id).is_some();
            let mut sem_bindings = if track_sem {
                self.store
                    .tokens
                    .bindings(id)
                    .unwrap_or(SemanticColorBindings::EMPTY)
            } else {
                SemanticColorBindings::EMPTY
            };
            let mut sem_changed = false;

            // Fast path: detach the entire table when `next` drops it, no override touches it, and
            // caller permits detaching this table key.
            if next_t.is_none()
                && !has_blocked
                && can_detach.as_deref_mut().is_some_and(|cb| cb(key))
            {
                if track_sem {
                    for op in prev_t.ops() {
                        let wi = op.word() as usize;
                        if wi < words_len
                            && !(inherited && wi == 0)
                            && op.clear_mask() == WordMask::ALL
                            && let Some(ch) = semantic_channel_for(desc, wi)
                            && set_binding_channel(&mut sem_bindings, ch, SemanticColorSlot::NONE)
                        {
                            sem_changed = true;
                        }
                    }
                }
                self.detach_slot(id, slot);
                if sem_changed {
                    self.set_semantic_colors(id, sem_bindings);
                }
                continue;
            }

            if !self.store.has_slot(id, slot) {
                continue;
            }

            let mut any_drop = false;
            for op in prev_t.ops() {
                let wi = op.word() as usize;
                let bit = 1u32 << (wi & 31);
                if wi >= words_len || (str_mask & bit) != 0 {
                    continue;
                }
                if (op.clear_mask().raw() & !next_masks[wi] & !blocked[wi]) != 0 {
                    any_drop = true;
                    break;
                }
            }
            if !any_drop {
                continue;
            }

            {
                let mut w = writer_at(self.store, id.node_index(), slot);
                for op in prev_t.ops() {
                    let wi = op.word() as usize;
                    let bit = 1u32 << (wi & 31);
                    if wi >= words_len || (str_mask & bit) != 0 {
                        continue;
                    }
                    let drop_mask = op.clear_mask().raw() & !next_masks[wi] & !blocked[wi];
                    if drop_mask == 0 {
                        continue;
                    }
                    if inherited && wi == 0 {
                        let drop_explicit = op.set_bits() & drop_mask;
                        if drop_explicit != 0 {
                            let merged = w.words()[0] & !drop_explicit;
                            w.put_explicit_word(merged);
                        }
                    } else if (res_mask & bit) != 0 {
                        if op.is_resource() {
                            w.put_resource_id_wire(wi, ResourceId::NONE);
                        }
                    } else {
                        let def_word = desc.defaults[wi];
                        w.put(wi, 0, drop_mask, def_word & drop_mask);
                        if track_sem
                            && drop_mask == u32::MAX
                            && let Some(ch) = semantic_channel_for(desc, wi)
                            && set_binding_channel(&mut sem_bindings, ch, SemanticColorSlot::NONE)
                        {
                            sem_changed = true;
                        }
                    }
                }
            }

            if sem_changed {
                self.set_semantic_colors(id, sem_bindings);
            }
        }
    }
}
