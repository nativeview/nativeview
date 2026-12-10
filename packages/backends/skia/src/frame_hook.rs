//! Generic per-frame animation hook ([`SkiaFrameHook`]) letting capability modules (e.g.
//! `nativeview-motion-skia`) override paint values on the Skia frame clock without `nativeview-backend-skia`
//! depending on them.

use std::any::TypeId;

use nativeview_abi::NvScrollContainer;
use nativeview_engine::LayoutRect;
use nativeview_tables::semantics::is_subtree_closed_overlay;
use nativeview_tables::snapshots::VisualSnapshot;
use nativeview_tables::transform::Transform2D;
use nativeview_layout::{CommitHooks, LaidOutScene, StackingOverrides, StoreLayoutEngine};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::SkiaBackend;

/// Resolved (pre-animation) paint targets of a node: what it settles to once animations end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeTargets {
    /// Target visual snapshot after resolving state rules.
    pub visual: VisualSnapshot,
    /// Target 2D transform after resolving state rules.
    pub transform: Transform2D,
}

/// Resolves [`NodeTargets`] for a live node on demand.
pub type TargetsOf<'a> = &'a dyn Fn(NodeId) -> NodeTargets;

/// Stateful animation plugin driven by [`crate::SkiaBackend`]'s frame clock.
///
/// The backend reports commits and interaction-driven target changes; the hook owns all
/// animation state and overrides visual values while animations run.
pub trait SkiaFrameHook: Send + 'static {
    /// Registers every table this hook reads in the process-global static table registry.
    ///
    /// Called by [`crate::SkiaBackend::register_frame_hook`] before any frame is applied, so a
    /// wire replica (e.g. a hot-swapped cdylib host) maps the hook's table declarations to the
    /// same static slots its typed lookups use instead of fresh dynamic slots.
    fn register_tables(&self);

    /// Reconciles after a committed frame (`changes`).
    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, targets: TargetsOf<'_>);

    /// Reconciles nodes whose resolved targets changed without a commit (pointer/focus state).
    fn sync_nodes(&mut self, store: &NodeStore, dirty: &[NodeId], targets: TargetsOf<'_>);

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
    fn after_layout(&mut self, _store: &NodeStore, _layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>, _scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>, _scroll_only: bool, _composite_dirty: &mut Vec<NodeId>, _paint_dirty: &mut Vec<NodeId>) {}

    /// Notifies the hook that `scroll_id`'s logical offset moved to `(scroll_x, scroll_y)` without
    /// running layout, appending affected nodes to `composite_dirty` / `paint_dirty`.
    fn on_scroll(&mut self, _store: &NodeStore, _scroll_id: NodeId, _scroll_x: f32, _scroll_y: f32, _composite_dirty: &mut Vec<NodeId>, _paint_dirty: &mut Vec<NodeId>) {}

    /// Returns `true` when this hook currently overrides at least one node's layout rect.
    fn has_rect_overrides(&self) -> bool { false }

    /// Animated layout rect of `node`, given its canonical `base`.
    fn resolve_rect(&self, _node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> { base }

    /// Appends nodes whose animated layout rect changed since the last drain.
    fn take_rect_dirty(&mut self, _out: &mut Vec<NodeId>) {}

    /// Returns `true` when this hook currently promotes at least one node into the top layer.
    fn has_top_layer_promotions(&self) -> bool { false }

    /// Consumes a request to rebuild the whole retained scene (stacking plan included), e.g.
    /// because the set of [`Self::is_top_layer_promoted`] nodes changed. Checked after every
    /// step, commit, scroll, and reduced-motion change.
    fn take_needs_full_sync(&mut self) -> bool { false }

    /// Whether `node` paints as an extra top-layer root above every open overlay, escaping
    /// ancestor clips and stacking contexts at its layout rect. A change to the promoted set
    /// must request a full scene resync (`advance_collecting` returning `true` with no dirty node).
    fn is_top_layer_promoted(&self, _node: NodeId) -> bool { false }

    /// Viewport-space rect promoted `node` is placed at directly (its own `OVERRIDE_RECT`),
    /// replacing its layout box carried by its ancestors' scroll, sticky, and overlay offsets.
    fn promoted_rect(&self, _node: NodeId) -> Option<LayoutRect> { None }

    /// Live clip override of `node` as `(rect in its own border-box space, corner radius)`,
    /// replacing any authored `clip-path`; report changed nodes as paint-dirty.
    fn resolve_clip_rect(&self, _node: NodeId) -> Option<(LayoutRect, f32)> { None }

    /// Drops all animation state (backend reset).
    fn reset(&mut self);
}

/// Ordered [`SkiaFrameHook`]s installed on one backend, deduplicated by concrete `TypeId`.
#[derive(Default)]
pub struct SkiaFrameHooks {
    hooks: Vec<(TypeId, Box<dyn SkiaFrameHook>)>,
}

impl SkiaFrameHooks {
    /// Registers or replaces the animation hook for concrete type `H`.
    pub fn register<H: SkiaFrameHook>(&mut self, hook: H) {
        let tid = TypeId::of::<H>();
        if let Some((_, slot)) = self.hooks.iter_mut().find(|(id, _)| *id == tid) {
            *slot = Box::new(hook);
        } else {
            self.hooks.push((tid, Box::new(hook)));
        }
    }

    /// Returns the number of registered animation hooks.
    #[inline]
    pub fn len(&self) -> usize { self.hooks.len() }

    /// Returns `true` when no animation hooks are registered.
    #[inline]
    pub fn is_empty(&self) -> bool { self.hooks.is_empty() }

    pub(crate) fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, t: TargetsOf<'_>) {
        for (_, h) in &mut self.hooks { h.after_commit(store, changes, t); }
    }

    pub(crate) fn sync_nodes(&mut self, store: &NodeStore, dirty: &[NodeId], t: TargetsOf<'_>) {
        for (_, h) in &mut self.hooks { h.sync_nodes(store, dirty, t); }
    }

    fn collect_hooks(
        &mut self,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
        rect_dirty: &mut Vec<NodeId>,
        mut f: impl FnMut(&mut dyn SkiaFrameHook, &mut Vec<NodeId>, &mut Vec<NodeId>) -> bool,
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
    pub(crate) fn advance_collecting(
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

    pub(crate) fn needs_next_frame(&self) -> bool { self.hooks.iter().any(|(_, h)| h.needs_next_frame()) }

    /// Applies reduce-animations preference to every hook, collecting dirty nodes.
    /// Returns `(any_changed, needs_full_sync)`.
    pub(crate) fn set_reduce_animations_collecting(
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

    #[inline]
    pub(crate) fn watches_changes(&self, changes: &ChangeSet) -> bool { self.hooks.iter().any(|(_, h)| h.watches_changes(changes)) }

    #[inline]
    pub(crate) fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        for (_, h) in &self.hooks { h.apply_visual(node, style); }
    }

    #[inline]
    pub(crate) fn overrides_text_color(&self, node: NodeId) -> bool { self.hooks.iter().any(|(_, h)| h.overrides_text_color(node)) }

    /// Resolves `node`'s effective transform by folding all registered frame hooks over `target`.
    #[inline]
    pub fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        self.hooks.iter().fold(target, |tf, (_, h)| h.resolve_transform(node, tf))
    }

    pub(crate) fn after_layout(&mut self, store: &NodeStore, layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>, scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>, scroll_only: bool, comp: &mut Vec<NodeId>, paint: &mut Vec<NodeId>) {
        for (_, h) in &mut self.hooks { h.after_layout(store, layout_of, scroll_of, scroll_only, comp, paint); }
    }

    pub(crate) fn on_scroll(&mut self, store: &NodeStore, scroll_id: NodeId, scroll_x: f32, scroll_y: f32, composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>) {
        for (_, h) in &mut self.hooks { h.on_scroll(store, scroll_id, scroll_x, scroll_y, composite_dirty, paint_dirty); }
    }

    /// Returns `true` when any hook currently overrides at least one node's layout rect.
    #[inline]
    pub fn has_rect_overrides(&self) -> bool { self.hooks.iter().any(|(_, h)| h.has_rect_overrides()) }

    /// Resolves `node`'s effective layout rect by folding all registered frame hooks over `base`.
    #[inline]
    pub fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.hooks.iter().fold(base, |r, (_, h)| h.resolve_rect(node, r))
    }

    /// Consumes every hook's full-resync request (see [`SkiaFrameHook::take_needs_full_sync`]).
    pub(crate) fn take_needs_full_sync(&mut self) -> bool {
        self.hooks.iter_mut().fold(false, |any, (_, h)| h.take_needs_full_sync() | any)
    }

    /// Whether any hook promotes at least one node into the top layer.
    pub fn has_top_layer_promotions(&self) -> bool { self.hooks.iter().any(|(_, h)| h.has_top_layer_promotions()) }

    /// Whether any hook promotes `node` into the top layer.
    pub fn is_top_layer_promoted(&self, node: NodeId) -> bool {
        self.hooks.iter().any(|(_, h)| h.has_top_layer_promotions() && h.is_top_layer_promoted(node))
    }

    /// The last registered hook's viewport-space rect for promoted `node`.
    pub fn promoted_rect(&self, node: NodeId) -> Option<LayoutRect> {
        self.hooks.iter().rev().find_map(|(_, h)| h.promoted_rect(node))
    }

    /// The last registered hook's clip override of `node`.
    pub fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        self.hooks.iter().rev().find_map(|(_, h)| h.resolve_clip_rect(node))
    }

    pub(crate) fn take_rect_dirty(&mut self, out: &mut Vec<NodeId>) {
        for (_, h) in &mut self.hooks { h.take_rect_dirty(out); }
    }

    pub(crate) fn reset(&mut self) {
        for (_, h) in &mut self.hooks { h.reset(); }
    }
}

impl StackingOverrides for SkiaFrameHooks {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        SkiaFrameHooks::resolve_transform(self, id, base)
    }

    #[inline]
    fn resolve_opacity(&self, id: NodeId, base: f32) -> f32 {
        if self.is_empty() {
            return base;
        }
        let mut snap = VisualSnapshot { opacity: base, ..VisualSnapshot::default() };
        self.apply_visual(id, &mut snap);
        snap.opacity
    }

    #[inline]
    fn has_clip_override(&self, id: NodeId) -> bool {
        self.resolve_clip_rect(id).is_some_and(|(r, radius)| r.sanitized_clip(radius).is_some())
    }
}

impl StackingOverrides for &SkiaFrameHooks {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        <SkiaFrameHooks as StackingOverrides>::resolve_transform(self, id, base)
    }

    #[inline]
    fn resolve_opacity(&self, id: NodeId, base: f32) -> f32 {
        <SkiaFrameHooks as StackingOverrides>::resolve_opacity(self, id, base)
    }

    #[inline]
    fn has_clip_override(&self, id: NodeId) -> bool {
        self.resolve_clip_rect(id).is_some_and(|(r, radius)| r.sanitized_clip(radius).is_some())
    }
}

impl nativeview_compositor::CompositorFrameHooks for SkiaFrameHooks {
    #[inline] fn is_empty(&self) -> bool { SkiaFrameHooks::is_empty(self) }
    #[inline] fn watches_changes(&self, changes: &ChangeSet) -> bool { SkiaFrameHooks::watches_changes(self, changes) }
    #[inline] fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) { SkiaFrameHooks::apply_visual(self, node, style); }
    #[inline] fn overrides_text_color(&self, node: NodeId) -> bool { SkiaFrameHooks::overrides_text_color(self, node) }
    #[inline] fn has_rect_overrides(&self) -> bool { SkiaFrameHooks::has_rect_overrides(self) }
    #[inline] fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> { SkiaFrameHooks::resolve_rect(self, node, base) }
    #[inline] fn has_top_layer_promotions(&self) -> bool { SkiaFrameHooks::has_top_layer_promotions(self) }
    #[inline] fn is_top_layer_promoted(&self, node: NodeId) -> bool { SkiaFrameHooks::is_top_layer_promoted(self, node) }
    #[inline] fn promoted_rect(&self, node: NodeId) -> Option<LayoutRect> { SkiaFrameHooks::promoted_rect(self, node) }
    #[inline] fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> { SkiaFrameHooks::resolve_clip_rect(self, node) }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Installs a per-frame animation hook (e.g. `nativeview_motion_skia::MotionDriver`).
    pub fn register_frame_hook<H: SkiaFrameHook>(&mut self, hook: H) -> &mut Self {
        hook.register_tables();
        self.frame_hooks.register(hook);
        self
    }

    /// Whether any hook still animates (`false` lets the host's display link sleep at 0% idle CPU).
    #[inline]
    pub fn needs_next_frame(&self) -> bool {
        self.frame_hooks.needs_next_frame() || self.has_active_scroll_physics()
    }

    /// Applies the reduce-animations preference to every hook, incrementally updating the retained
    /// scene when values changed.
    pub fn set_reduce_animations(&mut self, store: &NodeStore, reduced: bool) {
        if self
            .layout_tree
            .scene_mut()
            .set_scroll_reduced_motion(reduced)
        {
            self.sync_scroll_physics_nodes(store, true);
        }
        let mut composite_dirty = std::mem::take(&mut self.motion_scratch);
        let mut paint_dirty = std::mem::take(&mut self.motion_paint_scratch);
        let mut rect_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        composite_dirty.clear();
        paint_dirty.clear();
        rect_dirty.clear();
        let (changed, needs_full) = self.frame_hooks.set_reduce_animations_collecting(
            store,
            reduced,
            &mut composite_dirty,
            &mut paint_dirty,
            &mut rect_dirty,
        );
        if changed {
            if needs_full {
                self.sync_full_scene(store);
            } else {
                if !composite_dirty.is_empty() {
                    self.update_scene_composite_nodes(store, &composite_dirty);
                }
                if !paint_dirty.is_empty() {
                    self.update_scene_paint_nodes(store, &paint_dirty);
                }
                if !rect_dirty.is_empty() {
                    self.update_scene_rect_override_nodes(store, &rect_dirty);
                }
            }
        }
        self.motion_scratch = composite_dirty;
        self.motion_paint_scratch = paint_dirty;
        self.plugin_dirty_scratch = rect_dirty;
    }

    /// Effective visual of `node` including in-flight animated values.
    pub fn animated_style(&self, store: &NodeStore, node: NodeId) -> Option<VisualSnapshot> {
        if !store.is_live(node) {
            return None;
        }
        let mut style = self.layout_tree.effective_visual(store, node);
        self.frame_hooks.apply_visual(node, &mut style);
        Some(style)
    }

    /// Effective 2D transform of `node` including in-flight animated overrides.
    pub fn animated_transform(&self, store: &NodeStore, node: NodeId) -> Option<Transform2D> {
        if !store.is_live(node) {
            return None;
        }
        self.frame_hooks
            .resolve_transform(node, self.layout_tree.effective_transform(store, node))
            .or(Some(Transform2D::IDENTITY))
    }

    /// Effective non-identity 2D transform of `node` including any in-flight animated override.
    #[inline]
    pub fn effective_transform(&self, store: &NodeStore, node: NodeId) -> Option<Transform2D> {
        let base = self.layout_tree.effective_transform(store, node);
        self.frame_hooks
            .resolve_transform(node, base)
            .filter(|tf| !tf.is_identity())
    }

    /// Advances every hook by `dt_s`, applying zero-alloc composite or incremental paint updates
    /// when values changed; returns whether another frame is needed.
    pub fn advance_animations(&mut self, store: &NodeStore, dt_s: f32) -> bool {
        self.advance_animations_tracking(store, dt_s, None).0
    }

    /// Like [`Self::advance_animations`], optionally recording deduplicated nodes whose effective
    /// transform changed (including settling back to [`Transform2D::IDENTITY`]) into
    /// `transform_dirty` and returning `(still_animating, needs_full_sync)`.
    pub fn advance_animations_tracking(
        &mut self,
        store: &NodeStore,
        dt_s: f32,
        transform_dirty: Option<&mut Vec<NodeId>>,
    ) -> (bool, bool) {
        let mut composite_dirty = std::mem::take(&mut self.motion_scratch);
        let mut paint_dirty = std::mem::take(&mut self.motion_paint_scratch);
        let mut rect_dirty = std::mem::take(&mut self.plugin_dirty_scratch);
        composite_dirty.clear();
        paint_dirty.clear();
        rect_dirty.clear();
        let (stepped, needs_full) = self.frame_hooks.advance_collecting(
            dt_s,
            &mut composite_dirty,
            &mut paint_dirty,
            &mut rect_dirty,
        );
        if stepped {
            if needs_full {
                self.sync_full_scene(store);
            } else {
                if !composite_dirty.is_empty() {
                    if let Some(out) = transform_dirty {
                        for &id in &composite_dirty {
                            let prev_tf = self
                                .scene
                                .transform_for_node(id)
                                .and_then(|n| n.has_transform().then_some(n.local_transform));
                            let next_tf = self.effective_transform(store, id);
                            if prev_tf != next_tf && !out.contains(&id) {
                                out.push(id);
                            }
                        }
                    }
                    self.update_scene_composite_nodes(store, &composite_dirty);
                }
                if !paint_dirty.is_empty() {
                    self.update_scene_paint_nodes(store, &paint_dirty);
                }
                if !rect_dirty.is_empty() {
                    self.update_scene_rect_override_nodes(store, &rect_dirty);
                }
            }
        }
        let still_animating = self.frame_hooks.needs_next_frame();
        self.motion_scratch = composite_dirty;
        self.motion_paint_scratch = paint_dirty;
        self.plugin_dirty_scratch = rect_dirty;
        (still_animating, stepped && needs_full)
    }

    pub(crate) fn notify_frame_hooks_after_layout(&mut self, store: &NodeStore, scroll_only: bool, comp: &mut Vec<NodeId>, paint: &mut Vec<NodeId>) {
        if self.frame_hooks.is_empty() { return; }
        let scene = self.layout_tree.scene();
        let layout_of = |id: NodeId| -> Option<LayoutRect> {
            if !store.is_connected(id) || store.is_inline(id)
                || nativeview_compositor::is_subtree_display_none_effective(store, scene, id)
                || is_subtree_closed_overlay(store, id)
                || nativeview_compositor::is_node_display_contents_effective(store, scene, id)
            { return None; }
            scene.layout_of(id)
        };
        let scroll_of = |id: NodeId| scene.scroll_container_state(store, id).map(|c| (c, scene.scroll_offset(id)));
        self.frame_hooks.after_layout(store, &layout_of, &scroll_of, scroll_only, comp, paint);
    }

    pub(crate) fn sync_frame_hooks(&mut self, store: &NodeStore, dirty: &[NodeId]) {
        if self.frame_hooks.is_empty() {
            return;
        }
        let scene = self.layout_tree.scene();
        let targets = |id| node_targets(scene, store, id);
        self.frame_hooks.sync_nodes(store, dirty, &targets);
    }
}

/// [`CommitHooks`] of a Skia commit: frame hooks observe the commit once layout is current, and
/// their animated transforms place anchored top-layer overlays.
pub(crate) struct FrameCommitHooks<'a>(pub(crate) &'a mut SkiaFrameHooks);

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
        self.0.after_commit(store, changes, &targets);
        self.0.watches_changes(changes)
    }

    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        self.0.resolve_transform(id, base)
    }
}

fn node_targets<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    id: NodeId,
) -> NodeTargets {
    NodeTargets {
        visual: scene.effective_visual(store, id),
        transform: scene
            .effective_transform(store, id)
            .unwrap_or(Transform2D::IDENTITY),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;

    struct HookA(Arc<AtomicUsize>);
    impl SkiaFrameHook for HookA {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            true
        }
        fn needs_next_frame(&self) -> bool {
            false
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool {
            false
        }
        fn reset(&mut self) {}
    }

    struct HookB(Arc<AtomicUsize>);
    impl SkiaFrameHook for HookB {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            true
        }
        fn needs_next_frame(&self) -> bool {
            false
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool {
            false
        }
        fn reset(&mut self) {}
    }

    #[test]
    fn register_deduplicates_by_type_id_replacing_existing_hook() {
        let mut hooks = SkiaFrameHooks::default();
        let first_a = Arc::new(AtomicUsize::new(0));
        let second_a = Arc::new(AtomicUsize::new(0));
        let b_count = Arc::new(AtomicUsize::new(0));

        hooks.register(HookA(Arc::clone(&first_a)));
        hooks.register(HookA(Arc::clone(&second_a)));
        assert_eq!(hooks.len(), 1, "re-registering HookA must replace in-place");

        hooks.register(HookB(Arc::clone(&b_count)));
        assert_eq!(hooks.len(), 2, "distinct hook type must coexist");

        let (mut comp, mut paint, mut rect) = (Vec::new(), Vec::new(), Vec::new());
        let (changed, _) = hooks.advance_collecting(0.016, &mut comp, &mut paint, &mut rect);
        assert!(changed);
        assert_eq!(first_a.load(Ordering::Relaxed), 0, "replaced hook must not run");
        assert_eq!(second_a.load(Ordering::Relaxed), 1, "replacement hook must run once");
        assert_eq!(b_count.load(Ordering::Relaxed), 1, "distinct hook must run once");
    }
}
