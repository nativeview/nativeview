//! Layout projection plumbing for [`DeclarativeMotionTickHook`]: feeds the shared
//! [`ProjectionEngine`] from commits (in-process `NodeStore` or C-ABI commit views), post-layout
//! rects, and scroll offsets, and folds its poses into the published overrides.

use nativeview_abi::{NodeId, NvLayoutRect, NvScrollOffset, NV_BOX_KIND_BOX, NV_LAYOUT_FLAG_SCROLL_ONLY};
use nativeview_engine::{LayoutRect, NodePublishOverride};
use nativeview_store::NodeStore;
use nativeview_tables::transform::Transform2D;

use crate::projection::{ProjectionLayout, ProjectionSource};
use crate::spring::MotionPreference;

use super::DeclarativeMotionTickHook;

#[inline]
fn box_rect(rects: &[NvLayoutRect], kinds: &[u8], id: NodeId) -> Option<LayoutRect> {
    let i = id.index();
    let r = *rects.get(i)?;
    (kinds.get(i) == Some(&NV_BOX_KIND_BOX) && r.is_finite())
        .then_some(LayoutRect { x: r.x, y: r.y, width: r.width, height: r.height })
}

/// In-process layout view: published rects plus the store's tree and transforms.
struct StoreLayout<'a> {
    store: &'a NodeStore,
    rects: &'a [NvLayoutRect],
    kinds: &'a [u8],
}

impl ProjectionLayout for StoreLayout<'_> {
    #[inline]
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.store.is_live(id).then(|| box_rect(self.rects, self.kinds, id)).flatten()
    }

    #[inline]
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.store.parent(id)
    }

    #[inline]
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        crate::projection::authored_transform(self.store, id)
    }
}

/// Parents and non-identity authored transforms copied from C-ABI commit views (hosts that
/// drive an app-registered hook over the C ABI have no `NodeStore`).
#[derive(Debug, Clone, Default)]
pub(super) struct TreeCache {
    parents: Vec<NodeId>,
    transforms: Vec<(NodeId, Transform2D)>,
}

impl TreeCache {
    pub(super) fn parents_mut(&mut self) -> &mut Vec<NodeId> {
        &mut self.parents
    }

    /// Records `id`'s authored transform (identity removes it).
    pub(super) fn set_transform(&mut self, id: NodeId, tf: Transform2D) {
        let pos = self.transforms.binary_search_by_key(&id.raw(), |(n, _)| n.raw());
        match (pos, tf.is_identity()) {
            (Ok(i), true) => {
                self.transforms.remove(i);
            }
            (Ok(i), false) => self.transforms[i].1 = tf,
            (Err(i), false) => self.transforms.insert(i, (id, tf)),
            (Err(_), true) => {}
        }
    }
}

struct CachedLayout<'a> {
    tree: &'a TreeCache,
    rects: &'a [NvLayoutRect],
    kinds: &'a [u8],
}

impl ProjectionLayout for CachedLayout<'_> {
    #[inline]
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        box_rect(self.rects, self.kinds, id)
    }

    #[inline]
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.tree.parents.get(id.index()).copied().filter(|p| !p.is_null())
    }

    #[inline]
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        let t = &self.tree.transforms;
        t.binary_search_by_key(&id.raw(), |(n, _)| n.raw()).ok().map(|i| t[i].1)
    }
}

impl DeclarativeMotionTickHook {
    pub(super) fn projection_commit<S: ProjectionSource>(
        &mut self,
        src: &S,
        created: &[NodeId],
        touched: &[NodeId],
        removed: &[NodeId],
        detached: &[NodeId],
    ) {
        self.projection.on_commit(src, created, touched, removed, detached);
        self.projection_dirty();
    }

    /// C-ABI commit: also keeps the tree cache used at layout time current.
    pub(super) fn projection_commit_cached<S: ProjectionSource>(
        &mut self,
        src: &S,
        created: &[NodeId],
        touched: &[NodeId],
        transform_detached: &[NodeId],
        removed: &[NodeId],
    ) {
        for &id in removed {
            self.tree.set_transform(id, Transform2D::IDENTITY);
        }
        for &id in created.iter().chain(touched).chain(transform_detached) {
            let tf = ProjectionSource::transform(src, id).unwrap_or(Transform2D::IDENTITY);
            self.tree.set_transform(id, tf);
        }
    }

    /// A projection attached to an already laid-out node gets no layout pass (the `nv.motion`
    /// change only repaints): replay the last layout for it. Skipped when the commit created
    /// nodes (layout runs anyway, and a reused slot's cached rect would belong to the old node).
    pub(super) fn projection_replay_cached_layout(&mut self, created: &[NodeId]) {
        if !created.is_empty() || !self.projection.needs_layout() || self.cached_rects.is_empty() {
            return;
        }
        let (rects, kinds) = (core::mem::take(&mut self.cached_rects), core::mem::take(&mut self.cached_box_kinds));
        self.projection_layout_cached(&rects, &kinds, 0);
        self.cached_rects = rects;
        self.cached_box_kinds = kinds;
    }

    /// In-process variant of [`Self::projection_replay_cached_layout`].
    pub(super) fn projection_replay_store_layout(&mut self, store: &NodeStore, created: &[NodeId]) {
        if !created.is_empty() || !self.projection.needs_layout() || self.cached_rects.is_empty() {
            return;
        }
        let (rects, kinds) = (core::mem::take(&mut self.cached_rects), core::mem::take(&mut self.cached_box_kinds));
        self.projection_layout(store, &rects, &kinds, 0);
        self.cached_rects = rects;
        self.cached_box_kinds = kinds;
    }

    pub(super) fn projection_layout(&mut self, store: &NodeStore, rects: &[NvLayoutRect], kinds: &[u8], flags: u32) {
        if self.projection.tracked_len() > 0 {
            let scroll_only = flags & NV_LAYOUT_FLAG_SCROLL_ONLY != 0;
            self.projection.on_layout(&StoreLayout { store, rects, kinds }, scroll_only);
        }
        self.apply_pending_projection();
        self.projection_dirty();
    }

    pub(super) fn projection_layout_cached(&mut self, rects: &[NvLayoutRect], kinds: &[u8], flags: u32) {
        if self.projection.tracked_len() > 0 {
            let scroll_only = flags & NV_LAYOUT_FLAG_SCROLL_ONLY != 0;
            let tree = core::mem::take(&mut self.tree);
            self.projection.on_layout(&CachedLayout { tree: &tree, rects, kinds }, scroll_only);
            self.tree = tree;
        }
        self.apply_pending_projection();
        self.projection_dirty();
    }

    /// Applies the scrub / release commands drained since the last layout; `true` when any
    /// reached a flight.
    fn apply_pending_projection(&mut self) -> bool {
        let mut applied = false;
        for cmd in self.pending_projection.drain(..) {
            applied |= self.projection.apply(cmd);
        }
        self.publish_dirty |= applied;
        applied
    }

    pub(super) fn projection_scroll(&mut self, offsets: &[NvScrollOffset]) {
        let moved = self.projection.set_scroll_offsets(
            offsets.iter().filter_map(|o| Some((NodeId::from_raw(o.node_id)?, [o.x, o.y]))),
        );
        if moved {
            self.projection_dirty();
        }
    }

    pub(super) fn projection_tick(&mut self, dt_s: f32) {
        // Without a layout pass to wait for (a scrub `Update`), commands apply on the tick: after
        // a revealed owner matched its source, so a scrub of the flight that match starts is not
        // dropped. A command that changed a pose republishes even when no flight moves (a `Drop`
        // of a held flight, a reduced-motion scrub).
        let mut changed = false;
        if !self.pending_projection.is_empty() && !self.projection.needs_layout() {
            changed = self.projection.match_revealed();
            changed |= self.apply_pending_projection();
        }
        if self.projection.tick(dt_s) || changed {
            self.projection_dirty();
        }
    }

    pub(super) fn projection_preference(&mut self, pref: MotionPreference) {
        self.projection.set_preference(pref);
        self.projection_dirty();
    }

    /// Marks a republish when any pose changed or ended.
    pub(super) fn projection_dirty(&mut self) {
        let mut any = false;
        let promoted = self.projection.drain_changed(|_| any = true);
        self.publish_dirty |= any || promoted || self.projection.has_settled();
    }

    /// Folds `id`'s pose into an override the hook already emits; returns whether it had one.
    pub(super) fn patch_projection(&mut self, ov: &mut NodePublishOverride) -> bool {
        let Some((pose, tf, opacity)) = self.projection.pose_with_base(ov.node) else {
            return false;
        };
        if pose.promote {
            // A promoted node's own `OVERRIDE_RECT` is viewport-space; an anchor glide's is
            // layout-space, so it would land in the wrong place. The flight places the node.
            ov.mask &= !nativeview_engine::OVERRIDE_RECT;
        }
        pose.apply_to(ov, tf, opacity);
        self.proj_emitted.push(ov.node);
        true
    }

    /// Emits overrides for posed nodes the hook did not emit itself, then drains settles.
    pub(super) fn emit_projection(&mut self, mut emit: impl FnMut(NodePublishOverride)) {
        let emitted = core::mem::take(&mut self.proj_emitted);
        self.projection.for_each_pose_with_base(|id, pose, tf, opacity| {
            if !emitted.contains(&id) {
                let mut ov = NodePublishOverride::new(id);
                pose.apply_to(&mut ov, tf, opacity);
                emit(ov);
            }
        });
        self.proj_emitted = emitted;
        self.proj_emitted.clear();
    }

    /// Drains nodes whose pose ended (both their `Visual` and `Transform` rows republish).
    pub(super) fn drain_projection_settled(&mut self, mut f: impl FnMut(NodeId)) {
        self.projection.drain_settled(&mut f);
    }
}
