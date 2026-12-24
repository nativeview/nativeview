//! Backing arenas ([`ChunkArenas`]) and amortized compaction for retained node-local paint ops.

use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::ResolvedBoxBorders;

use crate::paragraph_arena::SceneParagraph;

use super::{LocalPaintOp, NodeChunkMeta};

/// Contiguous backing arenas for all retained node-local paint ops, strings, gradients,
/// shapes, resolved box borders, and pooled multi-run paragraphs, with amortized compaction.
#[derive(Debug, Clone, Default)]
pub struct ChunkArenas {
    /// Flat arena holding all node-local shadow and body [`LocalPaintOp`] slices.
    pub ops: Vec<LocalPaintOp>,
    /// Reusable scratch buffer for emitting one chunk's ops before committing in-place or appending.
    pub(crate) ops_scratch: Vec<LocalPaintOp>,
    /// Concatenated UTF-8 arena referenced by [`LocalPaintOp::DrawText`].
    pub str_arena: String,
    /// Arena of optional gradient fills referenced by [`LocalPaintOp::FillRoundedRectGradient`].
    pub grad_arena: Vec<Option<BackgroundFill>>,
    /// Arena of optional box shapes referenced by [`LocalPaintOp::FillShape`], `FillShapeGradient`,
    /// `StrokeShape`, `StrokeBoxBorders`, `DrawFocusRing`, and `DrawShapeShadow`.
    pub shape_arena: Vec<Option<BoxShape>>,
    /// Arena of optional [`ResolvedBoxBorders`] referenced by [`LocalPaintOp::StrokeBoxBorders`]
    /// and [`LocalPaintOp::DrawFocusRing`].
    pub box_borders_arena: Vec<Option<ResolvedBoxBorders>>,
    /// Free list of recyclable indices into `self.box_borders_arena` (keeps steady-state
    /// focus/hover ring toggles at 0 heap allocations).
    pub box_borders_free: Vec<u32>,
    /// Pooled multi-run [`SceneParagraph`] snapshots referenced by [`LocalPaintOp::DrawParagraph`].
    pub paragraphs: Vec<SceneParagraph>,
    /// Free list of recyclable indices into `self.paragraphs`.
    pub paragraph_free: Vec<u32>,
    /// Count of retired ops awaiting compaction.
    pub dead_ops: usize,
    /// Count of retired UTF-8 bytes in `str_arena` awaiting compaction.
    pub dead_str_bytes: usize,
    /// Count of retired gradient slots in `grad_arena` awaiting compaction.
    pub dead_grads: usize,
    /// Count of retired shape slots in `shape_arena` awaiting compaction.
    pub dead_shapes: usize,
    /// Count of retired box-border slots in `box_borders_arena` awaiting compaction.
    pub dead_box_borders: usize,
    /// Current count of live ops referenced by live chunks.
    pub live_op_count: usize,
    /// Cumulative number of arena compactions performed.
    pub compactions: u64,
}

impl ChunkArenas {
    /// Clears all arena contents and dead counters while retaining allocated capacities.
    pub fn clear(&mut self) {
        self.ops.clear();
        self.ops_scratch.clear();
        self.str_arena.clear();
        self.grad_arena.clear();
        self.shape_arena.clear();
        self.box_borders_arena.clear();
        self.box_borders_free.clear();
        self.paragraphs.clear();
        self.paragraph_free.clear();
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.dead_shapes = 0;
        self.dead_box_borders = 0;
        self.live_op_count = 0;
    }

    /// Allocates or reuses a slot index in [`Self::paragraphs`].
    #[inline]
    pub fn alloc_paragraph_slot(&mut self) -> u32 {
        if let Some(reused) = self.paragraph_free.pop() {
            reused
        } else {
            let slot = self.paragraphs.len() as u32;
            self.paragraphs.push(SceneParagraph::default());
            slot
        }
    }

    /// Returns the pooled [`SceneParagraph`] at `slot`, or `None` if out of bounds.
    #[inline]
    pub fn paragraph(&self, slot: u32) -> Option<&SceneParagraph> {
        self.paragraphs.get(slot as usize)
    }

    /// Appends `s` to [`Self::str_arena`] and returns its `(offset, byte_len)` span.
    #[inline]
    pub fn push_str(&mut self, s: &str) -> (u32, u32) {
        let off = self.str_arena.len() as u32;
        self.str_arena.push_str(s);
        (off, s.len() as u32)
    }

    /// Borrows the UTF-8 slice `(off, len)` from [`Self::str_arena`] (`""` if out of bounds).
    #[inline]
    pub fn str_slice(&self, off: u32, len: u32) -> &str {
        let start = off as usize;
        let end = start.saturating_add(len as usize);
        self.str_arena.get(start..end).unwrap_or("")
    }

    /// Appends a [`BackgroundFill`] gradient to [`Self::grad_arena`] and returns its index.
    #[inline]
    pub fn push_gradient(&mut self, fill: BackgroundFill) -> u32 {
        let idx = self.grad_arena.len() as u32;
        self.grad_arena.push(Some(fill));
        idx
    }

    /// Returns the [`BackgroundFill`] at `idx`, or `None` if absent or retired.
    #[inline]
    pub fn gradient(&self, idx: u32) -> Option<&BackgroundFill> {
        self.grad_arena.get(idx as usize).and_then(Option::as_ref)
    }

    /// Appends a [`BoxShape`] to [`Self::shape_arena`] and returns its index.
    #[inline]
    pub fn push_shape(&mut self, shape: BoxShape) -> u32 {
        let idx = self.shape_arena.len() as u32;
        self.shape_arena.push(Some(shape));
        idx
    }

    /// Returns the [`BoxShape`] at `idx`, or `None` if absent or retired.
    #[inline]
    pub fn shape(&self, idx: u32) -> Option<&BoxShape> {
        self.shape_arena.get(idx as usize).and_then(Option::as_ref)
    }

    /// Appends or reuses a [`ResolvedBoxBorders`] slot in [`Self::box_borders_arena`] and returns
    /// its index (0 heap allocations in steady state once slots are recycled).
    #[inline]
    pub fn push_box_borders(&mut self, borders: ResolvedBoxBorders) -> u32 {
        if let Some(idx) = self.box_borders_free.pop() {
            self.box_borders_arena[idx as usize] = Some(borders);
            self.dead_box_borders = self.dead_box_borders.saturating_sub(1);
            return idx;
        }
        let idx = self.box_borders_arena.len() as u32;
        self.box_borders_arena.push(Some(borders));
        idx
    }

    /// Returns the [`ResolvedBoxBorders`] at `idx`, or `None` if absent or retired.
    #[inline]
    pub fn box_borders(&self, idx: u32) -> Option<&ResolvedBoxBorders> {
        self.box_borders_arena.get(idx as usize).and_then(Option::as_ref)
    }

    /// Returns the shadow op slice belonging to `meta`.
    #[inline]
    pub fn shadow_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.shadow_start as usize;
        let end = start.saturating_add(meta.shadow_len.as_usize());
        self.ops.get(start..end).unwrap_or(&[])
    }

    /// Returns the full body op slice (including any trailing ring/outline ops) belonging to `meta`.
    #[inline]
    pub fn op_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let end = start.saturating_add(meta.op_len.as_usize());
        self.ops.get(start..end).unwrap_or(&[])
    }

    /// All non-trailing body ops (`op_bg_slice` + `op_fg_slice_body`).
    #[inline]
    pub fn op_slice_body(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let end = start.saturating_add(meta.body_op_len() as usize);
        self.ops.get(start..end).unwrap_or(&[])
    }

    /// Step 1 / Step 3 decoration slice (`background`, `image`, `inset shadow`, `border`).
    #[inline]
    pub fn op_bg_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let fg = (meta.fg_op_offset as usize).min(meta.body_op_len() as usize);
        self.ops.get(start..start.saturating_add(fg)).unwrap_or(&[])
    }

    /// Step 7 foreground slice (`TextContent`, foreground `Plugin`s) including trailing ring/outline.
    #[inline]
    pub fn op_fg_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let fg = (meta.fg_op_offset as usize).min(meta.body_op_len() as usize);
        let end = start.saturating_add(meta.op_len.as_usize());
        self.ops.get(start.saturating_add(fg)..end).unwrap_or(&[])
    }

    /// Step 7 foreground slice excluding trailing post-children ring/outline ops.
    #[inline]
    pub fn op_fg_slice_body(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let body = meta.body_op_len() as usize;
        let fg = (meta.fg_op_offset as usize).min(body);
        self.ops.get(start.saturating_add(fg)..start.saturating_add(body)).unwrap_or(&[])
    }

    /// Trailing post-children focus ring and/or CSS outline ops (0..=2 ops: ring then outline).
    #[inline]
    pub fn op_trailing(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let count = meta.trailing_op_count() as usize;
        if count == 0 {
            return &[];
        }
        let start = (meta.op_start as usize).saturating_add(meta.body_op_len() as usize);
        let end = start.saturating_add(count);
        self.ops.get(start..end).unwrap_or(&[])
    }

    /// Trailing post-children CSS outline stroke op, if any.
    #[inline]
    pub fn op_outline(&self, meta: &NodeChunkMeta) -> Option<LocalPaintOp> {
        if !meta.has_outline() {
            return None;
        }
        // Outline is always the very last op in the trailing slice (after any focus ring).
        self.op_trailing(meta).last().copied()
    }

    /// Accounts for the ops, strings, gradients, shapes, and box borders freed when replacing or
    /// deleting a chunk's ops.
    pub fn retire_chunk_ops(&mut self, meta: &mut NodeChunkMeta) {
        let sh_range = meta.shadow_start as usize
            ..(meta.shadow_start as usize).saturating_add(meta.shadow_len.as_usize());
        let op_range = meta.op_start as usize
            ..(meta.op_start as usize).saturating_add(meta.op_len.as_usize());
        let total_ops = meta.shadow_len.as_usize() + meta.op_len.as_usize();
        if total_ops > 0 {
            for range in [sh_range, op_range] {
                if let Some(slice) = self.ops.get(range) {
                    for op in slice {
                        match *op {
                            LocalPaintOp::DrawText { str_len, .. } => {
                                self.dead_str_bytes += str_len as usize;
                            }
                            LocalPaintOp::DrawParagraph { para_slot, .. } => {
                                if (para_slot as usize) < self.paragraphs.len() {
                                    self.paragraph_free.push(para_slot);
                                }
                            }
                            LocalPaintOp::FillRoundedRectGradient { gradient_idx, .. } => {
                                if let Some(slot) = self.grad_arena.get_mut(gradient_idx as usize) {
                                    *slot = None;
                                }
                                self.dead_grads += 1;
                            }
                            LocalPaintOp::FillShapeGradient { shape_idx, gradient_idx, .. } => {
                                if let Some(slot) = self.grad_arena.get_mut(gradient_idx as usize) {
                                    *slot = None;
                                }
                                self.dead_grads += 1;
                                retire_slot(&mut self.shape_arena, &mut self.dead_shapes, shape_idx);
                            }
                            LocalPaintOp::FillShape { shape_idx, .. }
                            | LocalPaintOp::StrokeShape { shape_idx, .. }
                            | LocalPaintOp::DrawShapeShadow { shape_idx, .. } => {
                                retire_slot(&mut self.shape_arena, &mut self.dead_shapes, shape_idx);
                            }
                            LocalPaintOp::StrokeBoxBorders { borders_idx, shape_idx, .. }
                            | LocalPaintOp::DrawFocusRing { borders_idx, shape_idx, .. } => {
                                if let Some(slot) =
                                    self.box_borders_arena.get_mut(borders_idx as usize)
                                    && slot.take().is_some()
                                {
                                    self.dead_box_borders += 1;
                                    self.box_borders_free.push(borders_idx);
                                }
                                if shape_idx != u32::MAX {
                                    retire_slot(
                                        &mut self.shape_arena,
                                        &mut self.dead_shapes,
                                        shape_idx,
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            self.dead_ops += total_ops;
            self.live_op_count = self.live_op_count.saturating_sub(total_ops);
        }
        meta.clear_ops();
    }

    /// Compacts dead spans in-place once dead usage exceeds 50% and a minimum floor, keeping
    /// arena memory strictly bounded under sustained paint/text churn.
    pub fn maybe_compact(&mut self, chunks: &mut [NodeChunkMeta]) {
        let compact_ops = self.dead_ops >= 256 && self.dead_ops * 2 >= self.ops.len();
        let compact_str =
            self.dead_str_bytes >= 4096 && self.dead_str_bytes * 2 >= self.str_arena.len();
        let compact_grad = self.dead_grads >= 64 && self.dead_grads * 2 >= self.grad_arena.len();
        let compact_shape = self.dead_shapes >= 64 && self.dead_shapes * 2 >= self.shape_arena.len();
        let compact_bb = self.dead_box_borders >= 64
            && self.dead_box_borders * 2 >= self.box_borders_arena.len();

        if !(compact_ops || compact_str || compact_grad || compact_shape || compact_bb) {
            return;
        }
        self.compactions = self.compactions.wrapping_add(1);

        let mut new_ops = Vec::with_capacity(self.live_op_count);
        let mut new_str =
            String::with_capacity(self.str_arena.len().saturating_sub(self.dead_str_bytes));
        let mut new_grads =
            Vec::with_capacity(self.grad_arena.len().saturating_sub(self.dead_grads));
        let mut new_shapes =
            Vec::with_capacity(self.shape_arena.len().saturating_sub(self.dead_shapes));
        let mut new_bb = Vec::with_capacity(
            self.box_borders_arena.len().saturating_sub(self.dead_box_borders),
        );

        let move_grad = |grad_arena: &mut Vec<Option<BackgroundFill>>,
                         new_grads: &mut Vec<Option<BackgroundFill>>,
                         idx: u32|
         -> u32 {
            if let Some(slot) = grad_arena.get_mut(idx as usize)
                && let Some(g) = slot.take()
            {
                let next = new_grads.len() as u32;
                new_grads.push(Some(g));
                next
            } else {
                u32::MAX
            }
        };
        let mut shape_memo = (u32::MAX, u32::MAX);
        let mut bb_memo = (u32::MAX, u32::MAX);

        for meta in chunks.iter_mut() {
            if !meta.is_live() {
                meta.clear_ops();
                continue;
            }
            let sh_start = new_ops.len() as u32;
            let old_sh_s = meta.shadow_start as usize;
            let old_sh_e = old_sh_s.saturating_add(meta.shadow_len.as_usize());
            if let Some(slice) = self.ops.get(old_sh_s..old_sh_e) {
                for &op in slice {
                    let rewritten = match op {
                        LocalPaintOp::DrawShapeShadow {
                            shape_idx,
                            offset_x,
                            offset_y,
                            blur_radius,
                            spread_radius,
                            color,
                            border_width,
                            inset,
                        } => LocalPaintOp::DrawShapeShadow {
                            shape_idx: move_shared_slot(
                                &mut self.shape_arena,
                                &mut new_shapes,
                                &mut shape_memo,
                                shape_idx,
                            ),
                            offset_x,
                            offset_y,
                            blur_radius,
                            spread_radius,
                            color,
                            border_width,
                            inset,
                        },
                        other => other,
                    };
                    new_ops.push(rewritten);
                }
            }
            meta.shadow_start = sh_start;

            let op_start = new_ops.len() as u32;
            let old_op_s = meta.op_start as usize;
            let old_op_e = old_op_s.saturating_add(meta.op_len.as_usize());
            if let Some(slice) = self.ops.get(old_op_s..old_op_e) {
                for &op in slice {
                    let rewritten = match op {
                        LocalPaintOp::DrawText {
                            local_rect,
                            str_off,
                            str_len,
                            font_size,
                            font_weight,
                            text_align,
                            color,
                        } => {
                            let text = self.str_slice(str_off, str_len);
                            let off = new_str.len() as u32;
                            new_str.push_str(text);
                            LocalPaintOp::DrawText {
                                local_rect,
                                str_off: off,
                                str_len: text.len() as u32,
                                font_size,
                                font_weight,
                                text_align,
                                color,
                            }
                        }
                        LocalPaintOp::FillRoundedRectGradient {
                            local_rect,
                            radius,
                            gradient_idx,
                            corner_curve,
                        } => LocalPaintOp::FillRoundedRectGradient {
                            local_rect,
                            radius,
                            gradient_idx: move_grad(
                                &mut self.grad_arena,
                                &mut new_grads,
                                gradient_idx,
                            ),
                            corner_curve,
                        },
                        LocalPaintOp::FillShape { local_rect, shape_idx, color } => {
                            LocalPaintOp::FillShape {
                                local_rect,
                                shape_idx: move_shared_slot(
                                    &mut self.shape_arena,
                                    &mut new_shapes,
                                    &mut shape_memo,
                                    shape_idx,
                                ),
                                color,
                            }
                        }
                        LocalPaintOp::FillShapeGradient { local_rect, shape_idx, gradient_idx } => {
                            LocalPaintOp::FillShapeGradient {
                                local_rect,
                                shape_idx: move_shared_slot(
                                    &mut self.shape_arena,
                                    &mut new_shapes,
                                    &mut shape_memo,
                                    shape_idx,
                                ),
                                gradient_idx: move_grad(
                                    &mut self.grad_arena,
                                    &mut new_grads,
                                    gradient_idx,
                                ),
                            }
                        }
                        LocalPaintOp::StrokeShape {
                            local_rect,
                            shape_idx,
                            width,
                            inset_px,
                            color,
                            border_style,
                        } => LocalPaintOp::StrokeShape {
                            local_rect,
                            shape_idx: move_shared_slot(
                                &mut self.shape_arena,
                                &mut new_shapes,
                                &mut shape_memo,
                                shape_idx,
                            ),
                            width,
                            inset_px,
                            color,
                            border_style,
                        },
                        LocalPaintOp::StrokeBoxBorders {
                            local_rect,
                            radius,
                            borders_idx,
                            shape_idx,
                            corner_curve,
                        } => LocalPaintOp::StrokeBoxBorders {
                            local_rect,
                            radius,
                            borders_idx: move_shared_slot(
                                &mut self.box_borders_arena,
                                &mut new_bb,
                                &mut bb_memo,
                                borders_idx,
                            ),
                            shape_idx: if shape_idx == u32::MAX {
                                u32::MAX
                            } else {
                                move_shared_slot(
                                    &mut self.shape_arena,
                                    &mut new_shapes,
                                    &mut shape_memo,
                                    shape_idx,
                                )
                            },
                            corner_curve,
                        },
                        LocalPaintOp::DrawFocusRing {
                            local_rect,
                            radius,
                            borders_idx,
                            shape_idx,
                            corner_curve,
                        } => LocalPaintOp::DrawFocusRing {
                            local_rect,
                            radius,
                            borders_idx: move_shared_slot(
                                &mut self.box_borders_arena,
                                &mut new_bb,
                                &mut bb_memo,
                                borders_idx,
                            ),
                            shape_idx: if shape_idx == u32::MAX {
                                u32::MAX
                            } else {
                                move_shared_slot(
                                    &mut self.shape_arena,
                                    &mut new_shapes,
                                    &mut shape_memo,
                                    shape_idx,
                                )
                            },
                            corner_curve,
                        },
                        LocalPaintOp::DrawShapeShadow {
                            shape_idx,
                            offset_x,
                            offset_y,
                            blur_radius,
                            spread_radius,
                            color,
                            border_width,
                            inset,
                        } => LocalPaintOp::DrawShapeShadow {
                            shape_idx: move_shared_slot(
                                &mut self.shape_arena,
                                &mut new_shapes,
                                &mut shape_memo,
                                shape_idx,
                            ),
                            offset_x,
                            offset_y,
                            blur_radius,
                            spread_radius,
                            color,
                            border_width,
                            inset,
                        },
                        other => other,
                    };
                    new_ops.push(rewritten);
                }
            }
            meta.op_start = op_start;
            meta.op_cap = u16::try_from(meta.shadow_len.get().saturating_add(meta.op_len.get()))
                .unwrap_or(u16::MAX);
        }

        self.ops = new_ops;
        self.str_arena = new_str;
        self.grad_arena = new_grads;
        self.shape_arena = new_shapes;
        self.box_borders_arena = new_bb;
        self.box_borders_free.clear();
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.dead_shapes = 0;
        self.dead_box_borders = 0;
        self.live_op_count = self.ops.len();
    }
}

#[inline]
fn move_shared_slot<T>(
    src: &mut [Option<T>],
    dst: &mut Vec<Option<T>>,
    memo: &mut (u32, u32),
    idx: u32,
) -> u32 {
    if memo.0 == idx {
        return memo.1;
    }
    if let Some(slot) = src.get_mut(idx as usize)
        && let Some(val) = slot.take()
    {
        let next = dst.len() as u32;
        dst.push(Some(val));
        *memo = (idx, next);
        next
    } else {
        u32::MAX
    }
}

#[inline]
fn retire_slot<T>(arena: &mut [Option<T>], dead_count: &mut usize, idx: u32) {
    if let Some(slot) = arena.get_mut(idx as usize)
        && slot.take().is_some()
    {
        *dead_count += 1;
    }
}
