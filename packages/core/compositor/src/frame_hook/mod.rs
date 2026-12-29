//! Renderer-neutral per-frame animation hook ([`CompositorFrameHook`]) and ordered registry
//! ([`CompositorFrameHookList`]) letting capability modules (e.g. `nativeview-motion`) override
//! paint values on any compositor-backed renderer's frame clock without backends depending on them.

mod list;

use nativeview_abi::{NvParamOverride, NvScrollContainer};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::LayoutRect;
use nativeview_layout::{CommitHooks, LaidOutScene, StoreLayoutEngine, StyleCascade};
use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceId};
use nativeview_tables::filter::FilterList;
use nativeview_tables::shape::RectShape;
use nativeview_tables::tables::MaskImage;
use nativeview_tables::transform::Transform2D;

pub use list::CompositorFrameHookList;

/// Per-node layout-space translation offsets applied between layout and viewport space:
/// CSS `position: sticky` clamping and top-layer overlay origin deltas.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayoutOffsets {
    /// CSS `position: sticky` offset `(dx, dy)` in logical points (`[0.0, 0.0]` when unshifted).
    pub sticky: [f32; 2],
    /// When the node is an open hoisted top-layer overlay root, `Some([origin_x - rect.x,
    /// origin_y - rect.y])` (indicating that ancestor scroll/transforms above it do not apply).
    pub overlay_delta: Option<[f32; 2]>,
}

/// Resolves `id`'s live sticky clamp and top-layer overlay-origin delta from a [`LaidOutScene`].
#[inline]
pub fn scene_layout_offsets<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    id: NodeId,
) -> LayoutOffsets {
    let (sx, sy) = scene.compute_sticky_delta(store, id);
    let overlay_delta = scene.resolved_overlay(id).and_then(|ro| {
        let base = scene.layout_of(id)?;
        Some([ro.origin_x - base.x, ro.origin_y - base.y])
    });
    LayoutOffsets { sticky: [sx, sy], overlay_delta }
}

/// Resolved (pre-animation) paint targets of a node: what it settles to once animations end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeTargets {
    /// Target visual snapshot after resolving state rules.
    pub visual: VisualSnapshot,
    /// Target 2D transform after resolving state rules.
    pub transform: Transform2D,
    /// Target `nv.res.box_shape` border shape after resolving state rules (`NONE` when unset).
    pub border_shape: ResourceId,
    /// Target `filter` list resource after resolving state rules (`NONE` when unset).
    pub filter: ResourceId,
    /// Target `backdrop-filter` list resource after resolving state rules (`NONE` when unset).
    pub backdrop_filter: ResourceId,
}

/// Resolves [`NodeTargets`] for a live node on demand.
pub type TargetsOf<'a> = &'a dyn Fn(NodeId) -> NodeTargets;

/// Stateful animation plugin driven by a compositor-backed renderer's frame clock.
///
/// The backend reports commits and interaction-driven target changes; the hook owns all
/// animation state and overrides visual values while animations run.
pub trait CompositorFrameHook: Send + 'static {
    /// Registers every table this hook reads in the process-global static table registry.
    ///
    /// Called by a backend's `register_frame_hook` before any frame is applied, so a wire replica
    /// (e.g. a hot-swapped cdylib host) maps the hook's table declarations to the same static
    /// slots its typed lookups use instead of fresh dynamic slots.
    fn register_tables(&self);

    /// Reconciles after a committed frame (`changes`).
    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, targets: TargetsOf<'_>);

    /// Reconciles after a committed frame with access to the current [`StyleCascade`].
    fn after_commit_with_cascade(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        targets: TargetsOf<'_>,
        _cascade: &StyleCascade<'_>,
    ) {
        self.after_commit(store, changes, targets);
    }

    /// Reconciles nodes whose resolved targets changed without a commit (pointer/focus state).
    fn sync_nodes(&mut self, store: &NodeStore, dirty: &[NodeId], targets: TargetsOf<'_>);

    /// Reconciles nodes whose resolved targets changed without a commit, with [`StyleCascade`].
    fn sync_nodes_with_cascade(
        &mut self,
        store: &NodeStore,
        dirty: &[NodeId],
        targets: TargetsOf<'_>,
        _cascade: &StyleCascade<'_>,
    ) {
        self.sync_nodes(store, dirty, targets);
    }

    /// Advances by `dt_s` seconds; returns `true` when painted values changed.
    fn advance(&mut self, dt_s: f32) -> bool;

    /// Advances by `dt_s` seconds, pushing nodes whose compositor-only properties (`opacity`,
    /// `transform`) changed into `composite_dirty` and nodes whose painted properties (`background`,
    /// `color`, `border`, `border_radius`) changed into `paint_dirty`. Returns `true` when any
    /// painted value changed.
    ///
    /// Hooks that return `true` while leaving both dirty slices unchanged trigger a conservative
    /// full-scene resync.
    fn advance_collecting(
        &mut self,
        dt_s: f32,
        _composite_dirty: &mut Vec<NodeId>,
        _paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        self.advance(dt_s)
    }

    /// Whether another frame must be scheduled (`false` lets display links sleep).
    fn needs_next_frame(&self) -> bool;

    /// Applies the user's reduce-animations preference; returns `true` when painted values changed.
    fn set_reduce_animations(&mut self, reduced: bool) -> bool;

    /// Applies the user's reduce-animations preference, collecting affected nodes as in
    /// [`Self::advance_collecting`]. Returns `true` when any painted value changed.
    fn set_reduce_animations_collecting(
        &mut self,
        _store: &NodeStore,
        reduced: bool,
        _composite_dirty: &mut Vec<NodeId>,
        _paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        self.set_reduce_animations(reduced)
    }

    /// Returns `true` when `changes` mutates a table watched by this hook (e.g. `Motion`) that
    /// requires paint-tier scene classification even without a `Visual` paint effect.
    fn watches_changes(&self, _changes: &ChangeSet) -> bool {
        false
    }

    /// Overrides `style` with in-flight animated values of `node`.
    fn apply_visual(&self, _node: NodeId, _style: &mut VisualSnapshot) {}

    /// Whether the animated text color of `node` must win over inherited typography.
    fn overrides_text_color(&self, _node: NodeId) -> bool {
        false
    }

    /// Animated transform of `node`, given its resolved `target`.
    fn resolve_transform(&self, _node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        target
    }

    /// Reconciles after layout (including in-tree anchor resolution) completes; `layout_of`
    /// returns `Some(rect)` only for effectively visible laid-out box nodes, and `scroll_of`
    /// returns cascaded `(NvScrollContainer, (scroll_x, scroll_y))` for visible scroll containers.
    fn after_layout(
        &mut self,
        _store: &NodeStore,
        _layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        _scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        _scroll_only: bool,
        _composite_dirty: &mut Vec<NodeId>,
        _paint_dirty: &mut Vec<NodeId>,
    ) {
    }

    /// Like [`Self::after_layout`], additionally providing per-node [`LayoutOffsets`] (sticky
    /// clamping and top-layer overlay-origin deltas) for pixel-exact canonical viewport projection.
    #[allow(clippy::too_many_arguments)]
    fn after_layout_with_offsets(
        &mut self,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        _offsets_of: &dyn Fn(NodeId) -> LayoutOffsets,
        scroll_only: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        self.after_layout(store, layout_of, scroll_of, scroll_only, composite_dirty, paint_dirty);
    }

    /// Notifies the hook that `scroll_id`'s logical offset moved to `(scroll_x, scroll_y)` without
    /// running layout, appending affected nodes to `composite_dirty` / `paint_dirty`.
    fn on_scroll(
        &mut self,
        _store: &NodeStore,
        _scroll_id: NodeId,
        _scroll_x: f32,
        _scroll_y: f32,
        _composite_dirty: &mut Vec<NodeId>,
        _paint_dirty: &mut Vec<NodeId>,
    ) {
    }

    /// Like [`Self::on_scroll`], additionally providing per-node [`LayoutOffsets`] so sticky
    /// offsets update live as scroll containers move.
    #[allow(clippy::too_many_arguments)]
    fn on_scroll_with_offsets(
        &mut self,
        store: &NodeStore,
        scroll_id: NodeId,
        scroll_x: f32,
        scroll_y: f32,
        _offsets_of: &dyn Fn(NodeId) -> LayoutOffsets,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        self.on_scroll(store, scroll_id, scroll_x, scroll_y, composite_dirty, paint_dirty);
    }

    /// Returns `true` when this hook currently overrides at least one node's layout rect.
    fn has_rect_overrides(&self) -> bool {
        false
    }

    /// Animated layout rect of `node`, given its canonical `base`.
    fn resolve_rect(&self, _node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        base
    }

    /// Appends nodes whose animated layout rect changed since the last drain.
    fn take_rect_dirty(&mut self, _out: &mut Vec<NodeId>) {}

    /// Active sorted parameter overrides for `node` (`&[]` when none).
    fn param_overrides(&self, _node: NodeId) -> &[NvParamOverride] {
        &[]
    }

    /// Returns `true` when this hook currently holds any active parameter overrides.
    fn has_param_overrides(&self) -> bool {
        false
    }

    /// Appends all active parameter overrides owned by this hook into `out`.
    fn collect_all_param_overrides(&self, _out: &mut Vec<NvParamOverride>) {}

    /// Appends nodes whose parameter overrides changed or settled since the last drain.
    fn take_param_dirty(&mut self, _out: &mut Vec<NodeId>) {}

    /// Returns `true` when this hook currently promotes at least one node into the top layer.
    fn has_top_layer_promotions(&self) -> bool {
        false
    }

    /// Consumes a request to rebuild the whole retained scene (stacking plan included), e.g.
    /// because the set of [`Self::is_top_layer_promoted`] nodes changed. Checked after every
    /// step, commit, scroll, and reduced-motion change.
    fn take_needs_full_sync(&mut self) -> bool {
        false
    }

    /// Whether `node` paints as an extra top-layer root above every open overlay, escaping
    /// ancestor clips and stacking contexts at its layout rect. A change to the promoted set
    /// must request a full scene resync (`advance_collecting` returning `true` with no dirty node).
    fn is_top_layer_promoted(&self, _node: NodeId) -> bool {
        false
    }

    /// Whether the painted subtree should be excluded from pointer hits.
    fn is_inert(&self, _node: NodeId) -> bool {
        false
    }

    /// Viewport-space rect promoted `node` is placed at directly (its own `OVERRIDE_RECT`),
    /// replacing its layout box carried by its ancestors' scroll, sticky, and overlay offsets.
    fn promoted_rect(&self, _node: NodeId) -> Option<LayoutRect> {
        None
    }

    /// Live clip override of `node` as `(rect in its own border-box space, corner radius)`,
    /// replacing any authored `clip-path`; report changed nodes as paint-dirty.
    fn resolve_clip_rect(&self, _node: NodeId) -> Option<(LayoutRect, f32)> {
        None
    }

    /// In-flight border shape of `node` (a corner-shape transition) replacing its authored
    /// corners for paint; report changed nodes as paint-dirty.
    fn resolve_border_shape(&self, _node: NodeId) -> Option<RectShape> {
        None
    }

    /// In-flight `filter` / `backdrop-filter` list of `node` (a filter transition) replacing its
    /// authored list for paint; report changed nodes as paint-dirty.
    fn resolve_filter(&self, _node: NodeId, _backdrop: bool) -> Option<FilterList> {
        None
    }

    /// In-flight `mask-image` override of `node`, replacing its authored mask for paint.
    fn resolve_mask_image(&self, _node: NodeId) -> Option<MaskImage> {
        None
    }

    /// Optional monotonic epoch bumped whenever this hook's stacking-relevant overrides
    /// (transform, clip rect, or top-layer promotions) may have changed. Returning `None`
    /// (default) causes callers to fall back to `StackingPlan::has_override_mismatch`.
    #[inline]
    fn overrides_epoch(&self) -> Option<u64> {
        None
    }

    /// Drops all animation state (backend reset).
    fn reset(&mut self);

    /// Appends live active animations owned by this hook for the DevTools Timeline inspector
    /// (opt-in `devtools` feature; default no-op).
    #[cfg(feature = "devtools")]
    #[inline]
    fn collect_active_animations(
        &self,
        _out: &mut Vec<nativeview_engine::devtools::ActiveAnimationInfo>,
    ) {
    }
}

/// [`CommitHooks`] adapter forwarding a commit to a [`CompositorFrameHookList`] once layout is
/// current, so animated transforms place anchored top-layer overlays.
pub struct FrameCommitHooks<'a>(pub &'a mut CompositorFrameHookList);

impl<L: StoreLayoutEngine> CommitHooks<L> for FrameCommitHooks<'_> {
    fn after_layout(
        &mut self,
        scene: &LaidOutScene<L>,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let targets = |id| node_targets(scene, store, id);
        let cascade = scene.style_cascade();
        let erased: StyleCascade<'_> = StyleCascade {
            responsive: cascade.responsive,
            interaction: cascade.interaction,
            inert: cascade.inert,
        };
        self.0.after_commit_with_cascade(store, changes, &targets, &erased);
        self.0.watches_changes(changes)
    }
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        self.0.resolve_transform(id, base)
    }
}

/// Resolves pre-animation [`NodeTargets`] for `id` from `scene` and `store`.
pub fn node_targets<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    id: NodeId,
) -> NodeTargets {
    NodeTargets {
        visual: scene.effective_visual(store, id),
        transform: scene
            .effective_transform(store, id)
            .unwrap_or(Transform2D::IDENTITY),
        border_shape: scene
            .effective_border_shape_res(store, id)
            .unwrap_or(ResourceId::NONE),
        filter: scene
            .effective_filter_res(store, id)
            .unwrap_or(ResourceId::NONE),
        backdrop_filter: scene
            .effective_backdrop_filter_res(store, id)
            .unwrap_or(ResourceId::NONE),
    }
}
