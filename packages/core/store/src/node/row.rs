//! Hot 32-byte per-node [`NodeRow`] header and flag bit layout, compile-time locked to
//! [`nativeview_abi::NvNodeRow`] for zero-copy FFI publication.

use crate::id::{NodeId, TableSet};
use crate::span_pool::ChildSpan;
use crate::table::TableSlot;

/// Node is allocated (exported as `nativeview_abi::NV_NODE_ROW_FLAG_LIVE`).
pub const LIVE: u8 = 1 << 0;
/// Node is an inline descendant inside a paragraph root (exported as `nativeview_abi::NV_NODE_ROW_FLAG_INLINE`).
pub const INLINE: u8 = 1 << 1;
/// Node's child list changed during the current frame (already queued).
pub(crate) const CHILDREN_DIRTY: u8 = 1 << 2;
/// Live node is connected to [`NodeId::ROOT`] (valid only when `LIVE != 0`; shares bit 3 with
/// `DEAD_MASK`, which is valid only when `LIVE == 0`).
pub const CONNECTED: u8 = 1 << 3;
/// Live node left a shown parent during the current frame (valid only when `LIVE != 0`; shares
/// bit 4 with `DEAD_MASK`, which is valid only when `LIVE == 0`; cleared in `commit_into`).
pub(crate) const MOVED: u8 = 1 << 4;
/// 2-bit mutually exclusive dead-slot state mask (bits `3..=4`, valid only when `LIVE == 0`).
pub(crate) const DEAD_MASK: u8 = 0b11 << 3;
/// Dead slot queued in `pending_free` for end-of-frame recycling.
pub(crate) const DEAD_PENDING_FREE: u8 = 1 << 3;
/// Dead slot currently queued in the FIFO `free` list.
pub(crate) const DEAD_IN_FREE: u8 = 2 << 3;
/// Dead slot reached generation `255` and is permanently retired (prevents ABA wraparound).
pub(crate) const DEAD_RETIRED: u8 = 3 << 3;
/// Node was created during the current frame (cleared in `commit_into`, never crosses FFI).
pub(crate) const CREATED: u8 = 1 << 5;
/// Scratch flag used during `try_set_children` for O(K) zero-alloc duplicate detection.
pub(crate) const CHILD_SEEN: u8 = 1 << 6;
/// Scratch flag used during `try_set_children` for O(K + depth) zero-alloc cycle detection.
pub(crate) const ANCESTOR_MARK: u8 = 1 << 7;

const _: () = {
    assert!(LIVE == nativeview_abi::NV_NODE_ROW_FLAG_LIVE);
    assert!(INLINE == nativeview_abi::NV_NODE_ROW_FLAG_INLINE);
    assert!((LIVE & INLINE) == 0);
    assert!(
        ((LIVE | INLINE) & (CHILDREN_DIRTY | CONNECTED | DEAD_MASK | CREATED | CHILD_SEEN | ANCESTOR_MARK))
            == 0
    );
    assert!((CHILDREN_DIRTY & (CONNECTED | DEAD_MASK | CREATED | CHILD_SEEN | ANCESTOR_MARK)) == 0);
    assert!((CONNECTED & (MOVED | CREATED | CHILD_SEEN | ANCESTOR_MARK)) == 0);
    assert!((MOVED & (LIVE | INLINE | CHILDREN_DIRTY | CREATED | CHILD_SEEN | ANCESTOR_MARK)) == 0);
    assert!((DEAD_MASK & (CREATED | CHILD_SEEN | ANCESTOR_MARK)) == 0);
    assert!((CREATED & (CHILD_SEEN | ANCESTOR_MARK)) == 0);
    assert!((CHILD_SEEN & ANCESTOR_MARK) == 0);
};

/// Per-node hot record: exactly 32 bytes, 32-byte aligned (two per cache line, never straddling).
#[repr(C, align(32))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NodeRow {
    /// Bit `slot` set: table `slot` is attached.
    pub tables: TableSet,
    /// Parent `NodeId` (`NodeId::NULL` = detached / root).
    pub parent: NodeId,
    /// Ordered child list span in `NodeStore::children`.
    pub children: ChildSpan,
    /// ABA generation counter bumped each time this node slot is recycled.
    pub generation: u8,
    /// Highest-priority realizing [`TableSlot`] (`TableSlot::NONE` = plain container), see
    /// [`crate::RealizationOrder`].
    pub primary_slot: TableSlot,
    /// Union of `nativeview_abi::table::effect` bits changed this frame.
    pub effects: u8,
    pub(crate) flags: u8,
}

impl NodeRow {
    /// Returns `true` if this node slot is currently live.
    #[inline(always)]
    pub const fn is_live(&self) -> bool {
        (self.flags & LIVE) != 0
    }

    /// Returns `true` if this node carries the [`INLINE`] formatting-context flag.
    #[inline(always)]
    pub const fn is_inline(&self) -> bool {
        (self.flags & INLINE) != 0
    }

    /// Returns `true` if this node is live and connected to [`NodeId::ROOT`].
    #[inline(always)]
    pub const fn is_connected(&self) -> bool {
        (self.flags & (LIVE | CONNECTED)) == (LIVE | CONNECTED)
    }
}

// Complete compile-time proof that `NodeRow` and `nativeview_abi::NvNodeRow` are bit-for-bit identical
// in size, alignment compatibility, little-endian `[u32; 4]` bitset encoding, and EVERY field
// offset (including `pub(crate)` `flags` and `ChildSpan::{off, len}`) for zero-copy C FFI export.
const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    use nativeview_abi::NvNodeRow;
    assert!(cfg!(target_endian = "little"));
    assert!(size_of::<NodeRow>() == 32);
    assert!(align_of::<NodeRow>() == 32);
    assert!(size_of::<NodeRow>() == size_of::<NvNodeRow>());
    assert!(align_of::<NodeRow>() >= align_of::<NvNodeRow>());
    assert!(size_of::<TableSet>() == size_of::<[u32; 4]>());
    assert!(offset_of!(NodeRow, tables) == offset_of!(NvNodeRow, table_set));
    assert!(offset_of!(NodeRow, parent) == offset_of!(NvNodeRow, parent));
    assert!(
        offset_of!(NodeRow, children) + offset_of!(ChildSpan, off)
            == offset_of!(NvNodeRow, child_off)
    );
    assert!(
        offset_of!(NodeRow, children) + offset_of!(ChildSpan, len)
            == offset_of!(NvNodeRow, child_len)
    );
    assert!(offset_of!(NodeRow, generation) == offset_of!(NvNodeRow, generation));
    assert!(offset_of!(NodeRow, primary_slot) == offset_of!(NvNodeRow, primary_slot));
    assert!(offset_of!(NodeRow, effects) == offset_of!(NvNodeRow, effects));
    assert!(offset_of!(NodeRow, flags) == offset_of!(NvNodeRow, flags));
    assert!(LIVE == nativeview_abi::NV_NODE_ROW_FLAG_LIVE);
    assert!(INLINE == nativeview_abi::NV_NODE_ROW_FLAG_INLINE);
};
