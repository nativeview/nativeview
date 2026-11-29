//! [`NveSceneView`]: the one zero-copy scene every host reads, borrowed between `scene_acquire`
//! and `scene_release`.

use nve_abi_macros::NveAbi;

use crate::id::ByteLen;
use crate::table::NveTableView;

use super::{
    NveLayoutRect, NveNodeRow, NveOverlayItem, NveParagraphSpan, NveSceneFact, NveScrollOffset,
    NveTableCommand, NveTextRun, NVE_RUNTIME_SCHEMA_HASH,
};

/// Zero-copy borrowed scene view guarded by `scene_acquire` / `scene_release`.
///
/// Exposes `NodeStore`'s dense `NveNodeRow` array, dense absolute pre-scroll `NveLayoutRect`
/// array, `text_slab`, `children_slab`, per-frame `dirty_indices` / `removed_ids`, published
/// `NveTableView`s, and per-container `NveScrollOffset`s straight from the store's slabs (no
/// per-node intermediate record).
///
/// `align(8)` keeps one layout on every data model (`80 + 18 pointers + 8` bytes: 232 on 64-bit,
/// 160 on 32-bit), also on i686, whose `u64` aligns to 4.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, NveAbi)]
pub struct NveSceneView {
    /// Must equal [`NVE_RUNTIME_SCHEMA_HASH`].
    #[nve_abi(offset = 0)]
    pub schema_hash: u64,
    /// Monotonic frame counter.
    #[nve_abi(offset = 8)]
    pub frame_id: u64,
    /// Slot capacity of `rows` and `rects` (slot 0 is reserved null; live indices are `1..node_capacity`).
    #[nve_abi(offset = 16)]
    pub node_capacity: u32,
    /// Count of modified node slot indices in `dirty_indices`.
    #[nve_abi(offset = 20)]
    pub dirty_count: u32,
    /// Count of removed `NodeId` values in `removed_ids`.
    #[nve_abi(offset = 24)]
    pub removed_count: u32,
    /// Byte length of UTF-8 `text_slab`.
    #[nve_abi(offset = 28)]
    pub text_slab_len: u32,
    /// Element count (`u32` entries) of `children_slab`.
    #[nve_abi(offset = 32)]
    pub children_slab_len: u32,
    /// Number of published [`NveTableView`] descriptors in `tables`.
    #[nve_abi(offset = 36)]
    pub table_count: u32,
    /// Number of [`NveScrollOffset`]s in `scroll_offsets`.
    #[nve_abi(offset = 40)]
    pub scroll_count: u32,
    /// Bumped whenever the runtime discards its scene (app attach / swap / detach, pairing
    /// connect / disconnect, keyframe or wire-error reset): every node id, resource id, and host
    /// cache from an earlier epoch is stale, even if the same ids reappear.
    #[nve_abi(offset = 44)]
    pub scene_epoch: u32,
    /// Count of resource ids in `dirty_resources`.
    #[nve_abi(offset = 48)]
    pub dirty_resource_count: u32,
    /// Count of moved node slot indices in `moved_indices`.
    #[nve_abi(offset = 52)]
    pub moved_count: u32,
    /// Number of compact live [`NveParagraphSpan`] entries in `paragraphs`.
    #[nve_abi(offset = 56)]
    pub paragraph_count: u32,
    /// Element count of `paragraph_runs`.
    #[nve_abi(offset = 60)]
    pub paragraph_run_count: u32,
    /// Byte length of concatenated UTF-8 `paragraph_text`.
    #[nve_abi(offset = 64, c_type = "NveByteLen")]
    pub paragraph_text_len: ByteLen,
    /// Count of imperative per-frame [`NveTableCommand`] entries in `commands`.
    #[nve_abi(offset = 68)]
    pub command_count: u32,
    /// Byte length of the contiguous command payload slab `command_bytes`.
    #[nve_abi(offset = 72, c_type = "NveByteLen")]
    pub command_bytes_len: ByteLen,
    /// Number of open top-layer [`NveOverlayItem`] entries in `overlays` (back-to-front paint order).
    #[nve_abi(offset = 76)]
    pub overlay_count: u32,
    /// Borrowed slice of `node_capacity` [`NveNodeRow`] headers directly from `NodeStore`.
    pub rows: *const NveNodeRow,
    /// Borrowed slice of `node_capacity` [`NveLayoutRect`] boxes indexed by `NodeIndex`.
    pub rects: *const NveLayoutRect,
    /// Borrowed contiguous UTF-8 text byte slab directly from `NodeStore`.
    pub text_slab: *const u8,
    /// Borrowed contiguous `u32` child `NodeId` slab directly from `NodeStore`.
    pub children_slab: *const u32,
    /// Borrowed slice of `dirty_count` live node indices whose content changed on `frame_id`:
    /// created, or row (incl. parent), any table row, or child list changed. Disjoint from
    /// `moved_indices`; a dirty node's rect may have changed too.
    pub dirty_indices: *const u32,
    /// Borrowed slice of `removed_count` raw `NodeId`s removed on `frame_id`.
    pub removed_ids: *const u32,
    /// Borrowed slice of `table_count` [`NveTableView`] table views.
    pub tables: *const NveTableView,
    /// Borrowed slice of `scroll_count` [`NveScrollOffset`]s sorted by `node_id`; scroll
    /// containers that are absent have a zero shift.
    pub scroll_offsets: *const NveScrollOffset,
    /// Borrowed slice of `dirty_resource_count` live resource ids (re)defined on `frame_id`,
    /// strictly ascending: created, recycled, or rewritten in place. Host caches keyed by
    /// resource id (decoded images, draw lists) MUST drop these entries; ids absent here kept
    /// their bytes since the previous frame of the same `scene_epoch`.
    pub dirty_resources: *const u32,
    /// Borrowed slice of `moved_count` live node indices not in `dirty_indices` whose box
    /// relative to their parent's rect (origin, width, height) changed on `frame_id`. A host
    /// re-applies only position / size to these. Descendants of a moved node keep their
    /// parent-relative boxes and are not listed, though their absolute `rects` change: hosts
    /// position views relative to their parent (or recompute absolute rects from `rects`).
    pub moved_indices: *const u32,
    /// Borrowed slice of `node_capacity` paragraph slot indices (`NVE_PARAGRAPH_NONE` = not a
    /// paragraph root) for O(1) node-index → paragraph lookup.
    pub node_to_paragraph: *const u32,
    /// Borrowed slice of `paragraph_count` compact live [`NveParagraphSpan`] entries.
    pub paragraphs: *const NveParagraphSpan,
    /// Borrowed slice of `paragraph_run_count` [`NveTextRun`] entries.
    pub paragraph_runs: *const NveTextRun,
    /// Borrowed slice of `paragraph_text_len` UTF-8 bytes for multi-run paragraph concatenation.
    pub paragraph_text: *const u8,
    /// Borrowed slice of `command_count` per-frame [`NveTableCommand`] entries.
    pub commands: *const NveTableCommand,
    /// Borrowed contiguous byte slab referenced by `NveTableCommand::{payload_off, payload_len}`.
    pub command_bytes: *const u8,
    /// Borrowed slice of `overlay_count` [`NveOverlayItem`] entries in back-to-front paint order.
    pub overlays: *const NveOverlayItem,
    /// Borrowed table of `fact_count` [`NveSceneFact`]s, one per [`SceneFact`] in
    /// [`SceneFact::ALL`] order ([INV:scene-facts-registered]).
    pub facts: *const NveSceneFact,
    /// Entries in `facts` (`<= NVE_SCENE_FACT_MAX`).
    pub fact_count: u32,
}

impl Default for NveSceneView {
    fn default() -> Self {
        Self {
            schema_hash: NVE_RUNTIME_SCHEMA_HASH,
            frame_id: 0,
            node_capacity: 0,
            dirty_count: 0,
            removed_count: 0,
            text_slab_len: 0,
            children_slab_len: 0,
            table_count: 0,
            scroll_count: 0,
            scene_epoch: 0,
            dirty_resource_count: 0,
            moved_count: 0,
            paragraph_count: 0,
            paragraph_run_count: 0,
            paragraph_text_len: ByteLen::ZERO,
            command_count: 0,
            command_bytes_len: ByteLen::ZERO,
            overlay_count: 0,
            rows: core::ptr::null(),
            rects: core::ptr::null(),
            text_slab: core::ptr::null(),
            children_slab: core::ptr::null(),
            dirty_indices: core::ptr::null(),
            removed_ids: core::ptr::null(),
            tables: core::ptr::null(),
            scroll_offsets: core::ptr::null(),
            dirty_resources: core::ptr::null(),
            moved_indices: core::ptr::null(),
            node_to_paragraph: core::ptr::null(),
            paragraphs: core::ptr::null(),
            paragraph_runs: core::ptr::null(),
            paragraph_text: core::ptr::null(),
            commands: core::ptr::null(),
            command_bytes: core::ptr::null(),
            overlays: core::ptr::null(),
            facts: core::ptr::null(),
            fact_count: 0,
        }
    }
}
