//! Direct `NodeStore` layout engine trait (`StoreLayoutEngine`) and its runtime-switchable
//! boxed form (`DynLayoutEngine`).
//!
//! Backends such as `HeadlessBackend<L>` and `SkiaBackend<L>` are generic over
//! [`StoreLayoutEngine`] (using the opt-in `TaffyStoreLayout` behind `feature = "taffy"` for zero
//! dynamic-dispatch overhead) while also supporting dynamic runtime switching via [`DynLayoutEngine`].

use std::sync::Arc;

pub use nativeview_abi::{
    DisplayCornerRadii, NvSizeConstraints as SizeConstraints, NvSurfaceMeasure as SurfaceMeasure,
};
use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatchView, TableSlot};
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_tables::shape::RectShape;
use nativeview_tables::tables::ResolvedAnchorFallback;

use crate::overlay::{FittedOverlay, OverlayLimits, OwnSize, Size};
use crate::{LeafMeasureHook, ParagraphStore, ResolvedBoxEdges, TextMeasurer, TopLayerIndex};

/// Direct `NodeStore` layout engine trait implemented by `TaffyStoreLayout` (behind `feature = "taffy"`), real
/// React Native Yoga (`packages/modules/layout-yoga`), custom layout engines,
/// and [`DynLayoutEngine`] (`Box<dyn StoreLayoutEngine>`).
///
/// Computed rectangles returned by [`StoreLayoutEngine::layout_of`] are expressed in
/// surface-space (root-relative absolute) coordinates in logical points.
pub trait StoreLayoutEngine: Send {
    /// Human-readable engine identifier (e.g. `"taffy"`, `"yoga"`).
    fn name(&self) -> &'static str;

    /// Invalidates cached layout entries for every layout/measure/structural change in `changes`.
    ///
    /// Every engine owns one [`TopLayerIndex`] and syncs it first (`TopLayerIndex::sync`), then
    /// hoists exactly its [`TopLayerIndex::hoisted`] roots to the layout root.
    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet);

    /// The engine's top-layer index: the single source of which overlay roots are hoisted. After
    /// every [`Self::sync_changes`] it covers every store slot (`TopLayerIndex::sync` guarantees
    /// it); the runtime publishes its `states()` zero-copy as the `top_layer_states` scene fact.
    fn top_layer(&self) -> &TopLayerIndex;

    /// Variant of [`Self::sync_changes`] that also resolves active `:hover`/`:active` state rules
    /// on inline paragraph runs.
    fn sync_changes_with_interaction(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        _interaction: Option<&InteractionTracker>,
    ) {
        self.sync_changes(store, changes);
    }

    /// Computes layout for `root` at `viewport` directly from `store` word columns.
    ///
    /// **Self-gating contract**: the engine is the single owner of the clean-frame gate. Callers
    /// invoke this on every frame after [`StoreLayoutEngine::sync_changes`]; when nothing that
    /// affects layout changed since the last pass (no layout/measure/structural change, same
    /// `root` and viewport, no measurer swap or reset), the engine returns `false` without
    /// running a pass and every [`StoreLayoutEngine::layout_of`] result stays current. Returns
    /// `true` when a pass ran (layout results may have changed). A pass that unwinds (e.g. a
    /// panicking host `TextMeasurer`) must leave the engine dirty so the next call retries.
    fn compute_layout(&mut self, store: &NodeStore, root: NodeId, viewport: Viewport) -> bool;

    /// Variant of [`Self::compute_layout`] that threads active `InteractionTracker` state into
    /// compiled paragraph runs when deferred inheritance runs.
    fn compute_layout_with_interaction(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        _interaction: Option<&InteractionTracker>,
    ) -> bool {
        self.compute_layout(store, root, viewport)
    }

    /// Recompiles only paragraphs owning `dirty_nodes` after an interactive pseudo-state change
    /// (`:hover`/`:active`/`:focus`). Returns `(layout_dirty_paragraphs, paint_dirty_paragraphs)`.
    fn sync_interaction_paragraphs(
        &mut self,
        _store: &NodeStore,
        _interaction: &InteractionTracker,
        _dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        (&[], &[])
    }

    /// Borrowed compiled [`ParagraphStore`] shared with `nativeview-runtime`, `SkiaBackend`, and a11y.
    fn paragraphs(&self) -> Option<&ParagraphStore> {
        None
    }

    /// Mutable borrow of the compiled [`ParagraphStore`] (used to lock capacity before publish).
    fn paragraphs_mut(&mut self) -> Option<&mut ParagraphStore> {
        None
    }

    /// Reconciles committed rects of inline embedded widget placeholders after `text-overflow`
    /// truncation so widgets clipped out by an ellipsis never paint or receive hit-test events.
    fn reconcile_clipped_placeholders(&mut self, _store: &NodeStore) {}

    /// Measures `root` under `constraints` (or unconstrained intrinsic sizing when `ideal` is
    /// `true`) without mutating committed layout boxes, published rects, or viewport state.
    fn measure_root(
        &mut self,
        _store: &NodeStore,
        _root: NodeId,
        _constraints: SizeConstraints,
        _ideal: bool,
    ) -> SurfaceMeasure {
        SurfaceMeasure {
            width: 0.0,
            height: 0.0,
            first_baseline: f32::NAN,
            last_baseline: f32::NAN,
        }
    }

    /// Returns the absolute rounded layout rect of `id` from the latest pass, if live.
    fn layout_of(&self, id: NodeId) -> Option<LayoutRect>;

    /// Width of `id`'s border box as it was laid out, before [`Self::layout_of`] snapped it to
    /// physical pixels: the width its text was given. Engines that only keep the snapped width
    /// return that.
    fn laid_out_width_of(&self, id: NodeId) -> Option<f32> {
        self.layout_of(id).map(|rect| rect.width)
    }

    /// Exact set of reachable live nodes whose committed [`Self::layout_of`] changed (bitwise) or
    /// became newly laid out during the latest [`Self::compute_layout`] pass, or `None` when the
    /// full delta is unavailable and callers must fall back to scanning all live nodes.
    ///
    /// **Contract:**
    /// - `Some(&[])` after a clean frame where [`Self::compute_layout`] returned `false` or after
    ///   [`Self::reset`].
    /// - `Some(ids)` includes nodes transitioning to/from `display: none` or `display: contents`
    ///   when their committed rect changes, as well as newly laid-out / slot-reused nodes.
    /// - Removed nodes are reported via `ChangeSet::removed`; inline/box transitions via
    ///   [`ParagraphStore`].
    /// - `None` for engines without delta tracking (default) or when the entire tree was
    ///   invalidated (e.g. dead root or a multi-pass `top_layer_rerun` fallback).
    fn changed_rects(&self) -> Option<&[NodeId]> {
        None
    }

    /// Enables or disables opt-in resolved CSS box-edge capture (`margin`/`border`/`padding`/
    /// `content_size`) for the Visual Layout Inspector. Disabled by default (0 B overhead).
    fn set_capture_box_edges(&mut self, _enabled: bool) {}

    /// Returns whether opt-in box-edge capture is currently active.
    fn capture_box_edges(&self) -> bool {
        false
    }

    /// Returns the exact resolved box edges of `id` from the latest layout pass when opt-in
    /// capture is enabled, or `None` when disabled or unsupported by this engine.
    fn box_edges_of(&self, _id: NodeId) -> Option<ResolvedBoxEdges> {
        None
    }

    /// Installs a custom text measurer and invalidates cached text measurements.
    fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>);

    /// Registers an intrinsic [`LeafMeasureHook`] for nodes carrying `slot`, invalidating cached
    /// layout entries, and returns `true` if a prior hook at `slot` was replaced. Engines without
    /// leaf-hook support ignore it and return `false` by default.
    fn register_measure_hook(&mut self, _slot: TableSlot, _hook: Arc<dyn LeafMeasureHook>) -> bool {
        false
    }

    /// Removes any [`LeafMeasureHook`] registered at `slot`, invalidating cached layout entries,
    /// and returns `true` if a hook was removed.
    fn unregister_measure_hook(&mut self, _slot: TableSlot) -> bool {
        false
    }

    /// Clears all cached layout state.
    fn reset(&mut self);

    /// Sets the `@media` environment (`compute_layout` supplies the viewport size). Returns `true`
    /// when it changed. Engines without responsive support ignore it.
    fn set_media_env(&mut self, _env: MediaEnv) -> bool {
        false
    }

    /// Returns the active `@media` environment (`MediaEnv::default()` when unsupported).
    fn media_env(&self) -> MediaEnv {
        MediaEnv::default()
    }

    /// Updates the host display's physical corner radii (used as the root concentric corner seed).
    /// Returns `true` when the sanitized radii changed.
    fn set_display_corners(&mut self, _corners: DisplayCornerRadii) -> bool {
        false
    }

    /// Returns the currently configured host display corner radii.
    fn display_corners(&self) -> DisplayCornerRadii {
        DisplayCornerRadii::ZERO
    }

    /// Returns the latest resolved concentric [`RectShape`] for `id`, if any.
    fn resolved_concentric(&self, _id: NodeId) -> Option<RectShape> {
        None
    }

    /// Exact set of nodes whose resolved concentric [`RectShape`] changed in the latest pass.
    fn changed_concentric(&self) -> &[NodeId] {
        &[]
    }

    /// Monotonic epoch bumped whenever any resolved concentric [`RectShape`] changes.
    fn concentric_epoch(&self) -> u64 {
        0
    }

    /// Visits `id`'s matching unified `StyleRules` patches (across `@media`, `@container`,
    /// self/group/peer/data/`:has()`/structural predicates) in deterministic cascade order under
    /// the environment of the last committed pass. Engines without responsive support still
    /// evaluate non-media/non-container state rules.
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        self.visit_style_rules_scoped(
            store,
            id,
            interaction,
            crate::responsive::RuleVisitScope::All,
            f,
        );
    }

    /// Visits matching `StyleRules` restricted to `scope` (parent `divide-*` vs node's own rules).
    fn visit_style_rules_scoped<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        scope: crate::responsive::RuleVisitScope,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        crate::responsive::visit_node_style_rules_scoped(
            store,
            id,
            None,
            crate::responsive::scope::ContainerScope::default(),
            None,
            interaction,
            nativeview_tables::rules::RuleSummaryMask::NONE,
            scope,
            f,
        );
    }

    /// Whether `id`'s `Responsive::show_on` gate fails under the engine's `@media` environment
    /// (`display: none` that beats every rule). Engines without responsive support never hide.
    fn is_show_on_hidden(&self, _store: &NodeStore, _id: NodeId) -> bool {
        false
    }

    /// Bumped whenever responsive styles may resolve differently without a store commit (the
    /// media signature or a committed `@container` env changed). Caches of derived style (e.g.
    /// stacking plans) key on it. Engines without responsive support stay at `0`.
    fn responsive_epoch(&self) -> u64 {
        0
    }

    /// Committed container-query length basis `(cq_w, cq_h)` for `id`, falling back to the last
    /// laid-out viewport dimensions when an axis is uncontained (`(0.0, 0.0)` when unlaid-out).
    fn committed_cq_basis(&self, _id: NodeId) -> (f32, f32) {
        (0.0, 0.0)
    }

    /// Syncs resolved collision fallbacks of open top-layer overlays so descendants querying
    /// `@container anchored(fallback: ...)` see them in `StyleCascade`. Returns `true` when a
    /// layout-affecting anchored-fallback rule changed and requires a localized layout pass.
    fn sync_overlay_anchor_fallbacks(
        &mut self,
        _store: &NodeStore,
        _overlays: &[(NodeId, ResolvedAnchorFallback)],
        _interaction: Option<&InteractionTracker>,
    ) -> bool {
        false
    }

    /// The size that the hoisted overlay `id` would have within `limits` ([`OverlayLimits::fit`]). It does not depend on
    /// the limits that it has, and nothing is laid out. `None` without a box.
    fn measure_overlay(
        &mut self,
        _store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        _interaction: Option<&InteractionTracker>,
    ) -> Option<Size> {
        let rect = self.layout_of(id)?;
        Some(limits.fit(&OwnSize::from(Size::new(rect.width, rect.height)), |_| rect.height))
    }

    /// Holds the hoisted overlay `id` within `limits` from now on, in every pass. If it has another size there, its contents
    /// are laid out again at once, and their nodes are added to [`Self::changed_rects`]. `None` without a box.
    ///
    /// An engine that lays overlays out at their own size only leaves the contents as they are.
    fn fit_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<FittedOverlay> {
        let size = self.measure_overlay(store, id, limits, interaction)?;
        Some(FittedOverlay { size, ..FittedOverlay::default() })
    }

    /// Empties [`Self::changed_rects`], for what is laid out between two passes.
    fn clear_changed_rects(&mut self) {}

    /// Returns `true` when the engine has live or previously active in-tree anchored nodes
    /// (`Responsive::anchor_target`). O(1) gate for scene-level scroll/transform reconciliation.
    fn has_in_tree_anchors(&self) -> bool {
        false
    }

    /// Re-resolves in-tree anchored nodes using live scene scroll offsets and pre-resolved
    /// transform-aware visual rects for `position: fixed` anchors. Returns `true` when any
    /// in-tree anchor rect (or descendant rect) actually updated.
    fn reconcile_in_tree_anchors_with_scene(
        &mut self,
        _store: &NodeStore,
        _root: NodeId,
        _viewport: Viewport,
        _interaction: Option<&InteractionTracker>,
        _scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
        _fixed_visual_rects: &[(NodeId, LayoutRect)],
    ) -> bool {
        false
    }
}

/// Type alias for a runtime-switchable boxed `NodeStore` layout engine.
pub type DynLayoutEngine = Box<dyn StoreLayoutEngine>;

impl<L: StoreLayoutEngine + ?Sized> StoreLayoutEngine for Box<L> {
    fn name(&self) -> &'static str {
        (**self).name()
    }

    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        (**self).sync_changes(store, changes);
    }

    fn top_layer(&self) -> &TopLayerIndex {
        (**self).top_layer()
    }

    fn sync_changes_with_interaction(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        (**self).sync_changes_with_interaction(store, changes, interaction);
    }

    fn compute_layout(&mut self, store: &NodeStore, root: NodeId, viewport: Viewport) -> bool {
        (**self).compute_layout(store, root, viewport)
    }

    fn compute_layout_with_interaction(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        (**self).compute_layout_with_interaction(store, root, viewport, interaction)
    }

    fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: &InteractionTracker,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        (**self).sync_interaction_paragraphs(store, interaction, dirty_nodes)
    }

    fn paragraphs(&self) -> Option<&ParagraphStore> {
        (**self).paragraphs()
    }

    fn paragraphs_mut(&mut self) -> Option<&mut ParagraphStore> {
        (**self).paragraphs_mut()
    }

    fn reconcile_clipped_placeholders(&mut self, store: &NodeStore) {
        (**self).reconcile_clipped_placeholders(store);
    }

    fn measure_root(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        (**self).measure_root(store, root, constraints, ideal)
    }

    fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        (**self).layout_of(id)
    }

    fn laid_out_width_of(&self, id: NodeId) -> Option<f32> {
        (**self).laid_out_width_of(id)
    }

    fn changed_rects(&self) -> Option<&[NodeId]> {
        (**self).changed_rects()
    }

    fn set_capture_box_edges(&mut self, enabled: bool) {
        (**self).set_capture_box_edges(enabled);
    }

    fn capture_box_edges(&self) -> bool {
        (**self).capture_box_edges()
    }

    fn box_edges_of(&self, id: NodeId) -> Option<ResolvedBoxEdges> {
        (**self).box_edges_of(id)
    }

    fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        (**self).set_text_measurer(measurer);
    }

    fn register_measure_hook(&mut self, slot: TableSlot, hook: Arc<dyn LeafMeasureHook>) -> bool {
        (**self).register_measure_hook(slot, hook)
    }

    fn unregister_measure_hook(&mut self, slot: TableSlot) -> bool {
        (**self).unregister_measure_hook(slot)
    }

    fn reset(&mut self) {
        (**self).reset();
    }

    fn set_media_env(&mut self, env: MediaEnv) -> bool {
        (**self).set_media_env(env)
    }

    fn media_env(&self) -> MediaEnv {
        (**self).media_env()
    }

    fn set_display_corners(&mut self, corners: DisplayCornerRadii) -> bool {
        (**self).set_display_corners(corners)
    }

    fn display_corners(&self) -> DisplayCornerRadii {
        (**self).display_corners()
    }

    fn resolved_concentric(&self, id: NodeId) -> Option<RectShape> {
        (**self).resolved_concentric(id)
    }

    fn changed_concentric(&self) -> &[NodeId] {
        (**self).changed_concentric()
    }

    fn concentric_epoch(&self) -> u64 {
        (**self).concentric_epoch()
    }

    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        (**self).visit_style_rules(store, id, interaction, f);
    }

    fn visit_style_rules_scoped<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        scope: crate::responsive::RuleVisitScope,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        (**self).visit_style_rules_scoped(store, id, interaction, scope, f);
    }

    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        (**self).is_show_on_hidden(store, id)
    }

    fn responsive_epoch(&self) -> u64 {
        (**self).responsive_epoch()
    }

    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) {
        (**self).committed_cq_basis(id)
    }

    fn sync_overlay_anchor_fallbacks(
        &mut self,
        store: &NodeStore,
        overlays: &[(NodeId, ResolvedAnchorFallback)],
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        (**self).sync_overlay_anchor_fallbacks(store, overlays, interaction)
    }

    fn measure_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<Size> {
        (**self).measure_overlay(store, id, limits, interaction)
    }

    fn fit_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<FittedOverlay> {
        (**self).fit_overlay(store, id, limits, interaction)
    }

    fn clear_changed_rects(&mut self) {
        (**self).clear_changed_rects();
    }

    fn has_in_tree_anchors(&self) -> bool {
        (**self).has_in_tree_anchors()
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
        (**self).reconcile_in_tree_anchors_with_scene(
            store,
            root,
            viewport,
            interaction,
            scroll_offset,
            fixed_visual_rects,
        )
    }
}
