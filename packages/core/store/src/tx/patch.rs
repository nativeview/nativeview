//! Transactional [`RowPatchView`] application and word-level diff-clearing onto live `NodeStore`
//! rows, with full [`SemanticColorBindings`] (`TokenTable`) parity.

use std::sync::atomic::{AtomicU8, Ordering};

use nativeview_abi::table::{FieldKind, TableDesc, TableKey, MAX_TABLE_WORDS};
use nativeview_abi::{ColorRgba, Key64};

use crate::id::{NodeId, ResourceId};
use crate::row::patch::{RowPatchView, WordMask, WordOp, WordOpKind};
use crate::tokens::{SemanticColorBindings, SemanticColorSlot, SEMANTIC_COLOR_COUNT};

use super::{writer_at, TxCore};

/// Fills in the word bits of a table that a patch must leave alone.
type BlockedMasks<'a> = &'a mut dyn FnMut(TableKey, &mut [u32; MAX_TABLE_WORDS]);

const VISUAL_TABLE_KEY: TableKey = Key64::of("nv.visual");
const TYPOGRAPHY_TABLE_KEY: TableKey = Key64::of("nv.typography");
const UNINIT_WORD: u8 = u8::MAX;
const NONE_WORD: u8 = u8::MAX - 1;

static VISUAL_BG_WORD: AtomicU8 = AtomicU8::new(UNINIT_WORD);
static VISUAL_BORDER_WORD: AtomicU8 = AtomicU8::new(UNINIT_WORD);
static VISUAL_OUTLINE_WORD: AtomicU8 = AtomicU8::new(UNINIT_WORD);
static TYPO_COLOR_WORD: AtomicU8 = AtomicU8::new(UNINIT_WORD);

#[derive(Clone, Copy)]
pub(crate) enum SemanticChannel {
    Background,
    BorderColor,
    OutlineColor,
    TextColor,
}

impl SemanticChannel {
    /// The slot of this channel in `bindings`.
    #[inline]
    pub(crate) fn of(self, bindings: &mut SemanticColorBindings) -> &mut SemanticColorSlot {
        match self {
            Self::Background => &mut bindings.background,
            Self::BorderColor => &mut bindings.border_color,
            Self::OutlineColor => &mut bindings.outline_color,
            Self::TextColor => &mut bindings.text_color,
        }
    }
}

#[inline]
pub(super) fn is_semantic_binding_table(key: TableKey) -> bool {
    key == VISUAL_TABLE_KEY || key == TYPOGRAPHY_TABLE_KEY
}

#[cold]
fn init_visual_semantic_words(desc: &TableDesc) -> (u8, u8, u8) {
    let (mut bg, mut border, mut outline) = (NONE_WORD, NONE_WORD, NONE_WORD);
    for f in desc.fields {
        if f.kind == FieldKind::Color && f.bits == 32 {
            match f.name {
                "background" => bg = f.word,
                "border_color" => border = f.word,
                "outline_color" => outline = f.word,
                _ => {}
            }
        }
    }
    VISUAL_BORDER_WORD.store(border, Ordering::Relaxed);
    VISUAL_OUTLINE_WORD.store(outline, Ordering::Relaxed);
    VISUAL_BG_WORD.store(bg, Ordering::Release);
    (bg, border, outline)
}

#[cold]
fn init_typo_semantic_word(desc: &TableDesc) -> u8 {
    let mut color = NONE_WORD;
    for f in desc.fields {
        if f.kind == FieldKind::Color && f.bits == 32 && f.name == "color" {
            color = f.word;
            break;
        }
    }
    TYPO_COLOR_WORD.store(color, Ordering::Release);
    color
}

/// Resolves `(table_desc, word_idx)` to the corresponding [`SemanticColorBindings`] channel in
/// O(1) via cached `TableDesc`-derived word indices (zero hardcoded offsets, zero string scans on
/// hot paths).
#[inline]
pub(crate) fn semantic_channel_for(desc: &TableDesc, wi: usize) -> Option<SemanticChannel> {
    let w = wi as u8;
    if desc.key == VISUAL_TABLE_KEY {
        let bg = VISUAL_BG_WORD.load(Ordering::Acquire);
        let (bg, border, outline) = if bg != UNINIT_WORD {
            (
                bg,
                VISUAL_BORDER_WORD.load(Ordering::Relaxed),
                VISUAL_OUTLINE_WORD.load(Ordering::Relaxed),
            )
        } else {
            init_visual_semantic_words(desc)
        };
        if w == bg {
            Some(SemanticChannel::Background)
        } else if w == border {
            Some(SemanticChannel::BorderColor)
        } else if w == outline {
            Some(SemanticChannel::OutlineColor)
        } else {
            None
        }
    } else if desc.key == TYPOGRAPHY_TABLE_KEY {
        let mut color = TYPO_COLOR_WORD.load(Ordering::Acquire);
        if color == UNINIT_WORD {
            color = init_typo_semantic_word(desc);
        }
        if w == color {
            Some(SemanticChannel::TextColor)
        } else {
            None
        }
    } else {
        None
    }
}

#[inline]
pub(super) fn set_binding_channel(
    bindings: &mut SemanticColorBindings,
    channel: SemanticChannel,
    slot: SemanticColorSlot,
) -> bool {
    let target = channel.of(bindings);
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
    #[inline]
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
        blocked_masks: BlockedMasks<'_>,
    ) {
        self.apply_row_patch_inner(id, patch, fallback_palette, Some(blocked_masks));
    }

    fn apply_row_patch_inner(
        &mut self,
        id: NodeId,
        patch: RowPatchView<'_>,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        mut blocked_masks: Option<BlockedMasks<'_>>,
    ) {
        assert!(self.store.is_live(id), "NodeStore: write to dead node {id:?}");

        // Resolve palette pointer lazily at most once across all tables (zero 184-byte copy).
        let mut cached_pal_ptr: Option<*const [ColorRgba; SEMANTIC_COLOR_COUNT]> = None;
        let existing_bindings = self.store.tokens.bindings(id);
        let mut sem_bindings = existing_bindings.unwrap_or(SemanticColorBindings::EMPTY);
        let mut sem_changed = false;
        let mut blocked = [0u32; MAX_TABLE_WORDS];

        for table in patch.tables() {
            let Some((slot, desc)) = crate::table::lookup_static(table.key()) else {
                continue;
            };
            let words_len = desc.words().min(MAX_TABLE_WORDS);
            let str_mask = desc.str_words | (desc.str_words << 1);
            let res_mask = desc.resource_words;
            let color_mask = crate::table::color_words_mask(slot);
            let inherited = desc.inherited;
            let track_sem = is_semantic_binding_table(table.key());

            let has_blocked = if let Some(ref mut cb) = blocked_masks {
                blocked[..words_len].fill(0);
                cb(table.key(), &mut blocked);
                blocked[..words_len].iter().any(|&m| m != 0)
            } else {
                false
            };

            let already_attached = self.store.has_slot(id, slot);
            if !already_attached {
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
                            if (color_mask & bit) == 0 || (has_blocked && blocked[wi] != 0) {
                                return false;
                            }
                            let Some(sem_slot) = op.semantic_color_slot() else {
                                return false;
                            };
                            if track_sem && semantic_channel_for(desc, wi).is_some() {
                                // TokenTable-bound semantic channels register even before any
                                // palette is attached so later palette attachment resolves cleanly.
                                return true;
                            }
                            let ptr = *cached_pal_ptr.get_or_insert_with(|| {
                                fallback_palette
                                    .map(|p| p as *const _)
                                    .or_else(|| {
                                        self.store
                                            .resolve_node_palette(id)
                                            .map(|p| &p.colors as *const _)
                                    })
                                    .unwrap_or(core::ptr::null())
                            });
                            if ptr.is_null() {
                                return false;
                            }
                            // SAFETY: `ptr` points into `self.store.tokens` or `fallback_palette`
                            // and is read-only here.
                            let pal = unsafe { &*ptr };
                            sem_slot.resolve(pal).is_some()
                        }
                    }
                });
                if !has_valid {
                    continue;
                }
            }

            let mut explicit_op: Option<WordOp> = None;
            let mut skipped_words_mask = 0u32;
            let mut applied_masks = [0u32; MAX_TABLE_WORDS];

            // Pre-resolve palette pointer once if this table has any 32-bit color word.
            let pal_ptr: *const [ColorRgba; SEMANTIC_COLOR_COUNT] = if color_mask != 0 {
                *cached_pal_ptr.get_or_insert_with(|| {
                    fallback_palette
                        .map(|p| p as *const _)
                        .or_else(|| {
                            self.store
                                .resolve_node_palette(id)
                                .map(|p| &p.colors as *const _)
                        })
                        .unwrap_or(core::ptr::null())
                })
            } else {
                core::ptr::null()
            };

            {
                let mut w = writer_at(self.store, id.node_index(), slot);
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
                            if inherited {
                                applied_masks[wi] = u32::MAX;
                            }
                        } else {
                            skipped_words_mask |= bit;
                        }
                    } else if op.is_semantic_color() {
                        if (color_mask & bit) == 0 || (has_blocked && blocked[wi] != 0) {
                            skipped_words_mask |= bit;
                            continue;
                        }
                        let Some(sem_slot) = op.semantic_color_slot() else {
                            skipped_words_mask |= bit;
                            continue;
                        };
                        let pal = if !pal_ptr.is_null() {
                            // SAFETY: `pal_ptr` points either to `fallback_palette` or into
                            // `self.store.tokens`, which `writer_at` never mutates.
                            Some(unsafe { &*pal_ptr })
                        } else {
                            None
                        };
                        let sem_channel = if track_sem {
                            semantic_channel_for(desc, wi)
                        } else {
                            None
                        };
                        if let Some(resolved) = pal.and_then(|c| sem_slot.resolve(c)) {
                            let bits = u32::from_le_bytes([
                                resolved.r, resolved.g, resolved.b, resolved.a,
                            ]);
                            w.put(wi, 0, WordMask::ALL.raw(), bits);
                            if inherited {
                                applied_masks[wi] = u32::MAX;
                            }
                            if let Some(ch) = sem_channel
                                && set_binding_channel(&mut sem_bindings, ch, sem_slot)
                            {
                                sem_changed = true;
                            }
                        } else if let Some(ch) = sem_channel {
                            // Pre-palette semantic channel: bind in TokenTable and write default
                            // word (setting inherited word-0 explicit bit) so attaching a palette
                            // later resolves the bound color natively.
                            w.put(wi, 0, WordMask::ALL.raw(), desc.defaults[wi]);
                            if inherited {
                                applied_masks[wi] = u32::MAX;
                            }
                            if set_binding_channel(&mut sem_bindings, ch, sem_slot) {
                                sem_changed = true;
                            }
                        } else {
                            skipped_words_mask |= bit;
                        }
                    } else {
                        let eff_mask = if has_blocked {
                            op.clear_mask().raw() & !blocked[wi]
                        } else {
                            op.clear_mask().raw()
                        };
                        if eff_mask == 0 {
                            skipped_words_mask |= bit;
                            continue;
                        }
                        w.put(wi, 0, eff_mask, op.set_bits() & eff_mask);
                        if inherited {
                            applied_masks[wi] |= eff_mask;
                        }
                        if track_sem
                            && (existing_bindings.is_some() || sem_changed)
                            && eff_mask == WordMask::ALL.raw()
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
        }

        if sem_changed {
            self.set_semantic_colors(id, sem_bindings);
        }
    }

    /// Word-level diff-clear between `prev` and `next` (or full clear when `next` is `None`),
    /// restoring exact [`TableDesc::defaults`] for every dropped bit/word, clearing dropped
    /// inherited word-0 explicit bits, unbinding dropped semantic color channels in
    /// [`crate::TokenTable`], and detaches tables permitted by `can_detach` when completely unused.
    pub fn clear_row_patch_diff(
        &mut self,
        id: NodeId,
        prev: RowPatchView<'_>,
        next: Option<RowPatchView<'_>>,
        mut blocked_masks: Option<BlockedMasks<'_>>,
        mut can_detach: Option<&mut dyn FnMut(TableKey) -> bool>,
    ) {
        assert!(self.store.is_live(id), "NodeStore: write to dead node {id:?}");
        let existing_bindings = self.store.tokens.bindings(id);
        let mut sem_bindings = existing_bindings.unwrap_or(SemanticColorBindings::EMPTY);
        let mut sem_changed = false;
        let mut blocked = [0u32; MAX_TABLE_WORDS];
        let mut next_masks = [0u32; MAX_TABLE_WORDS];

        for prev_t in prev.tables() {
            let key = prev_t.key();
            let Some((slot, desc)) = crate::table::lookup_static(key) else {
                continue;
            };
            let words_len = desc.words().min(MAX_TABLE_WORDS);
            let str_mask = desc.str_words | (desc.str_words << 1);
            let res_mask = desc.resource_words;
            let inherited = desc.inherited;

            let next_t = next.and_then(|nv| nv.table_ops(key));
            let has_blocked = if let Some(ref mut cb) = blocked_masks {
                blocked[..words_len].fill(0);
                cb(key, &mut blocked);
                blocked[..words_len].iter().any(|&m| m != 0)
            } else {
                false
            };

            let track_sem = is_semantic_binding_table(key) && existing_bindings.is_some();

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
                continue;
            }

            if !self.store.has_slot(id, slot) {
                continue;
            }

            next_masks[..words_len].fill(0);
            if let Some(nt) = next_t {
                for op in nt.ops() {
                    let wi = op.word() as usize;
                    if wi < words_len {
                        next_masks[wi] |= op.clear_mask().raw();
                    }
                }
            }

            let mut w = writer_at(self.store, id.node_index(), slot);
            for op in prev_t.ops() {
                let wi = op.word() as usize;
                let bit = 1u32 << (wi & 31);
                if wi >= words_len || (str_mask & bit) != 0 {
                    continue;
                }
                let drop_mask = if has_blocked {
                    op.clear_mask().raw() & !next_masks[wi] & !blocked[wi]
                } else {
                    op.clear_mask().raw() & !next_masks[wi]
                };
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
