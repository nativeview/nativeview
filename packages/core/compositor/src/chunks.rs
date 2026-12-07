//! Node-local paint op chunks and flat string/gradient/child arenas with amortized compaction.
//!
//! All [`LocalPaintOp`] rects are stored in node-local coordinates relative to `(0, 0)` of the
//! node's own `base_rect`, so scrolling ancestors, moving siblings, or animating transforms and
//! opacity never re-emit any paint op.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, Rgba};
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{Display, Position};

use nativeview_tables::tables::TextAlign;

use crate::hooks::PluginPaintPhase;
use crate::paragraph_arena::SceneParagraph;
use crate::property_tree::ChunkIdx;

pub(crate) const CHUNK_LIVE: u16 = 1 << 0;
pub(crate) const CHUNK_IS_REAL_SC: u16 = 1 << 1;
const CHUNK_POS_DISP_SHIFT: u16 = 2;
const CHUNK_POS_DISP_MASK: u16 = 0x7F;
pub(crate) const CHUNK_HAS_TEXT_SPLIT: u16 = 1 << 9;
pub(crate) const CHUNK_HAS_OUTLINE: u16 = 1 << 10;
pub(crate) const CHUNK_IS_RTL: u16 = 1 << 11;

/// Resolved typography fields cached per chunk for inherited-typography stop-pruning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedChunkText {
    pub font_weight: u16,
    pub text_align: TextAlign,
    pub text_color: ColorRgba,
    pub font_size: f32,
}

impl Default for ResolvedChunkText {
    fn default() -> Self {
        Self {
            font_weight: 400,
            text_align: TextAlign::Left,
            text_color: ColorRgba::BLACK,
            font_size: 16.0,
        }
    }
}

/// Strictly `Copy` node-local paint op (all coordinates relative to `(0, 0)` of the owning node).
///
/// Variable-length strings and gradients live in [`ChunkArenas`], so chunks contain zero heap
/// pointers or per-op allocations.
#[derive(Debug, Clone, Copy)]
pub enum LocalPaintOp {
    DrawShadow {
        radius: f32,
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        spread_radius: f32,
        color: ColorRgba,
        border_width: f32,
        inset: bool,
    },
    FillRoundedRect {
        local_rect: LayoutRect,
        radius: f32,
        color: ColorRgba,
    },
    /// Caret rectangle whose translated world coordinates snap to the physical pixel grid at
    /// replay time (`(v * scale).round() / scale`), clamped horizontally inside `[min_local_x,
    /// max_local_x]` so snapped carets never overhang their clip box.
    FillSnappedRect {
        local_rect: LayoutRect,
        min_local_x: f32,
        max_local_x: f32,
        color: ColorRgba,
    },
    FillRoundedRectGradient {
        local_rect: LayoutRect,
        radius: f32,
        gradient_idx: u32,
    },
    StrokeRoundedRect {
        local_rect: LayoutRect,
        radius: f32,
        width: f32,
        color: ColorRgba,
    },
    PushLocalClip {
        local_rect: LayoutRect,
        radius: f32,
    },
    PopLocalClip,
    DrawText {
        local_rect: LayoutRect,
        str_off: u32,
        str_len: u32,
        font_size: f32,
        font_weight: u16,
        text_align: TextAlign,
        color: ColorRgba,
    },
    /// Rich multi-run (or styled/decorated/focused) paragraph backed by [`ChunkArenas::paragraphs`].
    DrawParagraph {
        local_rect: LayoutRect,
        para_slot: u32,
        paint_hash: u64,
    },
    Plugin {
        node_id: NodeId,
        local_rect: LayoutRect,
        radius: f32,
        inherited_text_color: Rgba,
        plugin_epoch: u64,
        phase: PluginPaintPhase,
        is_rtl: bool,
    },
}

/// Strongly-typed count of [`LocalPaintOp`] entries in a node chunk slice (zero-cost `u32`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpCount(pub u32);

impl OpCount {
    pub const ZERO: Self = Self(0);

    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    #[inline]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Per-node retained chunk header (strictly `Copy` POD, <= 64 B single cache line, zero heap fields).
///
/// Parallel transform, clip, and effect nodes live at the same [`ChunkIdx`] in `PropertyTrees`.
#[derive(Debug, Clone, Copy)]
pub struct NodeChunkMeta {
    pub node_id: NodeId,
    pub parent_chunk: ChunkIdx,
    pub shadow_start: u32,
    pub shadow_len: OpCount,
    pub op_start: u32,
    pub op_len: OpCount,
    pub plugin_epoch: u64,
    pub child_inherit_hash: u64,
    pub resolved_text: ResolvedChunkText,
    /// Offset within `op_slice` where foreground ops (`TextContent`/`Plugin`) begin,
    /// separating CSS 2.1 Appendix E Step 1/3 background/border from Step 7 foreground.
    pub fg_op_offset: u16,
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

    #[inline]
    pub const fn has_outline(&self) -> bool {
        (self.flags & CHUNK_HAS_OUTLINE) != 0
    }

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

    #[inline]
    pub const fn is_live(&self) -> bool {
        (self.flags & CHUNK_LIVE) != 0
    }

    #[inline]
    pub const fn is_real_sc(&self) -> bool {
        (self.flags & CHUNK_IS_REAL_SC) != 0
    }

    #[inline]
    pub const fn has_text_split(&self) -> bool {
        (self.flags & CHUNK_HAS_TEXT_SPLIT) != 0
    }

    #[inline]
    pub const fn is_rtl(&self) -> bool {
        (self.flags & CHUNK_IS_RTL) != 0
    }

    #[inline]
    pub fn set_is_rtl(&mut self, v: bool) {
        if v {
            self.flags |= CHUNK_IS_RTL;
        } else {
            self.flags &= !CHUNK_IS_RTL;
        }
    }

    #[inline]
    pub fn set_has_text_split(&mut self, v: bool) {
        if v {
            self.flags |= CHUNK_HAS_TEXT_SPLIT;
        } else {
            self.flags &= !CHUNK_HAS_TEXT_SPLIT;
        }
    }

    #[inline]
    pub const fn encode_pos_display(pos: Position, display: Display) -> u16 {
        ((pos as u16) & 0x7) | (((display as u16) & 0xF) << 3)
    }

    #[inline]
    pub const fn pos_display_bits(&self) -> u16 {
        (self.flags >> CHUNK_POS_DISP_SHIFT) & CHUNK_POS_DISP_MASK
    }

    #[inline]
    pub fn set_pos_display(&mut self, pos: Position, display: Display) {
        self.flags = (self.flags & !(CHUNK_POS_DISP_MASK << CHUNK_POS_DISP_SHIFT))
            | (Self::encode_pos_display(pos, display) << CHUNK_POS_DISP_SHIFT);
    }
}

const _: () = assert!(std::mem::size_of::<LocalPaintOp>() == 40);
const _: () = assert!(std::mem::size_of::<NodeChunkMeta>() <= 64);

/// Contiguous backing arenas for all retained node-local paint ops, strings, gradients,
/// and pooled multi-run paragraphs, with amortized compaction.
#[derive(Debug, Clone, Default)]
pub struct ChunkArenas {
    pub ops: Vec<LocalPaintOp>,
    /// Reusable scratch buffer for emitting one chunk's ops before committing in-place or appending.
    pub(crate) ops_scratch: Vec<LocalPaintOp>,
    pub str_arena: String,
    pub grad_arena: Vec<Option<BackgroundFill>>,
    pub paragraphs: Vec<SceneParagraph>,
    pub paragraph_free: Vec<u32>,
    pub dead_ops: usize,
    pub dead_str_bytes: usize,
    pub dead_grads: usize,
    pub live_op_count: usize,
    pub compactions: u64,
}

impl ChunkArenas {
    pub fn clear(&mut self) {
        self.ops.clear();
        self.ops_scratch.clear();
        self.str_arena.clear();
        self.grad_arena.clear();
        self.paragraphs.clear();
        self.paragraph_free.clear();
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.live_op_count = 0;
    }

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

    #[inline]
    pub fn paragraph(&self, slot: u32) -> Option<&SceneParagraph> {
        self.paragraphs.get(slot as usize)
    }
    #[inline]
    pub fn push_str(&mut self, s: &str) -> (u32, u32) {
        let off = self.str_arena.len() as u32;
        self.str_arena.push_str(s);
        (off, s.len() as u32)
    }

    #[inline]
    pub fn str_slice(&self, off: u32, len: u32) -> &str {
        let start = off as usize;
        let end = start.saturating_add(len as usize);
        self.str_arena.get(start..end).unwrap_or("")
    }

    #[inline]
    pub fn push_gradient(&mut self, fill: BackgroundFill) -> u32 {
        let idx = self.grad_arena.len() as u32;
        self.grad_arena.push(Some(fill));
        idx
    }

    #[inline]
    pub fn gradient(&self, idx: u32) -> Option<&BackgroundFill> {
        self.grad_arena.get(idx as usize).and_then(Option::as_ref)
    }


    #[inline]
    pub fn shadow_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.shadow_start as usize;
        let end = start.saturating_add(meta.shadow_len.as_usize());
        self.ops.get(start..end).unwrap_or(&[])
    }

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

    /// Accounts for the ops, strings, and gradients freed when replacing or deleting a chunk's ops.
    pub fn retire_chunk_ops(&mut self, meta: &mut NodeChunkMeta) {
        let op_range = meta.op_start as usize
            ..(meta.op_start as usize).saturating_add(meta.op_len.as_usize());
        let total_ops = meta.shadow_len.as_usize() + meta.op_len.as_usize();
        if total_ops > 0 {
            if let Some(slice) = self.ops.get(op_range) {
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
                        _ => {}
                    }
                }
            }
            self.dead_ops += total_ops;
            self.live_op_count = self.live_op_count.saturating_sub(total_ops);
        }
        meta.clear_ops();
    }

    /// Compacts dead spans in-place once dead usage exceeds 50% and a minimum floor, keeping
    /// arena memory strictly bounded under sustained paint/text churn. Moves gradients via
    /// `Option::take` so stop `Vec`s are never cloned during compaction.
    pub fn maybe_compact(&mut self, chunks: &mut [NodeChunkMeta]) {
        let compact_ops = self.dead_ops >= 256 && self.dead_ops * 2 >= self.ops.len();
        let compact_str =
            self.dead_str_bytes >= 4096 && self.dead_str_bytes * 2 >= self.str_arena.len();
        let compact_grad = self.dead_grads >= 64 && self.dead_grads * 2 >= self.grad_arena.len();

        if !(compact_ops || compact_str || compact_grad) {
            return;
        }
        self.compactions = self.compactions.wrapping_add(1);

        let mut new_ops = Vec::with_capacity(self.live_op_count);
        let mut new_str =
            String::with_capacity(self.str_arena.len().saturating_sub(self.dead_str_bytes));
        let mut new_grads =
            Vec::with_capacity(self.grad_arena.len().saturating_sub(self.dead_grads));

        for meta in chunks.iter_mut() {
            if !meta.is_live() {
                meta.clear_ops();
                continue;
            }
            let sh_start = new_ops.len() as u32;
            let old_sh_s = meta.shadow_start as usize;
            let old_sh_e = old_sh_s.saturating_add(meta.shadow_len.as_usize());
            if let Some(slice) = self.ops.get(old_sh_s..old_sh_e) {
                new_ops.extend_from_slice(slice);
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
                        } => {
                            let next_idx = if let Some(slot) =
                                self.grad_arena.get_mut(gradient_idx as usize)
                                && let Some(g) = slot.take()
                            {
                                let idx = new_grads.len() as u32;
                                new_grads.push(Some(g));
                                idx
                            } else {
                                u32::MAX
                            };
                            LocalPaintOp::FillRoundedRectGradient {
                                local_rect,
                                radius,
                                gradient_idx: next_idx,
                            }
                        }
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
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.live_op_count = self.ops.len();
    }
}
