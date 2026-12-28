//! [`NvSceneView`]: the one zero-copy scene every host reads, borrowed between `scene_acquire`
//! and `scene_release`.

use nativeview_abi_macros::NvAbi;

use crate::id::ByteLen;
use crate::table::NvTableView;

use super::{
    NvAnimKeyframe, NvCompositorAnimation, NvLayoutRect, NvNodeRow, NvOverlayItem,
    NvParagraphSpan, NvParamOverride, NvSceneFact, NvScrollOffset, NvTextRun,
    NV_RUNTIME_SCHEMA_HASH,
};

/// Zero-copy borrowed scene view guarded by `scene_acquire` / `scene_release`.
///
/// Exposes `NodeStore`'s dense `NvNodeRow` array, dense absolute pre-scroll `NvLayoutRect`
/// array, `text_slab`, `children_slab`, per-frame `dirty_indices` / `removed_ids`, published
/// `NvTableView`s, and per-container `NvScrollOffset`s straight from the store's slabs (no
/// per-node intermediate record).
///
/// `align(8)` keeps one layout on every data model (`(88 + 19 pointers + 16)` rounded to 8 bytes:
/// 256 on 64-bit, 184 on 32-bit), also on i686, whose `u64` aligns to 4.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, NvAbi)]
pub struct NvSceneView {
    /// Must equal [`NV_RUNTIME_SCHEMA_HASH`].
    #[nativeview_abi(offset = 0)]
    pub schema_hash: u64,
    /// Monotonic frame counter.
    #[nativeview_abi(offset = 8)]
    pub frame_id: u64,
    /// Slot capacity of `rows` and `rects` (slot 0 is reserved null; live indices are `1..node_capacity`).
    #[nativeview_abi(offset = 16)]
    pub node_capacity: u32,
    /// Count of modified node slot indices in `dirty_indices`.
    #[nativeview_abi(offset = 20)]
    pub dirty_count: u32,
    /// Count of removed `NodeId` values in `removed_ids`.
    #[nativeview_abi(offset = 24)]
    pub removed_count: u32,
    /// Byte length of UTF-8 `text_slab`.
    #[nativeview_abi(offset = 28)]
    pub text_slab_len: u32,
    /// Element count (`u32` entries) of `children_slab`.
    #[nativeview_abi(offset = 32)]
    pub children_slab_len: u32,
    /// Number of published [`NvTableView`] descriptors in `tables`.
    #[nativeview_abi(offset = 36)]
    pub table_count: u32,
    /// Number of [`NvScrollOffset`]s in `scroll_offsets`.
    #[nativeview_abi(offset = 40)]
    pub scroll_count: u32,
    /// Bumped whenever the runtime discards its scene (app attach / swap / detach, pairing
    /// connect / disconnect, keyframe or wire-error reset): every node id, resource id, and host
    /// cache from an earlier epoch is stale, even if the same ids reappear.
    #[nativeview_abi(offset = 44)]
    pub scene_epoch: u32,
    /// Count of resource ids in `dirty_resources`.
    #[nativeview_abi(offset = 48)]
    pub dirty_resource_count: u32,
    /// Count of moved node slot indices in `moved_indices`.
    #[nativeview_abi(offset = 52)]
    pub moved_count: u32,
    /// Number of compact live [`NvParagraphSpan`] entries in `paragraphs`.
    #[nativeview_abi(offset = 56)]
    pub paragraph_count: u32,
    /// Element count of `paragraph_runs`.
    #[nativeview_abi(offset = 60)]
    pub paragraph_run_count: u32,
    /// Byte length of concatenated UTF-8 `paragraph_text`.
    #[nativeview_abi(offset = 64, c_type = "NvByteLen")]
    pub paragraph_text_len: ByteLen,
    /// Number of open top-layer [`NvOverlayItem`] entries in `overlays` (back-to-front paint order).
    #[nativeview_abi(offset = 68)]
    pub overlay_count: u32,
    /// Monotonic non-zero epoch bumped on every mutation to `text_slab` (`0` = uncached / always validate).
    #[nativeview_abi(offset = 72)]
    pub text_slab_epoch: u64,
    /// Monotonic non-zero epoch bumped on every mutation to paragraph slabs (`0` = uncached / always validate).
    #[nativeview_abi(offset = 80)]
    pub paragraph_epoch: u64,
    /// Borrowed slice of `node_capacity` [`NvNodeRow`] headers directly from `NodeStore`.
    pub rows: *const NvNodeRow,
    /// Borrowed slice of `node_capacity` [`NvLayoutRect`] boxes indexed by `NodeIndex`.
    pub rects: *const NvLayoutRect,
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
    /// Borrowed slice of `table_count` [`NvTableView`] table views.
    pub tables: *const NvTableView,
    /// Borrowed slice of `scroll_count` [`NvScrollOffset`]s sorted by `node_id`; scroll
    /// containers that are absent have a zero shift.
    pub scroll_offsets: *const NvScrollOffset,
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
    /// Borrowed slice of `node_capacity` paragraph slot indices (`NV_PARAGRAPH_NONE` = not a
    /// paragraph root) for O(1) node-index → paragraph lookup.
    pub node_to_paragraph: *const u32,
    /// Borrowed slice of `paragraph_count` compact live [`NvParagraphSpan`] entries.
    pub paragraphs: *const NvParagraphSpan,
    /// Borrowed slice of `paragraph_run_count` [`NvTextRun`] entries.
    pub paragraph_runs: *const NvTextRun,
    /// Borrowed slice of `paragraph_text_len` UTF-8 bytes for multi-run paragraph concatenation.
    pub paragraph_text: *const u8,
    /// Borrowed slice of `overlay_count` [`NvOverlayItem`] entries in back-to-front paint order.
    pub overlays: *const NvOverlayItem,
    /// Borrowed table of `fact_count` [`NvSceneFact`]s, one per [`super::SceneFact`] in
    /// [`super::SceneFact::ALL`] order ([INV:scene-facts-registered]).
    pub facts: *const NvSceneFact,
    /// Entries in `facts` (`<= NV_SCENE_FACT_MAX`).
    pub fact_count: u32,
    /// Number of active compositor-offloaded [`NvCompositorAnimation`] tracks in `compositor_animations`.
    pub compositor_animation_count: u32,
    /// Borrowed slice of `compositor_animation_count` [`NvCompositorAnimation`] tracks.
    pub compositor_animations: *const NvCompositorAnimation,
    /// Borrowed slice of `anim_keyframe_count` [`NvAnimKeyframe`] stops indexed by `compositor_animations`.
    pub anim_keyframes: *const NvAnimKeyframe,
    /// Number of [`NvAnimKeyframe`] entries in `anim_keyframes`.
    pub anim_keyframe_count: u32,
    /// Number of [`NvParamOverride`] entries in `param_overrides`.
    pub param_override_count: u32,
    /// Borrowed slice of `param_override_count` [`NvParamOverride`] entries sorted strictly
    /// ascending by `(node_id.raw(), key)`.
    pub param_overrides: *const NvParamOverride,
}

impl Default for NvSceneView {
    fn default() -> Self {
        Self {
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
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
            overlay_count: 0,
            text_slab_epoch: 0,
            paragraph_epoch: 0,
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
            overlays: core::ptr::null(),
            facts: core::ptr::null(),
            fact_count: 0,
            compositor_animation_count: 0,
            compositor_animations: core::ptr::null(),
            anim_keyframes: core::ptr::null(),
            anim_keyframe_count: 0,
            param_override_count: 0,
            param_overrides: core::ptr::null(),
        }
    }
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(NvSceneView, text_slab_epoch) == 72);
    assert!(offset_of!(NvSceneView, paragraph_epoch) == 80);
    assert!(offset_of!(NvSceneView, rows) == 88);
    assert!(size_of::<NvSceneView>().is_multiple_of(8));
    assert!(offset_of!(NvSceneView, fact_count) == 88 + 16 * size_of::<*const u8>());
    assert!(offset_of!(NvSceneView, compositor_animation_count) == 88 + 16 * size_of::<*const u8>() + 4);
    assert!(offset_of!(NvSceneView, compositor_animations) == 88 + 16 * size_of::<*const u8>() + 8);
    assert!(offset_of!(NvSceneView, anim_keyframes) == 88 + 17 * size_of::<*const u8>() + 8);
    assert!(offset_of!(NvSceneView, anim_keyframe_count) == 88 + 18 * size_of::<*const u8>() + 8);
    assert!(offset_of!(NvSceneView, param_override_count) == 88 + 18 * size_of::<*const u8>() + 12);
    assert!(offset_of!(NvSceneView, param_overrides) == 88 + 18 * size_of::<*const u8>() + 16);
    assert!(size_of::<NvSceneView>() == (88 + 19 * size_of::<*const u8>() + 16).next_multiple_of(8));
};
