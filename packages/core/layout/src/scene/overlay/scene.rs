//! Top-layer floating [`Overlay`] reconciliation and visual-rect queries on [`LaidOutScene`].
//!
//! Resolves viewport-space top-layer origins for every hoisted `nv.overlay` root of the layout
//! engine's [`crate::TopLayerIndex`] using reusable zero-alloc dense storage. [`super::place`]
//! resolves each of them.

use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    DebugId, Layout as NvLayout, Overlay, Position as NvPosition, ResolvedAnchorFallback, Responsive,
    Transform as TransformTable,
};
use nativeview_tables::transform::Transform2D;

use crate::anchor::AnchorIndex;
use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::LaidOutScene;
use super::resolved::{ResolvedOverlay, topmost_modal_index};

const OVERLAY_NONE: u32 = u32::MAX;

/// Reusable zero-allocation top-layer overlay state owned by [`LaidOutScene`].
#[derive(Debug, Clone, Default)]
pub struct OverlayState {
    resolved: Vec<ResolvedOverlay>,
    /// Dense `NodeId::index() -> index into resolved` (`OVERLAY_NONE` when absent).
    node_to_overlay: Vec<u32>,
    /// `TopLayerIndex::generation` the resolved set was built from.
    top_layer_generation: u64,
    /// Reusable scoped anchor index (`Responsive::anchor_name` + `DebugId::id`) rebuilt only when
    /// open anchored overlays exist (0 steady-state allocations).
    anchor_index: AnchorIndex,
    /// Reusable buffer forwarding `(overlay_node, ResolvedAnchorFallback)` to the layout engine.
    pub(crate) fallback_scratch: Vec<(NodeId, ResolvedAnchorFallback)>,
    /// Reusable buffer of `(anchor_node, visual_rect)` for `position: fixed` in-tree anchors.
    pub(crate) scene_anchor_rects: Vec<(NodeId, LayoutRect)>,
    /// Set by `reconcile_overlays_with_transform` when a layout-affecting anchored-fallback rule
    /// flipped on an overlay descendant, or something outside of an overlay has to follow its new
    /// size: the commit runs another layout pass.
    pub(crate) needs_layout: bool,
    /// Resolved anchor `NodeId`s for currently open anchored overlays (empty when only unanchored
    /// modals or zero overlays are open), enabling O(1) composite-frame gating.
    anchored_nodes: Vec<NodeId>,
    /// Index in `resolved` (paint order) of the last modal.
    topmost_modal: Option<u32>,
    /// Monotonic count of completed full overlay reconcile passes (diagnostic & regression guard).
    reconcile_count: u64,
    /// Monotonic generation bumped whenever open overlay state changes (invalidates `stacking_cache`).
    generation: u64,
}

impl OverlayState {
    /// Returns the monotonic generation counter bumped whenever open overlay state changes.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the total number of overlay reconciliation passes executed.
    #[inline]
    pub fn reconcile_count(&self) -> u64 {
        self.reconcile_count
    }

    /// Returns the slice of open overlay node IDs currently anchored to another node.
    #[inline]
    pub fn anchored_nodes(&self) -> &[NodeId] {
        &self.anchored_nodes
    }

    #[inline]
    fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    /// Returns all currently open top-layer overlays in back-to-front paint order.
    #[inline]
    pub fn open_overlays(&self) -> &[ResolvedOverlay] {
        &self.resolved
    }

    /// Looks up the [`ResolvedOverlay`] for `id` in O(1), or `None` if not open.
    #[inline]
    pub fn get(&self, id: NodeId) -> Option<ResolvedOverlay> {
        let &idx = self.node_to_overlay.get(id.index())?;
        if idx == OVERLAY_NONE {
            return None;
        }
        let ro = *self.resolved.get(idx as usize)?;
        (ro.node == id).then_some(ro)
    }

    /// Returns `true` if `id` is currently an open top-layer overlay.
    #[inline]
    pub fn is_open_overlay(&self, id: NodeId) -> bool {
        self.get(id).is_some()
    }

    /// Clears all resolved overlays and anchor indices, bumping [`Self::generation`].
    #[inline]
    pub fn clear(&mut self) {
        self.topmost_modal = None;
        for ro in &self.resolved {
            let i = ro.node.index();
            if i < self.node_to_overlay.len() {
                self.node_to_overlay[i] = OVERLAY_NONE;
            }
        }
        self.resolved.clear();
        // Never a real generation: the next gated reconcile always runs.
        self.top_layer_generation = u64::MAX;
        self.anchor_index.clear();
        self.fallback_scratch.clear();
        self.scene_anchor_rects.clear();
        self.needs_layout = false;
        self.anchored_nodes.clear();
        self.bump_generation();
    }

    /// The topmost (last painted) resolved modal.
    #[inline]
    pub fn topmost_modal(&self) -> Option<NodeId> {
        self.topmost_modal.map(|i| self.resolved[i as usize].node)
    }

    /// Paint-order index in [`Self::open_overlays`] of the topmost resolved modal, in O(1).
    #[inline]
    pub fn topmost_modal_index(&self) -> Option<usize> {
        self.topmost_modal.map(|i| i as usize)
    }

    /// `true` when a modal is resolved and `id`'s nearest resolved ancestor-or-self overlay is
    /// painted below the topmost modal, or there is none (the background): HTML modal-dialog
    /// `inert`. O(depth) with an O(1) paint position per hop. Non-modal backdrop scrims block
    /// pointers in hit-testing but make nothing inert.
    pub fn is_inert_under_modal(&self, store: &NodeStore, id: NodeId) -> bool {
        let Some(modal) = self.topmost_modal else {
            return false;
        };
        let mut cur = id;
        for _ in 0..MAX_TREE_DEPTH {
            if let Some(&pos) = self.node_to_overlay.get(cur.index())
                && pos != OVERLAY_NONE
                && self.resolved[pos as usize].node == cur
            {
                return pos < modal;
            }
            match store.parent(cur) {
                Some(p) if p != cur => cur = p,
                _ => return true,
            }
        }
        true
    }

    fn clear_indices(&mut self) {
        let had = !self.resolved.is_empty();
        self.topmost_modal = None;
        for ro in &self.resolved {
            let i = ro.node.index();
            if i < self.node_to_overlay.len() {
                self.node_to_overlay[i] = OVERLAY_NONE;
            }
        }
        self.resolved.clear();
        self.anchored_nodes.clear();
        if had {
            self.bump_generation();
        }
    }

    fn set_index(&mut self, id: NodeId, idx: u32) {
        let i = id.index();
        if i >= self.node_to_overlay.len() {
            self.node_to_overlay.resize(i + 1, OVERLAY_NONE);
        }
        self.node_to_overlay[i] = idx;
    }

    #[inline]
    pub(crate) fn take_needs_layout(&mut self) -> bool {
        core::mem::take(&mut self.needs_layout)
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Open top-layer overlays in deterministic document paint order.
    #[inline]
    pub fn open_overlays(&self) -> &[ResolvedOverlay] {
        self.overlays.open_overlays()
    }

    /// Reconciled top-layer geometry for `id` if it is currently an open [`Overlay`].
    #[inline]
    pub fn resolved_overlay(&self, id: NodeId) -> Option<ResolvedOverlay> {
        self.overlays.get(id)
    }

    /// Monotonic count of completed full overlay reconcile passes.
    #[inline]
    pub fn overlay_reconcile_count(&self) -> u64 {
        self.overlays.reconcile_count()
    }

    /// Returns `true` iff any open anchored overlay's resolved anchor (or one of its DOM
    /// ancestors) is present in `dirty_nodes`. O(1) `false` when no anchored overlays are open
    /// (e.g., no overlays or only unanchored modals).
    pub fn any_overlay_anchor_affected(&self, store: &NodeStore, dirty_nodes: &[NodeId]) -> bool {
        let anchors = self.overlays.anchored_nodes();
        if anchors.is_empty() || dirty_nodes.is_empty() {
            return false;
        }
        for &anchor_id in anchors {
            let mut cur = Some(anchor_id);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(nid) = cur else {
                    break;
                };
                if dirty_nodes.contains(&nid) {
                    return true;
                }
                cur = store.parent(nid).filter(|&p| p != nid);
            }
        }
        false
    }

    /// Fast-path guard around [`Self::reconcile_overlays_with_transform`] for the commit
    /// pipeline: skips all work in `O(1)` when neither the hoisted set nor any overlay input
    /// (`layout`, `scroll`, `transform`, `DebugId`, `Responsive`, tree structure) changed. Returns
    /// whether the contents of an overlay were laid out again.
    pub(crate) fn reconcile_overlays_if_needed(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        layout_or_scroll_changed: bool,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> bool {
        let top_layer = self.layout.top_layer();
        let top_layer_gen = top_layer.generation();
        if top_layer.hoisted().is_empty() && self.overlays.resolved.is_empty() {
            self.overlays.top_layer_generation = top_layer_gen;
            return false;
        }
        if !layout_or_scroll_changed
            && self.overlays.top_layer_generation == top_layer_gen
            && changes.removed.is_empty()
            && changes.children.is_empty()
            && changes.table(Overlay::slot()).is_none()
            && changes.table(DebugId::slot()).is_none()
            && changes.table(Responsive::slot()).is_none()
            && changes.table(TransformTable::slot()).is_none()
            && changes.table(NvLayout::slot()).is_none()
        {
            return false;
        }
        self.reconcile_overlays_with_transform(store, resolve_transform)
    }

    /// Gives an overlay that this commit has opened its room before the lists in it are scrolled: how far a request reaches
    /// depends on it. Returns whether the contents of an overlay were laid out again.
    pub(crate) fn fit_opened_overlays(
        &mut self,
        store: &NodeStore,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> bool {
        let top_layer = self.layout.top_layer();
        if top_layer.hoisted().is_empty() || top_layer.generation() == self.overlays.top_layer_generation {
            return false;
        }
        self.resolve_overlays(store, resolve_transform, false)
    }

    /// Everything that is placed by another box follows it after a layout pass, a scroll or a step of an animation: the
    /// boxes that are anchored in the tree, and the overlays. Returns like [`Self::reconcile_overlays_with_transform`].
    pub fn follow_anchors(
        &mut self,
        store: &NodeStore,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> bool {
        self.reconcile_in_tree_anchors_with_transform(store, &resolve_transform);
        self.reconcile_overlays_with_transform(store, &resolve_transform)
    }

    /// Reconciles the place and the size of every hoisted overlay root of the layout engine's
    /// [`crate::TopLayerIndex`], in its document paint order (O(1) fast-exit when nothing is hoisted;
    /// zero heap allocations in steady state). Anchor visual rects are read through
    /// `resolve_transform` so animated anchor transforms reposition anchored overlays in lockstep.
    ///
    /// Returns whether the contents of an overlay were laid out again, because it has more or less
    /// room or its anchor has another width. Backends that call this between two commits, after
    /// scrolling or for an animation, call [`Self::clear_changed_rects`] before it, and sync
    /// [`Self::changed_rects`] after it like those of a commit.
    pub fn reconcile_overlays_with_transform(
        &mut self,
        store: &NodeStore,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> bool {
        self.scroll.take_moved();
        self.overlays.reconcile_count =
            self.overlays.reconcile_count.wrapping_add(u64::from(!self.layout.top_layer().hoisted().is_empty()));
        self.resolve_overlays(store, resolve_transform, true)
    }

    /// Resolves the overlays from the lowest to the topmost, so one that is anchored in another one finds it in place.
    /// `clamps_scroll`: offsets that a list with more room does not reach any more are clamped.
    fn resolve_overlays(
        &mut self,
        store: &NodeStore,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        clamps_scroll: bool,
    ) -> bool {
        let had_overlays = !self.overlays.resolved.is_empty();
        self.overlays.clear_indices();
        let top_layer = self.layout.top_layer();
        self.overlays.top_layer_generation = top_layer.generation();
        let hoisted_len = top_layer.hoisted().len();
        if hoisted_len == 0 {
            if had_overlays {
                let _ = self.sync_overlay_anchor_fallbacks(store);
            }
            return false;
        }
        let any_anchored = top_layer.hoisted().iter().any(|&id| {
            store
                .try_row::<Overlay>(id)
                .is_some_and(|ov| !ov.anchor_id().is_empty())
        });

        let mut anchor_index = core::mem::take(&mut self.overlays.anchor_index);
        if any_anchored {
            anchor_index.rebuild_named(store);
        }

        let mut is_laid_out = false;
        for i in 0..hoisted_len {
            let id = self.layout.top_layer().hoisted()[i];
            let Some(ov) = store.try_row::<Overlay>(id) else {
                continue;
            };
            let (ro, fitted) =
                self.resolve_overlay(store, id, ov, &mut anchor_index, &resolve_transform);
            if !ro.anchor.is_null() && !self.overlays.anchored_nodes.contains(&ro.anchor) {
                self.overlays.anchored_nodes.push(ro.anchor);
            }
            let slot_idx = self.overlays.resolved.len() as u32;
            self.overlays.resolved.push(ro);
            self.overlays.set_index(id, slot_idx);
            self.overlays.needs_layout |= fitted.needs_pass;
            if fitted.is_laid_out {
                is_laid_out = true;
                self.follow_overlay_layout(store, clamps_scroll);
                if self.layout.has_in_tree_anchors() {
                    self.overlays.anchor_index = anchor_index;
                    self.reconcile_in_tree_anchors_with_transform(store, &resolve_transform);
                    anchor_index = core::mem::take(&mut self.overlays.anchor_index);
                }
            }
        }
        self.overlays.topmost_modal = topmost_modal_index(&self.overlays.resolved).map(|i| i as u32);
        self.overlays.bump_generation();
        self.overlays.anchor_index = anchor_index;
        if self.sync_overlay_anchor_fallbacks(store) {
            self.overlays.needs_layout = true;
        }
        is_laid_out
    }

    /// Everything that depends on boxes follows those of an overlay that was laid out again, as after a pass.
    fn follow_overlay_layout(&mut self, store: &NodeStore, clamps_scroll: bool) {
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        self.last_layout_ran = true;
        self.concentric_changes.record(self.layout.changed_concentric());
        self.after_boxes_changed(store, true);
        if clamps_scroll {
            self.reconcile_scroll_offsets_again(store);
        }
    }

    /// Re-resolves in-tree anchored elements (`Responsive::anchor_target`) against live scene
    /// scroll offsets and the anchor rects that only the scene knows: where an anchor is shown, for a
    /// `position: fixed` node, and where the words of an inline anchor stand in their paragraph.
    /// O(1) no-op when no in-tree anchors exist.
    pub fn reconcile_in_tree_anchors_with_transform(
        &mut self,
        store: &NodeStore,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) {
        if !self.layout.has_in_tree_anchors() {
            return;
        }
        let mut scene_rects = core::mem::take(&mut self.overlays.scene_anchor_rects);
        scene_rects.clear();
        let mut anchor_index = core::mem::take(&mut self.overlays.anchor_index);
        let mut rebuilt = false;
        if let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Responsive::slot())
        {
            for &nid in owners.iter().take(row_count) {
                if nid.is_null()
                    || !store.is_connected(nid)
                    || store.is_inline(nid)
                    || self.layout.top_layer().is_hoisted(nid)
                {
                    continue;
                }
                let effective = self.style_cascade().effective_box(store, nid);
                if effective.is_out_of_flow()
                    && let Some(resp) = store.try_row::<Responsive>(nid)
                    && resp.has_anchor_target()
                {
                    if !rebuilt {
                        anchor_index.rebuild_named(store);
                        rebuilt = true;
                    }
                    if let Some(aid) =
                        anchor_index.lookup_scoped(store, nid, resp.anchor_target(), true)
                    {
                        let rect = if effective.position == NvPosition::Fixed {
                            self.visual_rect_of_with_transform(store, aid, &resolve_transform)
                        } else if store.is_inline(aid) {
                            self.resolve_box_and_target_rect_with_rect(store, aid, &|_, rect| rect)
                                .map(|(_, rect, _)| rect)
                        } else {
                            None
                        };
                        scene_rects.extend(rect.map(|rect| (nid, rect)));
                    }
                }
            }
        }
        self.overlays.anchor_index = anchor_index;
        let scroll = &self.scroll;
        let interaction = &self.interaction;
        let updated = self.layout.reconcile_in_tree_anchors_with_scene(
            store,
            NodeId::ROOT,
            self.viewport,
            Some(interaction),
            &|nid| scroll.get(nid),
            &scene_rects,
        );
        self.overlays.scene_anchor_rects = scene_rects;
        if updated {
            self.layout_epoch = self.layout_epoch.wrapping_add(1);
            self.scroll_bounds_cache.get_mut().invalidate_all();
        }
    }

    /// Pushes open anchored overlays' [`ResolvedAnchorFallback`] state into the layout engine so
    /// descendant `@container anchored(fallback: ...)` rules update immediately. Returns `true`
    /// when a layout-affecting fallback rule changed and requires one localized re-layout pass.
    pub(crate) fn sync_overlay_anchor_fallbacks(&mut self, store: &NodeStore) -> bool {
        let mut scratch = core::mem::take(&mut self.overlays.fallback_scratch);
        scratch.clear();
        for ro in &self.overlays.resolved {
            if !ro.anchor.is_null() {
                scratch.push((ro.node, ro.fallback));
            }
        }
        let needs_relayout =
            self.layout
                .sync_overlay_anchor_fallbacks(store, &scratch, Some(&self.interaction));
        self.overlays.fallback_scratch = scratch;
        needs_relayout
    }
}
