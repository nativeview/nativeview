//! Node-local paint op chunks and flat string/gradient/child arenas with amortized compaction.
//!
//! All [`LocalPaintOp`] rects are stored in node-local coordinates relative to `(0, 0)` of the
//! node's own `base_rect`, so scrolling ancestors, moving siblings, or animating transforms and
//! opacity never re-emit any paint op.

mod op;

pub use op::{LocalPaintOp, OpCount, ResolvedChunkText};

use nativeview_store::NodeId;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{Display, Position};

use crate::paragraph_arena::SceneParagraph;
use crate::property_tree::ChunkIdx;

pub(crate) const CHUNK_LIVE: u16 = 1 << 0;
pub(crate) const CHUNK_IS_REAL_SC: u16 = 1 << 1;
const CHUNK_POS_DISP_SHIFT: u16 = 2;
const CHUNK_POS_DISP_MASK: u16 = 0x7F;
pub(crate) const CHUNK_HAS_TEXT_SPLIT: u16 = 1 << 9;
pub(crate) const CHUNK_HAS_OUTLINE: u16 = 1 << 10;
pub(crate) const CHUNK_IS_RTL: u16 = 1 << 11;
pub(crate) const CHUNK_IS_DARK_COLOR_SCHEME: u16 = 1 << 12;

/// Per-node retained chunk header (strictly `Copy` POD, <= 64 B single cache line, zero heap fields).
///
/// Parallel transform, clip, and effect nodes live at the same [`ChunkIdx`] in `PropertyTrees`.
#[derive(Debug, Clone, Copy)]
pub struct NodeChunkMeta {
    /// Owning `NodeStore` node identifier.
    pub node_id: NodeId,
    /// Parent chunk index (`ChunkIdx::NONE` for the root chunk).
    pub parent_chunk: ChunkIdx,
    /// Start index of shadow ops in [`ChunkArenas::ops`].
    pub shadow_start: u32,
    /// Number of shadow ops starting at `shadow_start`.
    pub shadow_len: OpCount,
    /// Start index of body ops in [`ChunkArenas::ops`].
    pub op_start: u32,
    /// Number of body ops (including any trailing outline op) starting at `op_start`.
    pub op_len: OpCount,
    /// Last plugin invalidation epoch emitted for this node.
    pub plugin_epoch: u64,
    /// `xxh64` digest of inherited typography, visibility, and direction propagated to children.
    pub child_inherit_hash: u64,
    /// Resolved typography values cached for incremental repaint pruning.
    pub resolved_text: ResolvedChunkText,
    /// Offset within `op_slice` where foreground ops (`TextContent`/`Plugin`) begin,
    /// separating CSS 2.1 Appendix E Step 1/3 background/border from Step 7 foreground.
    pub fg_op_offset: u16,
    /// Packed `CHUNK_*` flags plus encoded `(Position, Display)` bits.
    pub flags: u16,
    /// Contiguous capacity (shadow + body ops) reserved at `shadow_start` in `ChunkArenas::ops`
    /// so asymmetric state-rule toggles (e.g. borderless <-> bordered `:drag-over`) reuse the
    /// slot in-place with zero arena growth or compaction.
    pub op_cap: u16,
}

impl Default for NodeChunkMeta {
    fn default() -> Self {
        Self {
            node_id: NodeId::NULL,
            parent_chunk: ChunkIdx::NONE,
            shadow_start: 0,
            shadow_len: OpCount::ZERO,
            op_start: 0,
            op_len: OpCount::ZERO,
            plugin_epoch: 0,
            child_inherit_hash: 0,
            resolved_text: ResolvedChunkText::default(),
            fg_op_offset: 0,
            flags: 0,
            op_cap: 0,
        }
    }
}

impl NodeChunkMeta {
    /// Clears all op-arena offsets, lengths, and reserved capacity together so no reset path
    /// (retire, compaction, or `force_reemit_all`) can leave a stale `op_cap` aliasing slot 0.
    #[inline]
    pub fn clear_ops(&mut self) {
        self.shadow_start = 0;
        self.shadow_len = OpCount::ZERO;
        self.op_start = 0;
        self.op_len = OpCount::ZERO;
        self.fg_op_offset = 0;
        self.op_cap = 0;
        self.flags &= !CHUNK_HAS_OUTLINE;
    }

    /// Returns `true` if this chunk ends with a post-children CSS outline op.
    #[inline]
    pub const fn has_outline(&self) -> bool {
        (self.flags & CHUNK_HAS_OUTLINE) != 0
    }

    /// Sets or clears the trailing CSS outline marker flag.
    #[inline]
    pub fn set_has_outline(&mut self, v: bool) {
        if v {
            self.flags |= CHUNK_HAS_OUTLINE;
        } else {
            self.flags &= !CHUNK_HAS_OUTLINE;
        }
    }

    /// Number of non-outline ops (`background`/`border`/`text`/`plugins`); when `has_outline()` is
    /// `true`, the trailing op at `op_start + body_op_len()` is the post-children outline stroke.
    #[inline]
    pub const fn body_op_len(&self) -> u32 {
        self.op_len.get().saturating_sub(self.has_outline() as u32)
    }

    /// Returns `true` if this chunk slot belongs to a currently live node.
    #[inline]
    pub const fn is_live(&self) -> bool {
        (self.flags & CHUNK_LIVE) != 0
    }

    /// Returns `true` if this node establishes a real CSS stacking context.
    #[inline]
    pub const fn is_real_sc(&self) -> bool {
        (self.flags & CHUNK_IS_REAL_SC) != 0
    }

    /// Returns `true` if background and foreground ops are split for CSS 2.1 Appendix E Step 7.
    #[inline]
    pub const fn has_text_split(&self) -> bool {
        (self.flags & CHUNK_HAS_TEXT_SPLIT) != 0
    }

    /// Returns `true` if the node's resolved layout direction is right-to-left.
    #[inline]
    pub const fn is_rtl(&self) -> bool {
        (self.flags & CHUNK_IS_RTL) != 0
    }

    /// Sets or clears the resolved RTL direction flag.
    #[inline]
    pub fn set_is_rtl(&mut self, v: bool) {
        if v {
            self.flags |= CHUNK_IS_RTL;
        } else {
            self.flags &= !CHUNK_IS_RTL;
        }
    }

    /// Returns `true` if the node's resolved color scheme is dark (`ColorSchemeHint::Dark` or dark media).
    #[inline]
    pub const fn is_dark_color_scheme(&self) -> bool {
        (self.flags & CHUNK_IS_DARK_COLOR_SCHEME) != 0
    }

    /// Sets or clears the resolved dark color-scheme flag.
    #[inline]
    pub fn set_is_dark_color_scheme(&mut self, v: bool) {
        if v {
            self.flags |= CHUNK_IS_DARK_COLOR_SCHEME;
        } else {
            self.flags &= !CHUNK_IS_DARK_COLOR_SCHEME;
        }
    }

    /// Sets or clears the foreground/background text-split flag.
    #[inline]
    pub fn set_has_text_split(&mut self, v: bool) {
        if v {
            self.flags |= CHUNK_HAS_TEXT_SPLIT;
        } else {
            self.flags &= !CHUNK_HAS_TEXT_SPLIT;
        }
    }

    /// Packs `(Position, Display)` discriminants into a 7-bit bitfield for change detection.
    #[inline]
    pub const fn encode_pos_display(pos: Position, display: Display) -> u16 {
        ((pos as u16) & 0x7) | (((display as u16) & 0xF) << 3)
    }

    /// Extracts the packed 7-bit `(Position, Display)` field from `self.flags`.
    #[inline]
    pub const fn pos_display_bits(&self) -> u16 {
        (self.flags >> CHUNK_POS_DISP_SHIFT) & CHUNK_POS_DISP_MASK
    }

    /// Updates the packed `(Position, Display)` bits in `self.flags`.
    #[inline]
    pub fn set_pos_display(&mut self, pos: Position, display: Display) {
        self.flags = (self.flags & !(CHUNK_POS_DISP_MASK << CHUNK_POS_DISP_SHIFT))
            | (Self::encode_pos_display(pos, display) << CHUNK_POS_DISP_SHIFT);
    }
}

const _: () = assert!(std::mem::size_of::<NodeChunkMeta>() <= 64);

/// Contiguous backing arenas for all retained node-local paint ops, strings, gradients,
/// and pooled multi-run paragraphs, with amortized compaction.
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
    /// `StrokeShape`, and `DrawShapeShadow`.
    pub shape_arena: Vec<Option<BoxShape>>,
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
        self.paragraphs.clear();
        self.paragraph_free.clear();
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.dead_shapes = 0;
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

    /// Returns the shadow op slice belonging to `meta`.
    #[inline]
    pub fn shadow_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.shadow_start as usize;
        let end = start.saturating_add(meta.shadow_len.as_usize());
        self.ops.get(start..end).unwrap_or(&[])
    }

    /// Returns the full body op slice (including any trailing outline) belonging to `meta`.
    #[inline]
    pub fn op_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let end = start.saturating_add(meta.op_len.as_usize());
        self.ops.get(start..end).unwrap_or(&[])
    }

    /// All non-outline body ops (`op_bg_slice` + `op_fg_slice_body`).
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

    /// Step 7 foreground slice (`TextContent`, foreground `Plugin`s) including any trailing outline.
    #[inline]
    pub fn op_fg_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let fg = (meta.fg_op_offset as usize).min(meta.body_op_len() as usize);
        let end = start.saturating_add(meta.op_len.as_usize());
        self.ops.get(start.saturating_add(fg)..end).unwrap_or(&[])
    }

    /// Step 7 foreground slice excluding the trailing post-children outline op.
    #[inline]
    pub fn op_fg_slice_body(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let body = meta.body_op_len() as usize;
        let fg = (meta.fg_op_offset as usize).min(body);
        self.ops.get(start.saturating_add(fg)..start.saturating_add(body)).unwrap_or(&[])
    }

    /// Trailing post-children CSS outline stroke op, if any.
    #[inline]
    pub fn op_outline(&self, meta: &NodeChunkMeta) -> Option<LocalPaintOp> {
        if !meta.has_outline() {
            return None;
        }
        let idx = (meta.op_start as usize).saturating_add(meta.body_op_len() as usize);
        self.ops.get(idx).copied()
    }

    /// Accounts for the ops, strings, gradients, and shapes freed when replacing or deleting a chunk's ops.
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
                                retire_shape(&mut self.shape_arena, &mut self.dead_shapes, shape_idx);
                            }
                            LocalPaintOp::FillShape { shape_idx, .. }
                            | LocalPaintOp::StrokeShape { shape_idx, .. }
                            | LocalPaintOp::DrawShapeShadow { shape_idx, .. } => {
                                retire_shape(&mut self.shape_arena, &mut self.dead_shapes, shape_idx);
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
    /// arena memory strictly bounded under sustained paint/text churn. Moves gradients and shapes
    /// via `Option::take` so stop/vertex allocations are never cloned during compaction.
    pub fn maybe_compact(&mut self, chunks: &mut [NodeChunkMeta]) {
        let compact_ops = self.dead_ops >= 256 && self.dead_ops * 2 >= self.ops.len();
        let compact_str =
            self.dead_str_bytes >= 4096 && self.dead_str_bytes * 2 >= self.str_arena.len();
        let compact_grad = self.dead_grads >= 64 && self.dead_grads * 2 >= self.grad_arena.len();
        let compact_shape = self.dead_shapes >= 64 && self.dead_shapes * 2 >= self.shape_arena.len();

        if !(compact_ops || compact_str || compact_grad || compact_shape) {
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
        // A node's ops share one shape slot: `memo` maps the last moved slot (old, new) so the
        // shared slot is moved once and every op of the chunk is remapped to it.
        let mut shape_memo = (u32::MAX, u32::MAX);
        let move_shape = |shape_arena: &mut Vec<Option<BoxShape>>,
                          new_shapes: &mut Vec<Option<BoxShape>>,
                          memo: &mut (u32, u32),
                          idx: u32|
         -> u32 {
            if memo.0 == idx {
                return memo.1;
            }
            if let Some(slot) = shape_arena.get_mut(idx as usize)
                && let Some(s) = slot.take()
            {
                let next = new_shapes.len() as u32;
                new_shapes.push(Some(s));
                *memo = (idx, next);
                next
            } else {
                u32::MAX
            }
        };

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
                            shape_idx: move_shape(&mut self.shape_arena, &mut new_shapes, &mut shape_memo, shape_idx),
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
                            gradient_idx: move_grad(&mut self.grad_arena, &mut new_grads, gradient_idx),
                            corner_curve,
                        },
                        LocalPaintOp::FillShape { local_rect, shape_idx, color } => {
                            LocalPaintOp::FillShape {
                                local_rect,
                                shape_idx: move_shape(&mut self.shape_arena, &mut new_shapes, &mut shape_memo, shape_idx),
                                color,
                            }
                        }
                        LocalPaintOp::FillShapeGradient { local_rect, shape_idx, gradient_idx } => {
                            LocalPaintOp::FillShapeGradient {
                                local_rect,
                                shape_idx: move_shape(&mut self.shape_arena, &mut new_shapes, &mut shape_memo, shape_idx),
                                gradient_idx: move_grad(&mut self.grad_arena, &mut new_grads, gradient_idx),
                            }
                        }
                        LocalPaintOp::StrokeShape { local_rect, shape_idx, width, inset_px, color } => {
                            LocalPaintOp::StrokeShape {
                                local_rect,
                                shape_idx: move_shape(&mut self.shape_arena, &mut new_shapes, &mut shape_memo, shape_idx),
                                width,
                                inset_px,
                                color,
                            }
                        }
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
                            shape_idx: move_shape(&mut self.shape_arena, &mut new_shapes, &mut shape_memo, shape_idx),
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
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.dead_shapes = 0;
        self.live_op_count = self.ops.len();
    }
}

/// Frees a shape slot; a node's ops share one slot, so only its first retirement counts.
#[inline]
fn retire_shape(shape_arena: &mut [Option<BoxShape>], dead_shapes: &mut usize, idx: u32) {
    if let Some(slot) = shape_arena.get_mut(idx as usize)
        && slot.take().is_some()
    {
        *dead_shapes += 1;
    }
}
