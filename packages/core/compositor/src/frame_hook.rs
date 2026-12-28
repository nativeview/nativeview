//! Renderer-neutral per-frame animation hook ([`CompositorFrameHook`]) and ordered registry
//! ([`CompositorFrameHookList`]) letting capability modules (e.g. `nativeview-motion`) override
//! paint values on any compositor-backed renderer's frame clock without backends depending on them.

use std::any::TypeId;
use std::hash::Hasher;

use nativeview_abi::{NvScrollContainer, Xxh64Hasher};
use nativeview_engine::LayoutRect;
use nativeview_layout::{
    CommitHooks, HitOverrideSourceId, LaidOutScene, StackingOverrides, StoreLayoutEngine,
    StyleCascade,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceId};
use nativeview_tables::filter::FilterList;
use nativeview_tables::shape::RectShape;
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::tables::{BlendMode, MaskImage};
use nativeview_tables::transform::Transform2D;

use crate::hooks::CompositorFrameHooks;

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
    fn is_inert(&self, _node: NodeId) -> bool { false }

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

/// Ordered [`CompositorFrameHook`]s installed on one backend, deduplicated by concrete `TypeId`.
pub struct CompositorFrameHookList {
    pub(crate) hooks: Vec<(TypeId, Box<dyn CompositorFrameHook>)>,
    source_id: HitOverrideSourceId,
    list_epoch: u64,
}

impl Default for CompositorFrameHookList {
    fn default() -> Self {
        Self {
            hooks: Vec::new(),
            source_id: HitOverrideSourceId::next(),
            list_epoch: 1,
        }
    }
}

impl CompositorFrameHookList {
    /// Registers or replaces the animation hook for concrete type `H`.
    pub fn register<H: CompositorFrameHook>(&mut self, hook: H) {
        let tid = TypeId::of::<H>();
        if let Some((_, slot)) = self.hooks.iter_mut().find(|(id, _)| *id == tid) {
            *slot = Box::new(hook);
        } else {
            self.hooks.push((tid, Box::new(hook)));
        }
        self.list_epoch = self.list_epoch.wrapping_add(1).max(1);
    }

    /// Returns `(source_id, combined_epoch)` when no hooks are installed
    /// (`Some((HitOverrideSourceId::EMPTY, 0))`) or when every registered hook provides an
    /// [`CompositorFrameHook::overrides_epoch`].
    #[inline]
    pub fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        if self.hooks.is_empty() {
            return Some((HitOverrideSourceId::EMPTY, 0));
        }
        let mut h = Xxh64Hasher::new(0x484F_4F4B_4C49_5354);
        h.write_u64(self.list_epoch);
        for (_, hook) in &self.hooks {
            h.write_u64(hook.overrides_epoch()?);
        }
        Some((self.source_id, h.finish()))
    }

    /// Returns the number of registered animation hooks.
    #[inline]
    pub fn len(&self) -> usize {
        self.hooks.len()
    }

    /// Returns `true` when no animation hooks are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }

    /// Reconciles every hook after a committed frame.
    pub fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, t: TargetsOf<'_>) {
        for (_, h) in &mut self.hooks {
            h.after_commit(store, changes, t);
        }
    }

    /// Reconciles every hook after a committed frame with a [`StyleCascade`].
    pub fn after_commit_with_cascade(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        t: TargetsOf<'_>,
        cascade: &StyleCascade<'_>,
    ) {
        for (_, h) in &mut self.hooks {
            h.after_commit_with_cascade(store, changes, t, cascade);
        }
    }

    /// Reconciles nodes whose resolved targets changed without a commit.
    pub fn sync_nodes(&mut self, store: &NodeStore, dirty: &[NodeId], t: TargetsOf<'_>) {
        for (_, h) in &mut self.hooks {
            h.sync_nodes(store, dirty, t);
        }
    }

    /// Reconciles nodes whose resolved targets changed without a commit, with a [`StyleCascade`].
    pub fn sync_nodes_with_cascade(
        &mut self,
        store: &NodeStore,
        dirty: &[NodeId],
        t: TargetsOf<'_>,
        cascade: &StyleCascade<'_>,
    ) {
        for (_, h) in &mut self.hooks {
            h.sync_nodes_with_cascade(store, dirty, t, cascade);
        }
    }

    fn collect_hooks(
        &mut self,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
        rect_dirty: &mut Vec<NodeId>,
        mut f: impl FnMut(&mut dyn CompositorFrameHook, &mut Vec<NodeId>, &mut Vec<NodeId>) -> bool,
    ) -> (bool, bool) {
        let (mut any_changed, mut needs_full_sync) = (false, false);
        for (_, h) in &mut self.hooks {
            let (c0, p0, r0) = (composite_dirty.len(), paint_dirty.len(), rect_dirty.len());
            if f(h.as_mut(), composite_dirty, paint_dirty) {
                h.take_rect_dirty(rect_dirty);
                any_changed = true;
                needs_full_sync |= composite_dirty.len() == c0
                    && paint_dirty.len() == p0
                    && rect_dirty.len() == r0;
            }
            if h.take_needs_full_sync() {
                any_changed = true;
                needs_full_sync = true;
            }
        }
        (any_changed, needs_full_sync)
    }

    /// Advances every hook, collecting composite-dirty, paint-dirty, and rect-dirty nodes.
    /// Returns `(any_changed, needs_full_sync)`.
    pub fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
        rect_dirty: &mut Vec<NodeId>,
    ) -> (bool, bool) {
        self.collect_hooks(composite_dirty, paint_dirty, rect_dirty, |h, c, p| {
            h.advance_collecting(dt_s, c, p)
        })
    }

    /// Returns `true` if any registered hook needs another animation frame.
    pub fn needs_next_frame(&self) -> bool {
        self.hooks.iter().any(|(_, h)| h.needs_next_frame())
    }

    /// Applies reduce-animations preference to every hook, collecting dirty nodes.
    /// Returns `(any_changed, needs_full_sync)`.
    pub fn set_reduce_animations_collecting(
        &mut self,
        store: &NodeStore,
        reduced: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
        rect_dirty: &mut Vec<NodeId>,
    ) -> (bool, bool) {
        self.collect_hooks(composite_dirty, paint_dirty, rect_dirty, |h, c, p| {
            h.set_reduce_animations_collecting(store, reduced, c, p)
        })
    }

    /// Returns `true` when `changes` mutates a table watched by any hook.
    #[inline]
    pub fn watches_changes(&self, changes: &ChangeSet) -> bool {
        self.hooks.iter().any(|(_, h)| h.watches_changes(changes))
    }

    /// Overrides `style` with in-flight animated values of `node`.
    #[inline]
    pub fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        for (_, h) in &self.hooks {
            h.apply_visual(node, style);
        }
    }

    /// Returns `true` if any hook overrides `node`'s text color.
    #[inline]
    pub fn overrides_text_color(&self, node: NodeId) -> bool {
        self.hooks.iter().any(|(_, h)| h.overrides_text_color(node))
    }

    /// Resolves `node`'s effective transform by folding all registered frame hooks over `target`.
    #[inline]
    pub fn resolve_transform(
        &self,
        node: NodeId,
        target: Option<Transform2D>,
    ) -> Option<Transform2D> {
        self.hooks
            .iter()
            .fold(target, |tf, (_, h)| h.resolve_transform(node, tf))
    }

    /// Reconciles every hook after layout completes.
    pub fn after_layout(
        &mut self,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        scroll_only: bool,
        comp: &mut Vec<NodeId>,
        paint: &mut Vec<NodeId>,
    ) {
        for (_, h) in &mut self.hooks {
            h.after_layout(store, layout_of, scroll_of, scroll_only, comp, paint);
        }
    }

    /// Notifies every hook that `scroll_id`'s logical offset moved.
    pub fn on_scroll(
        &mut self,
        store: &NodeStore,
        scroll_id: NodeId,
        scroll_x: f32,
        scroll_y: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        for (_, h) in &mut self.hooks {
            h.on_scroll(
                store,
                scroll_id,
                scroll_x,
                scroll_y,
                composite_dirty,
                paint_dirty,
            );
        }
    }

    /// Returns `true` when any hook currently overrides at least one node's layout rect.
    #[inline]
    pub fn has_rect_overrides(&self) -> bool {
        self.hooks.iter().any(|(_, h)| h.has_rect_overrides())
    }

    /// Resolves `node`'s effective layout rect by folding all registered frame hooks over `base`.
    #[inline]
    pub fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.hooks
            .iter()
            .fold(base, |r, (_, h)| h.resolve_rect(node, r))
    }

    /// Consumes every hook's full-resync request (see [`CompositorFrameHook::take_needs_full_sync`]).
    pub fn take_needs_full_sync(&mut self) -> bool {
        self.hooks
            .iter_mut()
            .fold(false, |any, (_, h)| h.take_needs_full_sync() | any)
    }

    /// Whether any hook promotes at least one node into the top layer.
    pub fn has_top_layer_promotions(&self) -> bool {
        self.hooks.iter().any(|(_, h)| h.has_top_layer_promotions())
    }

    /// Whether any hook promotes `node` into the top layer.
    pub fn is_top_layer_promoted(&self, node: NodeId) -> bool {
        self.hooks
            .iter()
            .any(|(_, h)| h.has_top_layer_promotions() && h.is_top_layer_promoted(node))
    }

    /// The last registered hook's viewport-space rect for promoted `node`.
    pub fn promoted_rect(&self, node: NodeId) -> Option<LayoutRect> {
        self.hooks
            .iter()
            .rev()
            .find_map(|(_, h)| h.promoted_rect(node))
    }

    /// The last registered hook's clip override of `node`.
    pub fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        self.hooks
            .iter()
            .rev()
            .find_map(|(_, h)| h.resolve_clip_rect(node))
    }

    /// The last registered hook's border-shape override of `node`.
    pub fn resolve_border_shape(&self, node: NodeId) -> Option<RectShape> {
        self.hooks
            .iter()
            .rev()
            .find_map(|(_, h)| h.resolve_border_shape(node))
    }

    /// The last hook's in-flight filter list of `node` (`backdrop` selects `backdrop-filter`).
    pub fn resolve_filter(&self, node: NodeId, backdrop: bool) -> Option<FilterList> {
        self.hooks.iter().rev().find_map(|(_, h)| h.resolve_filter(node, backdrop))
    }

    /// The last hook's in-flight `mask-image` override of `node`.
    pub fn resolve_mask_image(&self, node: NodeId) -> Option<MaskImage> {
        self.hooks.iter().rev().find_map(|(_, h)| h.resolve_mask_image(node))
    }

    /// Appends nodes whose animated layout rect changed across all hooks.
    pub fn take_rect_dirty(&mut self, out: &mut Vec<NodeId>) {
        for (_, h) in &mut self.hooks {
            h.take_rect_dirty(out);
        }
    }

    /// Drops all animation state across all hooks.
    pub fn reset(&mut self) {
        for (_, h) in &mut self.hooks {
            h.reset();
        }
        self.list_epoch = self.list_epoch.wrapping_add(1).max(1);
    }
}

impl StackingOverrides for CompositorFrameHookList {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        CompositorFrameHookList::resolve_transform(self, id, base)
    }
    #[inline]
    fn resolve_opacity(&self, id: NodeId, base: f32) -> f32 {
        if self.is_empty() { return base; }
        let mut snap = VisualSnapshot { opacity: base, ..VisualSnapshot::default() };
        self.apply_visual(id, &mut snap);
        snap.opacity
    }
    #[inline]
    fn clip_override(&self, id: NodeId) -> Option<(LayoutRect, f32)> { self.resolve_clip_rect(id) }
    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        if self.is_empty() { return base; }
        let mut snap = VisualSnapshot { mix_blend_mode: base, ..VisualSnapshot::default() };
        self.apply_visual(id, &mut snap);
        snap.mix_blend_mode
    }
    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool { self.resolve_mask_image(id).is_some() }
}

impl StackingOverrides for &CompositorFrameHookList {
    #[inline] fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> { (**self).resolve_transform(id, base) }
    #[inline] fn resolve_opacity(&self, id: NodeId, base: f32) -> f32 { (**self).resolve_opacity(id, base) }
    #[inline] fn clip_override(&self, id: NodeId) -> Option<(LayoutRect, f32)> { (**self).clip_override(id) }
    #[inline] fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode { (**self).resolve_mix_blend_mode(id, base) }
    #[inline] fn has_mask_image_override(&self, id: NodeId) -> bool { (**self).has_mask_image_override(id) }
}

impl CompositorFrameHooks for CompositorFrameHookList {
    #[inline] fn is_empty(&self) -> bool { CompositorFrameHookList::is_empty(self) }
    #[inline] fn watches_changes(&self, changes: &ChangeSet) -> bool { CompositorFrameHookList::watches_changes(self, changes) }
    #[inline] fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) { CompositorFrameHookList::apply_visual(self, node, style); }
    #[inline] fn overrides_text_color(&self, node: NodeId) -> bool { CompositorFrameHookList::overrides_text_color(self, node) }
    #[inline] fn has_rect_overrides(&self) -> bool { CompositorFrameHookList::has_rect_overrides(self) }
    #[inline] fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> { CompositorFrameHookList::resolve_rect(self, node, base) }
    #[inline] fn has_top_layer_promotions(&self) -> bool { CompositorFrameHookList::has_top_layer_promotions(self) }
    #[inline] fn is_top_layer_promoted(&self, node: NodeId) -> bool { CompositorFrameHookList::is_top_layer_promoted(self, node) }
    #[inline] fn is_inert(&self, node: NodeId) -> bool { self.hooks.iter().any(|(_, h)| h.is_inert(node)) }
    #[inline] fn promoted_rect(&self, node: NodeId) -> Option<LayoutRect> { CompositorFrameHookList::promoted_rect(self, node) }
    #[inline] fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> { CompositorFrameHookList::resolve_clip_rect(self, node) }
    #[inline] fn resolve_border_shape(&self, node: NodeId) -> Option<RectShape> { CompositorFrameHookList::resolve_border_shape(self, node) }
    #[inline] fn resolve_filter(&self, node: NodeId, backdrop: bool) -> Option<FilterList> { CompositorFrameHookList::resolve_filter(self, node, backdrop) }
    #[inline] fn resolve_mask_image(&self, node: NodeId) -> Option<MaskImage> { CompositorFrameHookList::resolve_mask_image(self, node) }
    #[inline] fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> { CompositorFrameHookList::overrides_epoch(self) }
}

/// [`CommitHooks`] adapter forwarding a commit to a [`CompositorFrameHookList`] once layout is
/// current, so animated transforms place anchored top-layer overlays.
pub struct FrameCommitHooks<'a>(pub &'a mut CompositorFrameHookList);

impl<L: StoreLayoutEngine> CommitHooks<L> for FrameCommitHooks<'_> {
    fn after_layout(&mut self, scene: &LaidOutScene<L>, store: &NodeStore, changes: &ChangeSet) -> bool {
        if self.0.is_empty() { return false; }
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
pub fn node_targets<L: StoreLayoutEngine>(scene: &LaidOutScene<L>, store: &NodeStore, id: NodeId) -> NodeTargets {
    NodeTargets {
        visual: scene.effective_visual(store, id),
        transform: scene.effective_transform(store, id).unwrap_or(Transform2D::IDENTITY),
        border_shape: scene.effective_border_shape_res(store, id).unwrap_or(ResourceId::NONE),
        filter: scene.effective_filter_res(store, id).unwrap_or(ResourceId::NONE),
        backdrop_filter: scene.effective_backdrop_filter_res(store, id).unwrap_or(ResourceId::NONE),
    }
}
