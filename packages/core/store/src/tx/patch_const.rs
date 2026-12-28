//! Trusted compile-time validated `ConstPackedStyle` fast paths (`apply_trusted_const_patch` and
//! fused single-pass two-pointer merge-join `switch_trusted_const_patch`).
//!
//! Unlike [`TxCore::apply_row_patch`] (which hardens untrusted wire patches with per-word
//! string/resource/color/explicit-bit validation), these entrypoints are called exclusively for
//! compile-time validated `ConstPackedStyle` word slices built by `ConstStyleBuilder` directly
//! from `NvTable` `const` metadata.

use nativeview_abi::table::{TableDesc, TableKey, MAX_TABLE_WORDS};
use nativeview_abi::{ColorRgba, Key64};

use crate::id::{NodeId, ResourceId};
use crate::row::patch::{RowPatchView, WordMask, WORD_OP_RESOURCE, WORD_OP_SCALAR};
use crate::row::RowWriter;
use crate::tokens::{SemanticColorBindings, SemanticColorSlot, SEMANTIC_COLOR_COUNT};

use super::patch::{is_semantic_binding_table, semantic_channel_for, set_binding_channel};
use super::{writer_at, TxCore};

#[derive(Clone, Copy)]
struct TableSection<'a> {
    key: TableKey,
    ops: &'a [u32],
}

#[derive(Clone, Copy)]
struct SectionCursor<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> SectionCursor<'a> {
    #[inline(always)]
    fn new(patch: RowPatchView<'a>) -> Self {
        let words = patch.raw_words();
        let remaining = words.first().copied().unwrap_or(0) as usize;
        Self {
            words,
            pos: 1,
            remaining,
        }
    }

    #[inline(always)]
    fn next_section(&mut self) -> Option<TableSection<'a>> {
        if self.remaining == 0 || self.pos + 3 > self.words.len() {
            return None;
        }
        let key = Key64::from_halves(self.words[self.pos], self.words[self.pos + 1]);
        let op_words = (self.words[self.pos + 2] as usize) * 3;
        let start = self.pos + 3;
        let end = start + op_words;
        self.pos = end;
        self.remaining -= 1;
        Some(TableSection {
            key,
            ops: &self.words[start..end],
        })
    }
}

#[inline(always)]
fn resolve_semantic_word(
    desc: &TableDesc,
    wi: usize,
    sem_slot: SemanticColorSlot,
    pal_ptr: *const [ColorRgba; SEMANTIC_COLOR_COUNT],
) -> u32 {
    if !pal_ptr.is_null() {
        // SAFETY: `pal_ptr` points into `self.store.tokens` or `fallback_palette` and is read-only.
        let pal = unsafe { &*pal_ptr };
        if let Some(resolved) = sem_slot.resolve(pal) {
            return u32::from_le_bytes([resolved.r, resolved.g, resolved.b, resolved.a]);
        }
    }
    desc.defaults[wi]
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn write_const_op(
    w: &mut RowWriter<'_>,
    desc: &TableDesc,
    inherited: bool,
    track_sem: bool,
    had_bindings: bool,
    pal_ptr: *const [ColorRgba; SEMANTIC_COLOR_COUNT],
    sem_bindings: &mut SemanticColorBindings,
    sem_changed: &mut bool,
    wf: u32,
    clear_mask: u32,
    set_bits: u32,
) {
    let wi = (wf & 0xFFFF) as usize;
    let kind = (wf >> 16) as u16;
    if inherited && wi == 0 {
        w.put_explicit_word(w.words()[0] | set_bits);
    } else if kind == WORD_OP_SCALAR {
        w.put(wi, 0, clear_mask, set_bits);
        if track_sem
            && (had_bindings || *sem_changed)
            && clear_mask == u32::MAX
            && let Some(ch) = semantic_channel_for(desc, wi)
            && set_binding_channel(sem_bindings, ch, SemanticColorSlot::NONE)
        {
            *sem_changed = true;
        }
    } else if kind == WORD_OP_RESOURCE {
        w.put_resource_id_wire(wi, ResourceId(set_bits));
    } else if let Some(sem_slot) = SemanticColorSlot::from_bound_raw(set_bits as u16) {
        let bits = resolve_semantic_word(desc, wi, sem_slot, pal_ptr);
        w.put(wi, 0, u32::MAX, bits);
        if track_sem
            && let Some(ch) = semantic_channel_for(desc, wi)
            && set_binding_channel(sem_bindings, ch, sem_slot)
        {
            *sem_changed = true;
        }
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn clear_const_op(
    w: &mut RowWriter<'_>,
    desc: &TableDesc,
    inherited: bool,
    track_sem: bool,
    had_bindings: bool,
    sem_bindings: &mut SemanticColorBindings,
    sem_changed: &mut bool,
    wf: u32,
    clear_mask: u32,
    set_bits: u32,
) {
    let wi = (wf & 0xFFFF) as usize;
    let kind = (wf >> 16) as u16;
    if inherited && wi == 0 {
        if set_bits != 0 {
            w.put_explicit_word(w.words()[0] & !set_bits);
        }
    } else if kind == WORD_OP_RESOURCE {
        w.put_resource_id_wire(wi, ResourceId::NONE);
    } else {
        let def_word = desc.defaults[wi];
        w.put(wi, 0, clear_mask, def_word & clear_mask);
        if track_sem
            && (had_bindings || *sem_changed)
            && clear_mask == u32::MAX
            && let Some(ch) = semantic_channel_for(desc, wi)
            && set_binding_channel(sem_bindings, ch, SemanticColorSlot::NONE)
        {
            *sem_changed = true;
        }
    }
}

impl TxCore<'_> {
    /// Applies a compile-time validated `ConstPackedStyle` patch onto live node `id` in a single
    /// pass (zero wire-validation overhead, zero stack mask zeroing, direct word-0 explicit OR,
    /// and full `TokenTable` semantic binding/unbinding parity including pre-palette binding).
    #[inline]
    pub fn apply_trusted_const_patch(
        &mut self,
        id: NodeId,
        patch: RowPatchView<'_>,
        has_semantic_colors: bool,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    ) {
        crate::CONST_PATCH_WITNESS.mark();
        assert!(self.store.is_live(id), "NodeStore: write to dead node {id:?}");
        let pal_ptr: *const [ColorRgba; SEMANTIC_COLOR_COUNT] = if has_semantic_colors {
            fallback_palette
                .map(|p| p as *const _)
                .or_else(|| {
                    self.store
                        .resolve_node_palette(id)
                        .map(|p| &p.colors as *const _)
                })
                .unwrap_or(core::ptr::null())
        } else {
            core::ptr::null()
        };
        let existing_bindings = self.store.tokens.bindings(id);
        let had_bindings = existing_bindings.is_some();
        let mut sem_bindings = existing_bindings.unwrap_or(SemanticColorBindings::EMPTY);
        let mut sem_changed = false;

        let mut cursor = SectionCursor::new(patch);
        while let Some(sec) = cursor.next_section() {
            let Some((slot, desc)) = crate::table::lookup_static(sec.key) else {
                continue;
            };
            let inherited = desc.inherited;
            let track_sem = is_semantic_binding_table(sec.key);
            let mut w = writer_at(self.store, id.node_index(), slot);
            for chunk in sec.ops.as_chunks::<3>().0 {
                write_const_op(
                    &mut w,
                    desc,
                    inherited,
                    track_sem,
                    had_bindings,
                    pal_ptr,
                    &mut sem_bindings,
                    &mut sem_changed,
                    chunk[0],
                    chunk[1],
                    chunk[2],
                );
            }
        }

        if sem_changed {
            self.set_semantic_colors(id, sem_bindings);
        }
    }

    /// Fused single-pass two-pointer merge-join switch from compile-time validated `prev` to
    /// `next` (unmasked fast path). Acquires `writer_at` at most once per table, skips clearing
    /// words overwritten by `next`, combines partial bitfield drop+set into one `w.put`, and
    /// commits `TokenTable` bindings at most once.
    pub fn switch_trusted_const_patch(
        &mut self,
        id: NodeId,
        prev: RowPatchView<'_>,
        next: RowPatchView<'_>,
        next_has_semantic: bool,
        fallback_palette: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        can_detach: &mut dyn FnMut(TableKey) -> bool,
    ) {
        crate::CONST_PATCH_WITNESS.mark();
        assert!(self.store.is_live(id), "NodeStore: write to dead node {id:?}");
        let pal_ptr: *const [ColorRgba; SEMANTIC_COLOR_COUNT] = if next_has_semantic {
            fallback_palette
                .map(|p| p as *const _)
                .or_else(|| {
                    self.store
                        .resolve_node_palette(id)
                        .map(|p| &p.colors as *const _)
                })
                .unwrap_or(core::ptr::null())
        } else {
            core::ptr::null()
        };
        let existing_bindings = self.store.tokens.bindings(id);
        let had_bindings = existing_bindings.is_some();
        let mut sem_bindings = existing_bindings.unwrap_or(SemanticColorBindings::EMPTY);
        let mut sem_changed = false;

        let mut prev_cur = SectionCursor::new(prev);
        let mut next_cur = SectionCursor::new(next);
        let mut p_opt = prev_cur.next_section();
        let mut n_opt = next_cur.next_section();

        loop {
            match (p_opt, n_opt) {
                (None, None) => break,
                (Some(p_sec), None) => {
                    self.drop_const_section(
                        id,
                        p_sec,
                        had_bindings,
                        &mut sem_bindings,
                        &mut sem_changed,
                        can_detach,
                    );
                    p_opt = prev_cur.next_section();
                }
                (None, Some(n_sec)) => {
                    self.apply_const_section(
                        id,
                        n_sec,
                        had_bindings,
                        pal_ptr,
                        &mut sem_bindings,
                        &mut sem_changed,
                    );
                    n_opt = next_cur.next_section();
                }
                (Some(p_sec), Some(n_sec)) => {
                    if p_sec.key.0 < n_sec.key.0 {
                        self.drop_const_section(
                            id,
                            p_sec,
                            had_bindings,
                            &mut sem_bindings,
                            &mut sem_changed,
                            can_detach,
                        );
                        p_opt = prev_cur.next_section();
                    } else if n_sec.key.0 < p_sec.key.0 {
                        self.apply_const_section(
                            id,
                            n_sec,
                            had_bindings,
                            pal_ptr,
                            &mut sem_bindings,
                            &mut sem_changed,
                        );
                        n_opt = next_cur.next_section();
                    } else {
                        self.merge_const_section(
                            id,
                            p_sec,
                            n_sec,
                            had_bindings,
                            pal_ptr,
                            &mut sem_bindings,
                            &mut sem_changed,
                        );
                        p_opt = prev_cur.next_section();
                        n_opt = next_cur.next_section();
                    }
                }
            }
        }

        if sem_changed {
            self.set_semantic_colors(id, sem_bindings);
        }
    }

    #[inline]
    fn apply_const_section(
        &mut self,
        id: NodeId,
        sec: TableSection<'_>,
        had_bindings: bool,
        pal_ptr: *const [ColorRgba; SEMANTIC_COLOR_COUNT],
        sem_bindings: &mut SemanticColorBindings,
        sem_changed: &mut bool,
    ) {
        let Some((slot, desc)) = crate::table::lookup_static(sec.key) else {
            return;
        };
        let inherited = desc.inherited;
        let track_sem = is_semantic_binding_table(sec.key);
        let mut w = writer_at(self.store, id.node_index(), slot);
        for chunk in sec.ops.as_chunks::<3>().0 {
            write_const_op(
                &mut w,
                desc,
                inherited,
                track_sem,
                had_bindings,
                pal_ptr,
                sem_bindings,
                sem_changed,
                chunk[0],
                chunk[1],
                chunk[2],
            );
        }
    }

    #[inline]
    fn drop_const_section(
        &mut self,
        id: NodeId,
        sec: TableSection<'_>,
        had_bindings: bool,
        sem_bindings: &mut SemanticColorBindings,
        sem_changed: &mut bool,
        can_detach: &mut dyn FnMut(TableKey) -> bool,
    ) {
        let Some((slot, desc)) = crate::table::lookup_static(sec.key) else {
            return;
        };
        let inherited = desc.inherited;
        let track_sem = is_semantic_binding_table(sec.key);
        if can_detach(sec.key) {
            if track_sem && (had_bindings || *sem_changed) {
                for chunk in sec.ops.as_chunks::<3>().0 {
                    let wi = (chunk[0] & 0xFFFF) as usize;
                    if !(inherited && wi == 0)
                        && chunk[1] == u32::MAX
                        && let Some(ch) = semantic_channel_for(desc, wi)
                        && set_binding_channel(sem_bindings, ch, SemanticColorSlot::NONE)
                    {
                        *sem_changed = true;
                    }
                }
            }
            self.detach_slot(id, slot);
            return;
        }
        if !self.store.has_slot(id, slot) {
            return;
        }
        let mut w = writer_at(self.store, id.node_index(), slot);
        for chunk in sec.ops.as_chunks::<3>().0 {
            clear_const_op(
                &mut w,
                desc,
                inherited,
                track_sem,
                had_bindings,
                sem_bindings,
                sem_changed,
                chunk[0],
                chunk[1],
                chunk[2],
            );
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn merge_const_section(
        &mut self,
        id: NodeId,
        p_sec: TableSection<'_>,
        n_sec: TableSection<'_>,
        had_bindings: bool,
        pal_ptr: *const [ColorRgba; SEMANTIC_COLOR_COUNT],
        sem_bindings: &mut SemanticColorBindings,
        sem_changed: &mut bool,
    ) {
        let Some((slot, desc)) = crate::table::lookup_static(n_sec.key) else {
            return;
        };
        let inherited = desc.inherited;
        let track_sem = is_semantic_binding_table(n_sec.key);
        let mut w = writer_at(self.store, id.node_index(), slot);

        let p_ops = p_sec.ops;
        let n_ops = n_sec.ops;
        let (mut pi, mut ni) = (0usize, 0usize);

        while pi < p_ops.len() && ni < n_ops.len() {
            let p_wf = p_ops[pi];
            let n_wf = n_ops[ni];
            let p_w = (p_wf & 0xFFFF) as usize;
            let n_w = (n_wf & 0xFFFF) as usize;

            if p_w < n_w {
                clear_const_op(
                    &mut w,
                    desc,
                    inherited,
                    track_sem,
                    had_bindings,
                    sem_bindings,
                    sem_changed,
                    p_wf,
                    p_ops[pi + 1],
                    p_ops[pi + 2],
                );
                pi += 3;
            } else if n_w < p_w {
                write_const_op(
                    &mut w,
                    desc,
                    inherited,
                    track_sem,
                    had_bindings,
                    pal_ptr,
                    sem_bindings,
                    sem_changed,
                    n_wf,
                    n_ops[ni + 1],
                    n_ops[ni + 2],
                );
                ni += 3;
            } else {
                let p_clear = p_ops[pi + 1];
                let p_set = p_ops[pi + 2];
                let n_clear = n_ops[ni + 1];
                let n_set = n_ops[ni + 2];
                if inherited && p_w == 0 {
                    let drop_explicit = p_set & !n_set;
                    let merged = (w.words()[0] & !drop_explicit) | n_set;
                    w.put_explicit_word(merged);
                } else if n_clear == u32::MAX {
                    // Full-word overwrite: skip clearing `prev` and write `next` directly.
                    write_const_op(
                        &mut w,
                        desc,
                        inherited,
                        track_sem,
                        had_bindings,
                        pal_ptr,
                        sem_bindings,
                        sem_changed,
                        n_wf,
                        n_clear,
                        n_set,
                    );
                } else {
                    // Partial bitfield word touched by both `prev` and `next`: fuse into one write!
                    let drop_mask = p_clear & !n_clear;
                    let combined_mask = drop_mask | n_clear;
                    let combined_bits = (desc.defaults[p_w] & drop_mask) | n_set;
                    w.put(p_w, 0, combined_mask, combined_bits);
                }
                pi += 3;
                ni += 3;
            }
        }

        while pi < p_ops.len() {
            clear_const_op(
                &mut w,
                desc,
                inherited,
                track_sem,
                had_bindings,
                sem_bindings,
                sem_changed,
                p_ops[pi],
                p_ops[pi + 1],
                p_ops[pi + 2],
            );
            pi += 3;
        }
        while ni < n_ops.len() {
            write_const_op(
                &mut w,
                desc,
                inherited,
                track_sem,
                had_bindings,
                pal_ptr,
                sem_bindings,
                sem_changed,
                n_ops[ni],
                n_ops[ni + 1],
                n_ops[ni + 2],
            );
            ni += 3;
        }
    }
}

#[allow(dead_code)]
const _: () = {
    let _ = MAX_TABLE_WORDS;
    let _ = WordMask::ALL;
};
