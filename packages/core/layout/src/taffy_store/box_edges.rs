//! Opt-in resolved box-edge capture (`ResolvedBoxEdges`) and [`StoreLayoutEngine`] trait impl
//! for [`TaffyStoreLayout`].
//!
//! When disabled (`capture_box_edges == false`, the default), `box_edges` remains empty
//! (`capacity() == 0`, 0 B allocated).

use std::sync::Arc;

use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatchView, TableSet, TableSlot};
use nativeview_tables::media::{ConditionalTier, MediaEnv};

use crate::{
    LeafMeasureHook, ParagraphStore, ResolvedBoxEdges, ResolvedTextStyle, SizeConstraints,
    StoreLayoutEngine, SurfaceMeasure, TextMeasurer, TopLayerIndex,
};

use crate::overlay::{FittedOverlay, OverlayLimits, Size};
use super::container::scope::committed_container_env;
use super::dry_run::InheritView;
use super::{TaffyStoreLayout, gen_tag};
use nativeview_tables::container::ContainerEnv;

impl TaffyStoreLayout {
    /// Returns the monotonic layout pass generation counter.
    #[inline]
    pub fn layout_generation(&self) -> u64 {
        self.layout_gen
    }

    /// Installs a new [`TextMeasurer`] and invalidates all cached layout measurements.
    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        self.measurer = measurer;
        for c in &mut self.caches {
            c.clear();
        }
        self.dry.invalidate();
        self.layout_dirty = true;
        self.full_layout_needed = true;
    }

    /// Marks every live node dirty (used after full replica load or measurer swap).
    pub fn invalidate_all(&mut self, store: &NodeStore) {
        self.hoisted.reset();
        self.box_children.reset();
        self.ensure_capacity(store.capacity());
        for c in &mut self.caches {
            c.clear();
        }
        self.resolved_rtl.fill(false);
        self.resolved_text.fill(ResolvedTextStyle::default());
        self.placeholder_meta.fill(super::view::PlaceholderBoxMeta::default());
        self.inherit_parent.fill(NodeId::NULL);
        self.prev_child_count.fill(0);
        self.paragraphs.reset();
        self.was_contents.fill(false);
        self.was_transformed.fill(false);
        self.top_layer.invalidate();
        self.style_flags
            .fill(super::responsive::sync::NodeStyleFlags::empty());
        self.responsive_node_count = 0;
        self.container_env_consumer_count = 0;
        self.container_node_count = 0;
        self.boundary_candidate_count = 0;
        self.anchored_node_count = 0;
        self.has_anchor_fallbacks = false;
        self.concentric.invalidate_all();
        self.responsive_changed_this_pass = true;
        self.responsive_env_changed = true;
        self.counts_dirty = true;
        self.responsive_tree_dirty = true;
        self.cached_env_hash.fill(0);
        self.para_last_env_hash.fill(0);
        self.container_records.reset_all();
        self.boundary_records.reset_all();
        self.dirty_boundaries.clear();
        self.resolved_container_scope.reset_all();
        self.anchor_fallbacks.reset_all();
        self.overlay_anchor_fallbacks.clear();
        self.active_in_tree_anchors.clear();
        self.prev_active_in_tree_anchors.clear();
        self.anchor_index.clear();
        self.pass_root = None;
        self.dry.invalidate();
        self.mark_inherit_full();
        self.layout_dirty = true;
        self.full_layout_needed = true;
    }

    /// Returns the currently installed [`TextMeasurer`].
    pub fn text_measurer(&self) -> &Arc<dyn TextMeasurer> {
        &self.measurer
    }

    /// Registers an intrinsic [`LeafMeasureHook`] for nodes carrying `slot`, invalidating cached
    /// layout entries so subsequent passes invoke it, and returns `true` if a prior hook at
    /// `slot` was replaced.
    pub fn register_measure_hook(&mut self, slot: TableSlot, hook: Arc<dyn LeafMeasureHook>) -> bool {
        let replaced = self.measure_hooks.register(slot, hook, TableSet::EMPTY);
        for c in &mut self.caches {
            c.clear();
        }
        self.dry.invalidate();
        self.layout_dirty = true;
        self.full_layout_needed = true;
        replaced
    }

    /// Removes any [`LeafMeasureHook`] registered at `slot`, invalidating cached layout entries,
    /// and returns `true` when a hook was removed.
    pub fn unregister_measure_hook(&mut self, slot: TableSlot) -> bool {
        let removed = self.measure_hooks.unregister(slot).is_some();
        if removed {
            for c in &mut self.caches {
                c.clear();
            }
            self.dry.invalidate();
            self.layout_dirty = true;
            self.full_layout_needed = true;
        }
        removed
    }

    /// Returns the engine's compiled [`ParagraphStore`].
    #[inline]
    pub fn paragraphs(&self) -> &ParagraphStore {
        &self.paragraphs
    }

    /// Returns the resolved border-box [`LayoutRect`] of `id` from the latest layout pass, if valid.
    #[inline]
    pub fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        let idx = id.index();
        (idx < self.rect_gen.len()
            && self.rect_valid_gen != 0
            && self.rect_gen[idx] == self.rect_valid_gen
            && self.node_gens[idx] == gen_tag(id))
        .then(|| self.rects[idx])
    }

    /// Returns `true` if `id`'s resolved writing direction is right-to-left (`RTL`).
    #[inline]
    pub fn resolved_rtl(&self, id: NodeId) -> bool {
        let idx = id.index();
        self.node_gens.get(idx).copied() == Some(gen_tag(id))
            && self.resolved_rtl.get(idx).copied().unwrap_or(false)
    }

    /// Returns the inherited [`ResolvedTextStyle`] computed for `id` (defaults if unlaid-out).
    #[inline]
    pub fn resolved_text(&self, id: NodeId) -> ResolvedTextStyle {
        let idx = id.index();
        if self.node_gens.get(idx).copied() == Some(gen_tag(id)) {
            self.resolved_text.get(idx).copied().unwrap_or_default()
        } else {
            ResolvedTextStyle::default()
        }
    }

    /// Returns the committed CSS `@container` query environment enclosing `id`.
    #[inline]
    pub fn resolved_container_env(&self, id: NodeId) -> ContainerEnv {
        committed_container_env(&self.resolved_container_scope, id)
    }

    /// Whether per-node container scope buffers are currently allocated.
    #[inline]
    pub fn has_container_scopes(&self) -> bool {
        !self.container_records.is_empty()
    }

    /// Whether per-node relayout-boundary buffers are currently allocated (0 B without
    /// `ContainerType::Size` nodes).
    #[inline]
    pub fn has_boundary_records(&self) -> bool {
        !self.boundary_records.is_empty()
    }

    /// The top-layer index this engine hoists overlays from.
    #[inline]
    pub fn top_layer(&self) -> &TopLayerIndex {
        &self.top_layer
    }

    /// Exact set of reachable live nodes whose committed `LayoutRect` changed or became newly
    /// laid out in the latest layout pass (`Some(&[])` on a clean frame), or `None` when callers
    /// must scan all live nodes (e.g. dead root or `top_layer_rerun` fallback).
    #[inline]
    pub fn changed_rects(&self) -> Option<&[NodeId]> {
        (!self.all_rects_changed).then_some(self.changed_rects.as_slice())
    }

    /// Completed inheritance walks (both full-tree and subtree-scoped).
    #[inline]
    pub fn inherit_walk_count(&self) -> u64 {
        self.inherit_walks
    }

    /// Completed full-tree inheritance walks from `root`.
    #[inline]
    pub fn full_inherit_walk_count(&self) -> u64 {
        self.full_inherit_walks
    }

    /// Total box nodes processed across all inheritance walks.
    #[inline]
    pub fn inherit_nodes_visited(&self) -> u64 {
        self.inherit_nodes_visited
    }

    /// Completed relayout-containment boundary fast-path passes.
    #[inline]
    pub fn boundary_pass_count(&self) -> u64 {
        self.boundary_passes
    }

    /// Completed full-root layout passes.
    #[inline]
    pub fn full_layout_count(&self) -> u64 {
        self.full_layout_passes
    }

    /// Measures `root` under `constraints` (or unconstrained intrinsic sizing when `ideal` is
    /// `true`) into isolated dry-run scratch without mutating committed caches, boxes, rects,
    /// hoisted out-of-flow lists, resolved inheritance, `last_viewport`, or `layout_dirty`.
    pub fn measure_root(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        // Committed lists stay valid with hoisted overlays present: dry runs read the root's
        // list without its appended top-layer roots (`BoxChildren::get_in_flow`).
        let committed_inherit = (!self.inherit_dirty
            && self.top_layer.root() == root
            && !self.counts_dirty
            && !self.responsive_tree_dirty
            && !self.media_signature_dirty
            && self.committed_store_rev == Some((store.instance_id(), store.frame()))
            && self.resolved_rtl.len() >= store.capacity()
            && self.last_viewport.is_some_and(|(r, _, _)| r == root))
        .then_some(InheritView {
            resolved_rtl: &self.resolved_rtl,
            resolved_text: &self.resolved_text,
            paragraphs: &self.paragraphs,
            box_children: &self.box_children,
            top_layer: &self.top_layer,
            responsive_node_count: self.responsive_node_count,
            container_node_count: self.container_node_count,
            media_signature: self.media_signature,
            subtree_has_responsive: &self.subtree_has_responsive,
            has_responsive_typo: &self.has_responsive_typo,
            style_flags: &self.style_flags,
            resp_memo_slot: &self.resp_memo_slot,
            resp_memo_len: self.resp_memo_len.0,
        });
        self.dry.measure_root(
            store,
            root,
            constraints,
            ideal,
            self.media_env,
            committed_inherit,
            &*self.measurer,
            &self.measure_hooks,
            #[cfg(test)]
            self.force_taffy_flexbox,
            #[cfg(test)]
            &mut self.flex1d_hits,
        )
    }

    /// Clears all cached layout geometry, paragraphs, responsive memos, and scratch buffers.
    pub fn reset(&mut self) {
        self.caches.clear();
        self.boxes.clear();
        self.placeholder_meta.clear();
        self.unrounded_origins.clear();
        self.ordered_parents.clear();
        self.ordered_parent_marks.clear();
        self.was_hidden.clear();
        self.committed_hidden.clear();
        self.box_edges.clear();
        self.box_edges_valid_gen = 0;
        if !self.capture_box_edges {
            self.box_edges.shrink_to_fit();
        }
        self.rects.clear();
        self.rect_gen.clear();
        self.node_gens.clear();
        self.resolved_rtl.clear();
        self.resolved_text.clear();
        self.paragraphs.reset();
        self.was_contents.clear();
        self.was_ordered.clear();
        self.was_transformed.clear();
        self.top_layer.clear();
        self.style_flags.clear();
        self.responsive_node_count = 0;
        self.container_env_consumer_count = 0;
        self.container_node_count = 0;
        self.boundary_candidate_count = 0;
        self.anchored_node_count = 0;
        self.has_anchor_fallbacks = false;
        self.concentric.reset();
        self.responsive_changed_this_pass = true;
        self.responsive_env_changed = true;
        self.counts_dirty = true;
        self.responsive_tree_dirty = true;
        self.subtree_has_responsive.clear();
        self.has_responsive_typo.clear();
        self.cached_env_hash.clear();
        self.container_records.release();
        self.boundary_records.release();
        self.dirty_boundaries.clear();
        self.overlay_fits.clear();
        self.resolved_container_scope.release();
        self.anchor_fallbacks.release();
        self.overlay_anchor_fallbacks.clear();
        self.active_in_tree_anchors.clear();
        self.prev_active_in_tree_anchors.clear();
        self.anchor_index.clear();
        self.para_last_env_hash.clear();
        self.measure_paragraphs.reset();
        self.resp_order_scratch.clear();
        self.resp_memo_slot.clear();
        self.resp_memo.get_mut().clear();
        self.resp_memo_len.0 = 0;
        self.resp_pass_gen = 0;
        self.pass_root = None;
        self.hoisted.reset();
        self.box_children.reset();
        self.dry.reset();
        self.flex_scratch.reset();
        self.subgrid_scratch.reset();
        self.calc_scratch.get_mut().get_mut().reset();
        #[cfg(test)]
        {
            self.flex1d_hits = 0;
        }
        self.layout_gen = 0;
        self.rect_valid_gen = 0;
        self.changed_rects.clear();
        self.all_rects_changed = false;
        self.last_viewport = None;
        self.last_scale_factor = 1.0;
        self.committed_store_rev = None;
        self.inherit_dirty = true;
        self.inherit_full = true;
        self.inherit_dirty_roots.clear();
        self.inherit_parent.clear();
        self.prev_child_count.clear();
        self.inherit_must_visit_marks.clear();
        self.inherit_must_visit_epoch = 0;
        self.layout_dirty = true;
        self.full_layout_needed = true;
    }

    /// Enables or disables opt-in capture of exact Taffy resolved `margin`/`border`/`padding`/
    /// `content_size` into `self.box_edges`.
    ///
    /// Turning capture OFF clears and shrinks `box_edges` to `capacity() == 0` (0 B).
    /// Turning capture ON invalidates Taffy caches and marks layout dirty so the next
    /// `compute_layout` populates exact edges for every live node.
    pub fn set_capture_box_edges(&mut self, enabled: bool) {
        if self.capture_box_edges == enabled {
            return;
        }
        self.capture_box_edges = enabled;
        self.box_edges_valid_gen = 0;
        if !enabled {
            self.box_edges.clear();
            self.box_edges.shrink_to_fit();
            return;
        }
        self.box_edges
            .resize(self.boxes.len(), ResolvedBoxEdges::default());
        for c in &mut self.caches {
            c.clear();
        }
        self.layout_dirty = true;
        self.full_layout_needed = true;
    }

    /// Returns `true` if opt-in inspector box-edge capture is currently enabled.
    #[inline]
    pub fn capture_box_edges(&self) -> bool {
        self.capture_box_edges
    }

    /// Returns the allocated slot capacity of the opt-in `box_edges` buffer (guaranteed `0` when
    /// capture is disabled).
    #[inline]
    pub fn box_edges_capacity(&self) -> usize {
        self.box_edges.capacity()
    }

    /// Returns the captured [`ResolvedBoxEdges`] for `id` when box-edge capture is enabled.
    #[inline]
    pub fn box_edges_of(&self, id: NodeId) -> Option<ResolvedBoxEdges> {
        if !self.capture_box_edges
            || self.rect_valid_gen == 0
            || self.box_edges_valid_gen != self.rect_valid_gen
        {
            return None;
        }
        let idx = id.index();
        (idx < self.box_edges.len()
            && idx < self.rect_gen.len()
            && self.rect_gen[idx] == self.rect_valid_gen
            && self.node_gens[idx] == gen_tag(id))
        .then(|| self.box_edges[idx])
    }
}

impl StoreLayoutEngine for TaffyStoreLayout {
    fn name(&self) -> &'static str {
        "taffy"
    }

    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        TaffyStoreLayout::sync_changes(self, store, changes);
    }

    fn top_layer(&self) -> &TopLayerIndex {
        TaffyStoreLayout::top_layer(self)
    }

    fn sync_changes_with_interaction(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        TaffyStoreLayout::sync_changes_with_interaction(self, store, changes, interaction);
    }

    fn compute_layout(&mut self, store: &NodeStore, root: NodeId, viewport: Viewport) -> bool {
        TaffyStoreLayout::compute_layout(self, store, root, viewport)
    }

    fn compute_layout_with_interaction(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        TaffyStoreLayout::compute_layout_with_interaction(self, store, root, viewport, interaction)
    }

    fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: &InteractionTracker,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        TaffyStoreLayout::sync_interaction_paragraphs(self, store, interaction, dirty_nodes)
    }

    fn paragraphs(&self) -> Option<&ParagraphStore> {
        Some(TaffyStoreLayout::paragraphs(self))
    }

    fn paragraphs_mut(&mut self) -> Option<&mut ParagraphStore> {
        Some(&mut self.paragraphs)
    }

    fn reconcile_clipped_placeholders(&mut self, store: &NodeStore) {
        TaffyStoreLayout::reconcile_clipped_placeholders(self, store);
    }

    fn measure_root(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        TaffyStoreLayout::measure_root(self, store, root, constraints, ideal)
    }

    fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        TaffyStoreLayout::layout_of(self, id)
    }

    fn laid_out_width_of(&self, id: NodeId) -> Option<f32> {
        self.layout_of(id).map(|rect| if rect == LayoutRect::default() { 0.0 } else { self.boxes[id.index()].w })
    }

    fn changed_rects(&self) -> Option<&[NodeId]> {
        TaffyStoreLayout::changed_rects(self)
    }

    fn set_capture_box_edges(&mut self, enabled: bool) {
        TaffyStoreLayout::set_capture_box_edges(self, enabled);
    }

    fn capture_box_edges(&self) -> bool {
        TaffyStoreLayout::capture_box_edges(self)
    }

    fn box_edges_of(&self, id: NodeId) -> Option<ResolvedBoxEdges> {
        TaffyStoreLayout::box_edges_of(self, id)
    }

    fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        TaffyStoreLayout::set_text_measurer(self, measurer);
    }

    fn register_measure_hook(&mut self, slot: TableSlot, hook: Arc<dyn LeafMeasureHook>) -> bool {
        TaffyStoreLayout::register_measure_hook(self, slot, hook)
    }

    fn unregister_measure_hook(&mut self, slot: TableSlot) -> bool {
        TaffyStoreLayout::unregister_measure_hook(self, slot)
    }

    fn reset(&mut self) {
        TaffyStoreLayout::reset(self);
    }

    fn set_media_env(&mut self, env: MediaEnv) -> bool {
        TaffyStoreLayout::set_media_env(self, env)
    }

    fn media_env(&self) -> MediaEnv {
        TaffyStoreLayout::media_env(self)
    }

    fn set_display_corners(&mut self, corners: nativeview_abi::DisplayCornerRadii) -> bool {
        TaffyStoreLayout::set_display_corners(self, corners)
    }

    fn display_corners(&self) -> nativeview_abi::DisplayCornerRadii {
        TaffyStoreLayout::display_corners(self)
    }

    fn resolved_concentric(&self, id: NodeId) -> Option<nativeview_tables::shape::RectShape> {
        TaffyStoreLayout::resolved_concentric(self, id)
    }

    fn changed_concentric(&self) -> &[NodeId] {
        TaffyStoreLayout::changed_concentric(self)
    }

    fn concentric_epoch(&self) -> u64 {
        TaffyStoreLayout::concentric_epoch(self)
    }

    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        TaffyStoreLayout::visit_style_rules(self, store, id, interaction, f);
    }

    fn visit_style_rules_scoped<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        scope: crate::responsive::RuleVisitScope,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        let env = self.media_env();
        let cscope = self.resolved_container_scope.get(id).unwrap_or_default();
        crate::responsive::visit_node_style_rules_scoped(
            store,
            id,
            Some(&env),
            cscope,
            Some(&self.container_records),
            interaction,
            nativeview_tables::rules::RuleSummaryMask::NONE,
            scope,
            f,
        );
    }

    fn responsive_epoch(&self) -> u64 {
        self.responsive_epoch
    }

    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        self.responsive_node_count() > 0
            && super::responsive::is_node_show_on_hidden(store, id, &self.media_env())
    }

    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) {
        let (vw, vh) = self.last_viewport.map_or((0.0, 0.0), |(_, w, h)| (w, h));
        let env = self.resolved_container_env(id);
        (env.inline_pt.unwrap_or(vw), env.size_pt.map_or(vh, |(_, h)| h))
    }

    fn sync_overlay_anchor_fallbacks(
        &mut self,
        store: &NodeStore,
        overlays: &[(NodeId, nativeview_tables::tables::ResolvedAnchorFallback)],
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        TaffyStoreLayout::sync_overlay_anchor_fallbacks(self, store, overlays, interaction)
    }

    fn measure_overlay(&mut self, store: &NodeStore, id: NodeId, limits: &OverlayLimits, interaction: Option<&InteractionTracker>) -> Option<Size> {
        TaffyStoreLayout::measure_overlay(self, store, id, limits, interaction)
    }

    fn fit_overlay(&mut self, store: &NodeStore, id: NodeId, limits: &OverlayLimits, interaction: Option<&InteractionTracker>) -> Option<FittedOverlay> {
        TaffyStoreLayout::fit_overlay(self, store, id, limits, interaction)
    }

    fn clear_changed_rects(&mut self) {
        self.changed_rects.clear();
        self.all_rects_changed = false;
    }

    fn has_in_tree_anchors(&self) -> bool {
        self.anchored_node_count > 0 || !self.active_in_tree_anchors.is_empty()
    }

    fn reconcile_in_tree_anchors_with_scene(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
        scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
        fixed_visual_rects: &[(NodeId, LayoutRect)],
    ) -> bool {
        self.resolve_in_tree_anchors_with_scene(
            store,
            root,
            viewport,
            interaction,
            scroll_offset,
            Some(fixed_visual_rects),
        )
    }
}
