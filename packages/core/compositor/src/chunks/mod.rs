//! Node-local paint op chunks and flat string/gradient/child arenas with amortized compaction.
//!
//! All [`LocalPaintOp`] rects are stored in node-local coordinates relative to `(0, 0)` of the
//! node's own `base_rect`, so scrolling ancestors, moving siblings, or animating transforms and
//! opacity never re-emit any paint op.

mod arenas;
mod op;

pub use arenas::ChunkArenas;
pub use op::{LocalPaintOp, OpCount, ResolvedChunkText};

use nativeview_store::NodeId;
use nativeview_tables::tables::{Display, Position};

use crate::property_tree::ChunkIdx;

pub(crate) const CHUNK_LIVE: u16 = 1 << 0;
pub(crate) const CHUNK_IS_REAL_SC: u16 = 1 << 1;
const CHUNK_POS_DISP_SHIFT: u16 = 2;
const CHUNK_POS_DISP_MASK: u16 = 0x7F;
pub(crate) const CHUNK_HAS_TEXT_SPLIT: u16 = 1 << 9;
pub(crate) const CHUNK_HAS_OUTLINE: u16 = 1 << 10;
pub(crate) const CHUNK_IS_RTL: u16 = 1 << 11;
pub(crate) const CHUNK_IS_DARK_COLOR_SCHEME: u16 = 1 << 12;
pub(crate) const CHUNK_HAS_RING: u16 = 1 << 13;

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
    /// Number of body ops (including any trailing ring/outline ops) starting at `op_start`.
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
    /// so asymmetric state-rule toggles reuse the slot in-place with zero arena growth.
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
        self.flags &= !(CHUNK_HAS_OUTLINE | CHUNK_HAS_RING);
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

    /// Returns `true` if this chunk carries a trailing post-children decoupled focus ring op.
    #[inline]
    pub const fn has_ring(&self) -> bool {
        (self.flags & CHUNK_HAS_RING) != 0
    }

    /// Sets or clears the trailing focus ring marker flag.
    #[inline]
    pub fn set_has_ring(&mut self, v: bool) {
        if v {
            self.flags |= CHUNK_HAS_RING;
        } else {
            self.flags &= !CHUNK_HAS_RING;
        }
    }

    /// Count of trailing post-children ops (`0..=2`: optional ring + optional outline).
    #[inline]
    pub const fn trailing_op_count(&self) -> u32 {
        (self.has_outline() as u32) + (self.has_ring() as u32)
    }

    /// Number of non-trailing ops (`background`/`border`/`text`/`plugins`); trailing ops live at
    /// `op_start + body_op_len() .. op_start + op_len`.
    #[inline]
    pub const fn body_op_len(&self) -> u32 {
        self.op_len.get().saturating_sub(self.trailing_op_count())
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
