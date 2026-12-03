//! Node-local paint op chunks and flat string/gradient/child arenas with amortized compaction.
//!
//! All [`LocalPaintOp`] rects are stored in node-local coordinates relative to `(0, 0)` of the
//! node's own `base_rect`, so scrolling ancestors, moving siblings, or animating transforms and
//! opacity never re-emit any paint op.

use std::cell::Cell;

use nve_abi::ColorRgba;
use nve_engine::LayoutRect;
use nve_store::{NodeId, ResourceId, Rgba};
use nve_tables::paint::BackgroundFill;
use nve_tables::tables::{Display, ImageFit, ImageSampling, Position};

use super::paragraph_arena::SceneParagraph;
use super::property_tree::ChunkIdx;
use crate::image_cache::ImageSlotHandle;
use crate::table_system::SkiaPaintPhase;
use crate::text::TextAlign;

pub(crate) const CHUNK_LIVE: u16 = 1 << 0;
pub(crate) const CHUNK_IS_REAL_SC: u16 = 1 << 1;
const CHUNK_POS_DISP_SHIFT: u16 = 2;
const CHUNK_POS_DISP_MASK: u16 = 0x7F;
pub(crate) const CHUNK_HAS_TEXT_SPLIT: u16 = 1 << 9;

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
    DrawImage {
        local_rect: LayoutRect,
        radius: f32,
        str_off: u32,
        str_len: u32,
        fit: ImageFit,
        sampling: ImageSampling,
        /// Index into [`ChunkArenas::image_handles`] (`Cell<Option<ImageSlotHandle>>`), enabling
        /// lock-free warm fast-path hits AND 1-frame self-healing backfill after cold decode or
        /// eviction while keeping `LocalPaintOp: Copy` and replay on `&CompositorScene`.
        handle_idx: u32,
        /// Originating `ImageSrc` resource id so `ImageSrcView::EncodedBytes` re-hydrates directly
        /// from `NodeStore` on cache miss or after `trim_memory(Critical)` (zero side-table leak).
        resource_id: ResourceId,
    },
    Plugin {
        node_id: NodeId,
        local_rect: LayoutRect,
        radius: f32,
        inherited_text_color: Rgba,
        plugin_epoch: u64,
        phase: SkiaPaintPhase,
    },
}

/// Per-node retained chunk header (strictly `Copy` POD, <= 64 B single cache line, zero heap fields).
///
/// Parallel transform, clip, and effect nodes live at the same [`ChunkIdx`] in `PropertyTrees`.
#[derive(Debug, Clone, Copy)]
pub struct NodeChunkMeta {
    pub node_id: NodeId,
    pub parent_chunk: ChunkIdx,
    pub shadow_start: u32,
    pub shadow_len: u32,
    pub op_start: u32,
    pub op_len: u32,
    pub plugin_epoch: u64,
    pub child_inherit_hash: u64,
    pub resolved_text: ResolvedChunkText,
    /// Offset within `op_slice` where foreground ops (`TextInput`/`TextContent`/`Plugin`) begin,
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
            shadow_len: 0,
            op_start: 0,
            op_len: 0,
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
        self.shadow_len = 0;
        self.op_start = 0;
        self.op_len = 0;
        self.fg_op_offset = 0;
        self.op_cap = 0;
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
/// pooled multi-run paragraphs, and self-healing image slot handles, with amortized compaction.
#[derive(Debug, Clone, Default)]
pub struct ChunkArenas {
    pub ops: Vec<LocalPaintOp>,
    /// Reusable scratch buffer for emitting one chunk's ops before committing in-place or appending.
    pub(crate) ops_scratch: Vec<LocalPaintOp>,
    pub str_arena: String,
    pub grad_arena: Vec<Option<BackgroundFill>>,
    pub paragraphs: Vec<SceneParagraph>,
    pub paragraph_free: Vec<u32>,
    pub image_handles: Vec<Cell<Option<ImageSlotHandle>>>,
    pub dead_ops: usize,
    pub dead_str_bytes: usize,
    pub dead_grads: usize,
    pub dead_image_handles: usize,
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
        self.image_handles.clear();
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.dead_image_handles = 0;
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
    pub fn push_image_handle(&mut self, handle: Option<ImageSlotHandle>) -> u32 {
        let idx = self.image_handles.len() as u32;
        self.image_handles.push(Cell::new(handle));
        idx
    }

    #[inline]
    pub fn image_handle(&self, idx: u32) -> Option<ImageSlotHandle> {
        self.image_handles.get(idx as usize).and_then(Cell::get)
    }

    #[inline]
    pub fn set_image_handle(&self, idx: u32, handle: Option<ImageSlotHandle>) {
        if let Some(cell) = self.image_handles.get(idx as usize) {
            cell.set(handle);
        }
    }

    #[inline]
    pub fn shadow_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.shadow_start as usize;
        let end = start.saturating_add(meta.shadow_len as usize);
        self.ops.get(start..end).unwrap_or(&[])
    }

    #[inline]
    pub fn op_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let end = start.saturating_add(meta.op_len as usize);
        self.ops.get(start..end).unwrap_or(&[])
    }

    /// Step 1 / Step 3 decoration slice (`background`, `image`, `inset shadow`, `border`).
    #[inline]
    pub fn op_bg_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let fg = (meta.fg_op_offset as usize).min(meta.op_len as usize);
        self.ops.get(start..start.saturating_add(fg)).unwrap_or(&[])
    }

    /// Step 7 foreground slice (`TextInput`, `TextContent`, `Plugin`).
    #[inline]
    pub fn op_fg_slice(&self, meta: &NodeChunkMeta) -> &[LocalPaintOp] {
        let start = meta.op_start as usize;
        let fg = (meta.fg_op_offset as usize).min(meta.op_len as usize);
        let end = start.saturating_add(meta.op_len as usize);
        self.ops.get(start.saturating_add(fg)..end).unwrap_or(&[])
    }

    /// Accounts for the ops, strings, and gradients freed when replacing or deleting a chunk's ops.
    pub fn retire_chunk_ops(&mut self, meta: &mut NodeChunkMeta) {
        let op_range = meta.op_start as usize
            ..(meta.op_start as usize).saturating_add(meta.op_len as usize);
        let total_ops = (meta.shadow_len as usize) + (meta.op_len as usize);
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
                        LocalPaintOp::DrawImage { str_len, .. } => {
                            self.dead_str_bytes += str_len as usize;
                            self.dead_image_handles += 1;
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
        let compact_img_handles = self.dead_image_handles >= 64
            && self.dead_image_handles * 2 >= self.image_handles.len();

        if !(compact_ops || compact_str || compact_grad || compact_img_handles) {
            return;
        }
        self.compactions = self.compactions.wrapping_add(1);

        let mut new_ops = Vec::with_capacity(self.live_op_count);
        let mut new_str =
            String::with_capacity(self.str_arena.len().saturating_sub(self.dead_str_bytes));
        let mut new_grads =
            Vec::with_capacity(self.grad_arena.len().saturating_sub(self.dead_grads));
        let mut new_image_handles = Vec::with_capacity(
            self.image_handles
                .len()
                .saturating_sub(self.dead_image_handles),
        );

        for meta in chunks.iter_mut() {
            if !meta.is_live() {
                meta.clear_ops();
                continue;
            }
            let sh_start = new_ops.len() as u32;
            let old_sh_s = meta.shadow_start as usize;
            let old_sh_e = old_sh_s.saturating_add(meta.shadow_len as usize);
            if let Some(slice) = self.ops.get(old_sh_s..old_sh_e) {
                new_ops.extend_from_slice(slice);
            }
            meta.shadow_start = sh_start;

            let op_start = new_ops.len() as u32;
            let old_op_s = meta.op_start as usize;
            let old_op_e = old_op_s.saturating_add(meta.op_len as usize);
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
                        LocalPaintOp::DrawImage {
                            local_rect,
                            radius,
                            str_off,
                            str_len,
                            fit,
                            sampling,
                            handle_idx,
                            resource_id,
                        } => {
                            let src = self.str_slice(str_off, str_len);
                            let off = new_str.len() as u32;
                            new_str.push_str(src);
                            let next_hidx = new_image_handles.len() as u32;
                            new_image_handles.push(Cell::new(self.image_handle(handle_idx)));
                            LocalPaintOp::DrawImage {
                                local_rect,
                                radius,
                                str_off: off,
                                str_len: src.len() as u32,
                                fit,
                                sampling,
                                handle_idx: next_hidx,
                                resource_id,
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
            meta.op_cap = u16::try_from(meta.shadow_len.saturating_add(meta.op_len)).unwrap_or(u16::MAX);
        }

        self.ops = new_ops;
        self.str_arena = new_str;
        self.grad_arena = new_grads;
        self.image_handles = new_image_handles;
        self.dead_ops = 0;
        self.dead_str_bytes = 0;
        self.dead_grads = 0;
        self.dead_image_handles = 0;
        self.live_op_count = self.ops.len();
    }
}
