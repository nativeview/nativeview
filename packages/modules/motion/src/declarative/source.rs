//! Zero-cost [`MotionSource`] abstraction shared by in-process [`NodeStore`] and C-ABI
//! [`NvCommitView`] declarative motion tracking.

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{ColorRgba, Key64, NodeId, NvBufferSlice, NvCommitView, NvNodeRow, NvRuntimeStatus};
use nativeview_store::{FlatResource, NodeStore, NvTable, ValidatedWords};
use nativeview_tables::filter::FilterListRes;
use nativeview_tables::shape::{BoxShapeRes, RECT_SHAPE_WORDS};
use nativeview_tables::tables::{Responsive, TextContent, Transform, Typography, Visual};
use nativeview_tables::transform::Transform2D;

use crate::keyframes::{Animations, AnimationsView};
use crate::pose::{MotionPose, StartingPose, StartingPoseView};
use crate::presence::{read_presence_motion, PresenceMotion};
use crate::projection::LayoutProjection;
use crate::scroll_anim::{ScrollAnimations, ScrollAnimationsView};
use crate::table::{
    resolve_transition_for, resolve_transition_from_bytes, Motion, TransitionProperty,
    TransitionSpec, Transitions,
};

use crate::engine::{ChannelValues, CornerValue};

pub(crate) trait MotionSource {
    fn is_live(&self, id: NodeId) -> bool;
    fn has_motion(&self, id: NodeId) -> bool;
    fn has_scroll_animations(&self, id: NodeId) -> bool;
    fn read_scroll_animations_into(&self, id: NodeId, out: &mut Vec<u32>) -> bool;
    /// The name of `id` as a scroll container, 0 without one.
    fn scroll_name(&self, id: NodeId) -> u64;
    fn is_anchored(&self, id: NodeId) -> bool;
    fn read_targets(&self, id: NodeId) -> ChannelValues;
    fn resolve_spec(&self, id: NodeId, prop: TransitionProperty) -> Option<TransitionSpec>;
    /// Copies `id`'s validated [`Animations`] words into `out` (cleared when none).
    fn read_animations_into(&self, id: NodeId, out: &mut Vec<u32>);
    /// `id`'s `@starting-style` mount entry pose.
    fn read_starting_pose(&self, id: NodeId) -> Option<MotionPose>;
    /// `id`'s enter/exit presence motion.
    fn read_presence(&self, id: NodeId) -> Option<PresenceMotion>;
}

impl MotionSource for NodeStore {
    #[inline]
    fn is_live(&self, id: NodeId) -> bool {
        NodeStore::is_live(self, id)
    }

    #[inline]
    fn has_motion(&self, id: NodeId) -> bool {
        self.has::<Motion>(id)
    }

    #[inline]
    fn has_scroll_animations(&self, id: NodeId) -> bool {
        self.try_row::<Motion>(id)
            .is_some_and(|m| !m.scroll_animations().is_none())
    }

    fn read_scroll_animations_into(&self, id: NodeId, out: &mut Vec<u32>) -> bool {
        let Some(row) = self.try_row::<Motion>(id) else {
            let changed = !out.is_empty();
            out.clear();
            return changed;
        };
        let Some(specs) = self.resource::<ScrollAnimations>(row.scroll_animations()) else {
            let changed = !out.is_empty();
            out.clear();
            return changed;
        };
        let words = specs.words();
        if out.as_slice() == words {
            return false;
        }
        out.clear();
        out.extend_from_slice(words);
        true
    }

    #[inline]
    fn scroll_name(&self, id: NodeId) -> u64 {
        self.try_row::<Motion>(id).map_or(0, |m| m.scroll_name())
    }

    #[inline]
    fn is_anchored(&self, id: NodeId) -> bool {
        self.try_row::<Responsive>(id)
            .is_some_and(|r| r.has_anchor_target())
    }

    #[inline]
    fn read_targets(&self, id: NodeId) -> ChannelValues {
        ChannelValues::authored(self, id)
    }

    #[inline]
    fn resolve_spec(&self, id: NodeId, prop: TransitionProperty) -> Option<TransitionSpec> {
        let row = self.try_row::<Motion>(id)?;
        let specs = self.resource::<Transitions>(row.transitions())?;
        resolve_transition_for(specs.iter(), prop)
    }

    fn read_animations_into(&self, id: NodeId, out: &mut Vec<u32>) {
        out.clear();
        if let Some(v) = self.try_row::<Motion>(id).and_then(|r| self.resource::<Animations>(r.animations())) {
            out.extend_from_slice(v.words());
        }
    }

    fn read_starting_pose(&self, id: NodeId) -> Option<MotionPose> {
        let row = self.try_row::<Motion>(id)?;
        self.resource::<StartingPose>(row.starting_pose()).map(StartingPoseView::pose)
    }

    #[inline]
    fn read_presence(&self, id: NodeId) -> Option<PresenceMotion> {
        read_presence_motion(self, id)
    }
}

/// Zero-copy, zero-allocation [`MotionSource`] borrowing a synchronous [`NvCommitView`].
pub(super) struct CommitViewSource<'a> {
    commit: &'a NvCommitView,
    rows: &'a [NvNodeRow],
    visual: Option<&'a NvTableView>,
    typography: Option<&'a NvTableView>,
    text: Option<&'a NvTableView>,
    transform: Option<&'a NvTableView>,
    responsive: Option<&'a NvTableView>,
    motion: Option<&'a NvTableView>,
}

#[inline]
fn table_key_of(view: &NvTableView) -> u64 {
    u64::from(view.key_lo) | (u64::from(view.key_hi) << 32)
}

#[inline]
fn row_has_slot(row: &NvNodeRow, slot: u32) -> bool {
    let s = slot as usize;
    s < 128 && (row.table_set[s / 32] & (1u32 << (s % 32))) != 0
}

#[inline]
unsafe fn slice_from_raw<'a, T>(ptr: *const T, len: u32) -> &'a [T] {
    if ptr.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: Caller guarantees `ptr` points to `len` valid `T`s for `'a`.
        unsafe { core::slice::from_raw_parts(ptr, len as usize) }
    }
}

impl<'a> CommitViewSource<'a> {
    /// Borrows `commit` and locates the published table views (`Visual`, `Typography`, `TextContent`,
    /// `Transform`, `Responsive`, `Motion`) in O(table_count) with 0 allocs.
    ///
    /// # Safety
    /// All non-null pointers inside `commit` must remain valid for `'a`.
    pub(super) unsafe fn new(commit: &'a NvCommitView) -> Self {
        // SAFETY: Caller guarantees `commit.rows` is valid for `node_capacity` entries for `'a`.
        let rows = unsafe { slice_from_raw(commit.rows, commit.node_capacity) };
        // SAFETY: Caller guarantees `commit.tables` is valid for `table_count` entries for `'a`.
        let tables = unsafe { slice_from_raw(commit.tables, commit.table_count) };
        let visual_key = Visual::DESC.key.0;
        let typo_key = Typography::DESC.key.0;
        let tf_key = Transform::DESC.key.0;
        let resp_key = Responsive::DESC.key.0;
        let motion_key = Motion::DESC.key.0;
        let mut visual = None;
        let mut typography = None;
        let mut text = None;
        let mut transform = None;
        let mut responsive = None;
        let mut motion = None;
        for t in tables {
            let k = table_key_of(t);
            if k == visual_key {
                visual = Some(t);
            } else if k == TextContent::DESC.key.0 {
                text = Some(t);
            } else if k == typo_key {
                typography = Some(t);
            } else if k == tf_key {
                transform = Some(t);
            } else if k == resp_key {
                responsive = Some(t);
            } else if k == motion_key {
                motion = Some(t);
            }
        }
        Self {
            commit,
            rows,
            visual,
            typography,
            text,
            transform,
            responsive,
            motion,
        }
    }

    #[inline]
    pub(super) fn created(&self) -> &'a [NodeId] {
        // SAFETY: `commit.created` is valid for `created_count` entries for `'a`.
        unsafe { slice_from_raw(self.commit.created, self.commit.created_count) }
    }

    #[inline]
    pub(super) fn touched(&self) -> &'a [NodeId] {
        // SAFETY: `commit.touched` is valid for `touched_count` entries for `'a`.
        unsafe { slice_from_raw(self.commit.touched, self.commit.touched_count) }
    }

    #[inline]
    pub(super) fn removed(&self) -> &'a [NodeId] {
        // SAFETY: `commit.removed` is valid for `removed_count` entries for `'a`.
        unsafe { slice_from_raw(self.commit.removed, self.commit.removed_count) }
    }

    #[inline]
    pub(super) fn motion_detached(&self) -> &'a [NodeId] {
        self.motion.map_or(&[], |v| {
            // SAFETY: `v.detached_owners` is valid for `detached_count` entries for `'a`.
            unsafe { slice_from_raw(v.detached_owners, v.detached_count) }
        })
    }

    #[inline]
    pub(super) fn transform_detached(&self) -> &'a [NodeId] {
        self.transform.map_or(&[], |v| {
            // SAFETY: `v.detached_owners` is valid for `detached_count` entries for `'a`.
            unsafe { slice_from_raw(v.detached_owners, v.detached_count) }
        })
    }

    #[inline]
    pub(super) fn typography_detached(&self) -> &'a [NodeId] {
        self.typography.map_or(&[], |v| {
            // SAFETY: `v.detached_owners` is valid for `detached_count` entries for `'a`.
            unsafe { slice_from_raw(v.detached_owners, v.detached_count) }
        })
    }

    #[inline]
    pub(super) fn responsive_detached(&self) -> &'a [NodeId] {
        self.responsive.map_or(&[], |v| {
            // SAFETY: `v.detached_owners` is valid for `detached_count` entries for `'a`.
            unsafe { slice_from_raw(v.detached_owners, v.detached_count) }
        })
    }

    /// Copies every slot's parent `NodeId` from `commit.rows` into `out` (0 allocs once warm).
    pub(super) fn copy_parents_into(&self, out: &mut Vec<NodeId>) {
        out.clear();
        out.reserve(self.rows.len());
        for row in self.rows {
            out.push(row.parent);
        }
    }

    #[inline]
    fn live_row(&self, id: NodeId) -> Option<&'a NvNodeRow> {
        if id.is_null() {
            return None;
        }
        let row = self.rows.get(id.index())?;
        (row.is_live() && row.generation == id.generation()).then_some(row)
    }

    /// Payload bytes of the `kind` resource referenced by `id`'s `nv.motion` word `word`, valid for
    /// the duration of `on_commit`.
    fn motion_resource_bytes(&self, id: NodeId, word: u8, kind: Key64) -> Option<&'a [u8]> {
        let view = self.motion?;
        let w = self.table_row_words(view, id, Motion::DESC.words())?;
        self.resource_bytes(w[word as usize], kind)
    }

    /// Payload bytes of resource `res_id` when it is a live `kind` resource, valid for the
    /// duration of `on_commit`.
    fn resource_bytes(&self, res_id: u32, kind: Key64) -> Option<&'a [u8]> {
        if res_id == 0 {
            return None;
        }
        let query = self.commit.resource_payload?;
        let mut got = 0u64;
        let mut payload = NvBufferSlice::EMPTY;
        // SAFETY: `resource_ctx` and `resource_payload` live for the duration of `on_commit`.
        let rc = unsafe { query(self.commit.resource_ctx, res_id, &raw mut got, &raw mut payload) };
        if rc != NvRuntimeStatus::Ok.as_i32()
            || got != kind.0
            || payload.ptr.is_null()
            || payload.len == 0
            || !payload.len.is_multiple_of(4)
        {
            return None;
        }
        // SAFETY: Runtime guarantees `payload.ptr..payload.len` is readable during `on_commit`.
        Some(unsafe { core::slice::from_raw_parts(payload.ptr, payload.len) })
    }

    fn table_row_words(&self, view: &'a NvTableView, id: NodeId, min_words: usize) -> Option<&'a [u32]> {
        let node_row = self.live_row(id)?;
        if !row_has_slot(node_row, view.slot) {
            return None;
        }
        let words = view.words as usize;
        if words < min_words || view.rows.is_null() {
            return None;
        }
        let row_idx = if view.owners.is_null() {
            // Dense table: row index == node index.
            let idx = id.index();
            if idx >= view.row_count as usize {
                return None;
            }
            idx
        } else {
            // Sparse table: O(1) paged node-index -> row+1 lookup.
            let idx = id.index();
            let dir_idx = idx >> NV_ROW_INDEX_PAGE_BITS;
            if dir_idx >= view.row_index_dir_len as usize
                || view.row_index_dir.is_null()
                || view.row_index_pages.is_null()
            {
                return None;
            }
            // SAFETY: `view.row_index_dir` is non-null and valid for `row_index_dir_len` entries for `'a`.
            let dir = unsafe { slice_from_raw(view.row_index_dir, view.row_index_dir_len) };
            let page = dir[dir_idx];
            if page == NV_ROW_INDEX_NO_PAGE || page >= view.row_index_page_count {
                return None;
            }
            let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
            let page_off = (page as usize)
                .checked_mul(page_len)?
                .checked_add(idx & (page_len - 1))?;
            let total_entries = (view.row_index_page_count as usize).checked_mul(page_len)?;
            if page_off >= total_entries {
                return None;
            }
            // SAFETY: `view.row_index_pages` is non-null and holds `row_index_page_count * PAGE_LEN` entries for `'a`.
            let pages = unsafe { core::slice::from_raw_parts(view.row_index_pages, total_entries) };
            let entry = pages[page_off];
            if entry == 0 {
                return None;
            }
            let r = (entry - 1) as usize;
            if r >= view.row_count as usize {
                return None;
            }
            // SAFETY: `view.owners` is non-null and valid for `row_count` entries for `'a`.
            let owners = unsafe { slice_from_raw(view.owners, view.row_count) };
            if owners[r] != id {
                return None;
            }
            r
        };
        let total_words = (view.row_count as usize).checked_mul(words)?;
        let start = row_idx.checked_mul(words)?;
        let end = start.checked_add(words)?;
        if end > total_words {
            return None;
        }
        // SAFETY: `view.rows` is non-null and holds `row_count * words` `u32` words for `'a`.
        let all_words = unsafe { core::slice::from_raw_parts(view.rows, total_words) };
        Some(&all_words[start..end])
    }
}

impl MotionSource for CommitViewSource<'_> {
    #[inline]
    fn is_live(&self, id: NodeId) -> bool {
        self.live_row(id).is_some()
    }

    #[inline]
    fn has_motion(&self, id: NodeId) -> bool {
        let (Some(view), Some(row)) = (self.motion, self.live_row(id)) else {
            return false;
        };
        row_has_slot(row, view.slot)
    }

    #[inline]
    fn has_scroll_animations(&self, id: NodeId) -> bool {
        let Some(view) = self.motion else {
            return false;
        };
        self.table_row_words(view, id, Motion::DESC.words())
            .is_some_and(|w| w[Motion::SCROLL_ANIMATIONS.word() as usize] != 0)
    }

    fn read_scroll_animations_into(&self, id: NodeId, out: &mut Vec<u32>) -> bool {
        let Some(bytes) = self.motion_resource_bytes(id, Motion::SCROLL_ANIMATIONS.word(), ScrollAnimations::KIND)
        else {
            let changed = !out.is_empty();
            out.clear();
            return changed;
        };
        let word_len = bytes.len() / 4;
        if out.len() == word_len
            && out
                .iter()
                .zip(bytes.as_chunks::<4>().0)
                .all(|(&prev, &b)| prev == u32::from_le_bytes(b))
        {
            return false;
        }
        ScrollAnimationsView::copy_validated_bytes_into(bytes, out);
        true
    }

    #[inline]
    fn scroll_name(&self, id: NodeId) -> u64 {
        let at = Motion::SCROLL_NAME.word() as usize;
        let row = self.motion.and_then(|view| self.table_row_words(view, id, Motion::DESC.words()));
        row.map_or(0, |w| Key64::from_halves(w[at], w[at + 1]).0)
    }

    #[inline]
    fn is_anchored(&self, id: NodeId) -> bool {
        let Some(view) = self.responsive else {
            return false;
        };
        let Some(w) = self.table_row_words(view, id, Responsive::DESC.words()) else {
            return false;
        };
        // `Str` fields occupy two consecutive words: `{ offset, len }`.
        w[Responsive::ANCHOR_TARGET.word() as usize + 1] != 0
    }

    fn read_targets(&self, id: NodeId) -> ChannelValues {
        let mut out = ChannelValues::default();
        if let Some(view) = self.visual
            && let Some(w) = self.table_row_words(view, id, Visual::DESC.words())
        {
            out.background = ColorRgba::from(Visual::BACKGROUND.get(w));
            out.border_color = ColorRgba::from(Visual::BORDER_COLOR.get(w));
            out.border_radius = Visual::BORDER_RADIUS.get(w);
            out.opacity = Visual::OPACITY.get(w);
            let shape_res = w[Visual::BORDER_SHAPE.word() as usize];
            let corner_shape = Visual::CORNER_SHAPE.get(w);
            let corner_curve = Visual::CORNER_CURVE.get(w);
            out.corners = match self.resource_bytes(shape_res, BoxShapeRes::KIND) {
                Some(bytes) => ValidatedWords::<BoxShapeRes>::with_le_bytes(
                    bytes,
                    RECT_SHAPE_WORDS,
                    |vw| {
                        CornerValue::of_shaped(
                            Some(BoxShapeRes::view(vw)),
                            out.border_radius,
                            corner_shape,
                            corner_curve,
                        )
                    },
                )
                .unwrap_or_else(|| {
                    CornerValue::scalar_shaped(out.border_radius, corner_shape, corner_curve)
                }),
                None => CornerValue::scalar_shaped(out.border_radius, corner_shape, corner_curve),
            };
            let list = |res: u32| {
                self.resource_bytes(res, FilterListRes::KIND)
                    .and_then(|bytes| {
                        ValidatedWords::<FilterListRes>::with_le_bytes(bytes, FilterListRes::MAX_WORDS, |vw| {
                            FilterListRes::view(vw).functions()
                        })
                    })
                    .unwrap_or_default()
            };
            out.filter = list(w[Visual::FILTER.word() as usize]);
            out.backdrop_filter = list(w[Visual::BACKDROP_FILTER.word() as usize]);
        }
        if let Some(view) = self.typography
            && let Some(w) = self.table_row_words(view, id, Typography::DESC.words())
        {
            out.text_color = ColorRgba::from(Typography::COLOR.get(w));
        }
        if let Some(view) = self.transform
            && let Some(w) = self.table_row_words(view, id, Transform::DESC.words())
        {
            out.transform = Transform2D::from_words(w);
        }
        out
    }

    fn resolve_spec(&self, id: NodeId, prop: TransitionProperty) -> Option<TransitionSpec> {
        let bytes = self.motion_resource_bytes(id, Motion::TRANSITIONS.word(), Transitions::KIND)?;
        resolve_transition_from_bytes(bytes, prop)
    }

    fn read_animations_into(&self, id: NodeId, out: &mut Vec<u32>) {
        match self.motion_resource_bytes(id, Motion::ANIMATIONS.word(), Animations::KIND) {
            Some(bytes) => {
                AnimationsView::copy_validated_bytes_into(bytes, out);
            }
            None => out.clear(),
        }
    }

    fn read_starting_pose(&self, id: NodeId) -> Option<MotionPose> {
        StartingPose::decode_bytes(self.motion_resource_bytes(id, Motion::STARTING_POSE.word(), StartingPose::KIND)?)
    }

    fn read_presence(&self, id: NodeId) -> Option<PresenceMotion> {
        PresenceMotion::decode_bytes(self.motion_resource_bytes(id, Motion::PRESENCE.word(), PresenceMotion::KIND)?)
    }
}

impl crate::projection::ProjectionSource for CommitViewSource<'_> {
    fn text_owners(&self) -> &[NodeId] {
        let Some(view) = self.text else { return &[] };
        // SAFETY: the sparse text table supplies one owner per row for the commit borrow.
        unsafe { slice_from_raw(view.owners, view.row_count) }
    }

    fn box_parent(&self, id: NodeId) -> Option<NodeId> {
        let row = self.live_row(id)?;
        (!row.is_inline() && !row.parent.is_null()).then_some(row.parent)
    }

    #[inline]
    fn is_live(&self, id: NodeId) -> bool {
        self.live_row(id).is_some()
    }

    fn projection(&self, id: NodeId) -> Option<LayoutProjection> {
        let bytes = self.motion_resource_bytes(id, Motion::PROJECTION.word(), LayoutProjection::KIND)?;
        LayoutProjection::decode_bytes(bytes).filter(|p| !p.is_empty())
    }

    fn border_radius(&self, id: NodeId) -> f32 {
        self.visual
            .and_then(|v| self.table_row_words(v, id, Visual::DESC.words()))
            .map_or(0.0, |w| Visual::BORDER_RADIUS.get(w))
    }

    fn opacity(&self, id: NodeId) -> f32 {
        self.visual
            .and_then(|v| self.table_row_words(v, id, Visual::DESC.words()))
            .map_or(1.0, |w| Visual::OPACITY.get(w))
    }

    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        let w = self.table_row_words(self.transform?, id, Transform::DESC.words())?;
        Some(Transform2D::from_words(w))
    }
}
