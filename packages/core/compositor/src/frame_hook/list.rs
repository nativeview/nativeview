//! Ordered [`CompositorFrameHookList`] registry implementing [`StackingOverrides`] and
//! [`CompositorFrameHooks`].

use std::any::TypeId;
use std::hash::Hasher;

use nativeview_abi::{NvParamOverride, NvScrollContainer, Xxh64Hasher};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::{finalize_param_overrides_vec, LayoutRect};
use nativeview_layout::{HitOverrideSourceId, StackingOverrides, StyleCascade};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::filter::FilterList;
use nativeview_tables::shape::RectShape;
use nativeview_tables::tables::{BlendMode, MaskImage};
use nativeview_tables::transform::Transform2D;

use crate::hooks::CompositorFrameHooks;

use super::{CompositorFrameHook, LayoutOffsets, TargetsOf};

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
        param_dirty: &mut Vec<NodeId>,
        mut f: impl FnMut(&mut dyn CompositorFrameHook, &mut Vec<NodeId>, &mut Vec<NodeId>) -> bool,
    ) -> (bool, bool) {
        let (mut any_changed, mut needs_full_sync) = (false, false);
        for (_, h) in &mut self.hooks {
            let (c0, p0, r0, pm0) = (
                composite_dirty.len(),
                paint_dirty.len(),
                rect_dirty.len(),
                param_dirty.len(),
            );
            let stepped = f(h.as_mut(), composite_dirty, paint_dirty);
            h.take_param_dirty(param_dirty);
            let param_changed = param_dirty.len() > pm0;
            if stepped {
                h.take_rect_dirty(rect_dirty);
                any_changed = true;
                needs_full_sync |= composite_dirty.len() == c0
                    && paint_dirty.len() == p0
                    && rect_dirty.len() == r0
                    && !param_changed;
            } else if param_changed {
                any_changed = true;
            }
            if h.take_needs_full_sync() {
                any_changed = true;
                needs_full_sync = true;
            }
        }
        (any_changed, needs_full_sync)
    }

    /// Advances every hook, collecting composite-dirty, paint-dirty, rect-dirty, and param-dirty
    /// nodes. Returns `(any_changed, needs_full_sync)`.
    pub fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
        rect_dirty: &mut Vec<NodeId>,
        param_dirty: &mut Vec<NodeId>,
    ) -> (bool, bool) {
        self.collect_hooks(
            composite_dirty,
            paint_dirty,
            rect_dirty,
            param_dirty,
            |h, c, p| h.advance_collecting(dt_s, c, p),
        )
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
        param_dirty: &mut Vec<NodeId>,
    ) -> (bool, bool) {
        self.collect_hooks(
            composite_dirty,
            paint_dirty,
            rect_dirty,
            param_dirty,
            |h, c, p| h.set_reduce_animations_collecting(store, reduced, c, p),
        )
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

    /// Reconciles every hook after layout completes, supplying per-node [`LayoutOffsets`]
    /// (sticky clamping and top-layer overlay-origin deltas).
    #[allow(clippy::too_many_arguments)]
    pub fn after_layout_with_offsets(
        &mut self,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        offsets_of: &dyn Fn(NodeId) -> LayoutOffsets,
        scroll_only: bool,
        comp: &mut Vec<NodeId>,
        paint: &mut Vec<NodeId>,
    ) {
        for (_, h) in &mut self.hooks {
            h.after_layout_with_offsets(
                store,
                layout_of,
                scroll_of,
                offsets_of,
                scroll_only,
                comp,
                paint,
            );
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

    /// Like [`Self::on_scroll`], additionally supplying live [`LayoutOffsets`] for sticky updates.
    #[allow(clippy::too_many_arguments)]
    pub fn on_scroll_with_offsets(
        &mut self,
        store: &NodeStore,
        scroll_id: NodeId,
        scroll_x: f32,
        scroll_y: f32,
        offsets_of: &dyn Fn(NodeId) -> LayoutOffsets,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        for (_, h) in &mut self.hooks {
            h.on_scroll_with_offsets(
                store,
                scroll_id,
                scroll_x,
                scroll_y,
                offsets_of,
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
        self.hooks
            .iter()
            .rev()
            .find_map(|(_, h)| h.resolve_filter(node, backdrop))
    }

    /// The last hook's in-flight `mask-image` override of `node`.
    pub fn resolve_mask_image(&self, node: NodeId) -> Option<MaskImage> {
        self.hooks
            .iter()
            .rev()
            .find_map(|(_, h)| h.resolve_mask_image(node))
    }

    /// Appends nodes whose animated layout rect changed across all hooks.
    pub fn take_rect_dirty(&mut self, out: &mut Vec<NodeId>) {
        for (_, h) in &mut self.hooks {
            h.take_rect_dirty(out);
        }
    }

    /// Returns the last hook's active parameter overrides for `node` (`&[]` when none).
    #[inline]
    pub fn param_overrides(&self, node: NodeId) -> &[NvParamOverride] {
        for (_, h) in self.hooks.iter().rev() {
            let slice = h.param_overrides(node);
            if !slice.is_empty() {
                return slice;
            }
        }
        &[]
    }

    /// Returns `true` when any hook currently holds active parameter overrides.
    #[inline]
    pub fn has_param_overrides(&self) -> bool {
        self.hooks.iter().any(|(_, h)| h.has_param_overrides())
    }

    /// Clears `out` (preserving capacity) and collects all active parameter overrides from every
    /// hook, finalizing (sanitizing, stably sorting, and last-writer-wins deduping) in place.
    pub fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
        out.clear();
        for (_, h) in &self.hooks {
            if h.has_param_overrides() {
                h.collect_all_param_overrides(out);
            }
        }
        if !out.is_empty() {
            finalize_param_overrides_vec(out);
        }
    }

    /// Appends nodes whose parameter overrides changed or settled across all hooks.
    pub fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
        for (_, h) in &mut self.hooks {
            h.take_param_dirty(out);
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
        if self.is_empty() {
            return base;
        }
        let mut snap = VisualSnapshot { opacity: base, ..VisualSnapshot::default() };
        self.apply_visual(id, &mut snap);
        snap.opacity
    }
    #[inline]
    fn clip_override(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        self.resolve_clip_rect(id)
    }
    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        if self.is_empty() {
            return base;
        }
        let mut snap = VisualSnapshot { mix_blend_mode: base, ..VisualSnapshot::default() };
        self.apply_visual(id, &mut snap);
        snap.mix_blend_mode
    }
    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        self.resolve_mask_image(id).is_some()
    }
}

impl StackingOverrides for &CompositorFrameHookList {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        (**self).resolve_transform(id, base)
    }
    #[inline]
    fn resolve_opacity(&self, id: NodeId, base: f32) -> f32 {
        (**self).resolve_opacity(id, base)
    }
    #[inline]
    fn clip_override(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        (**self).clip_override(id)
    }
    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        (**self).resolve_mix_blend_mode(id, base)
    }
    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        (**self).has_mask_image_override(id)
    }
}

impl CompositorFrameHooks for CompositorFrameHookList {
    #[inline] fn is_empty(&self) -> bool { CompositorFrameHookList::is_empty(self) }
    #[inline] fn watches_changes(&self, changes: &ChangeSet) -> bool { CompositorFrameHookList::watches_changes(self, changes) }
    #[inline] fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) { CompositorFrameHookList::apply_visual(self, node, style); }
    #[inline] fn overrides_text_color(&self, node: NodeId) -> bool { CompositorFrameHookList::overrides_text_color(self, node) }
    #[inline] fn has_rect_overrides(&self) -> bool { CompositorFrameHookList::has_rect_overrides(self) }
    #[inline] fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> { CompositorFrameHookList::resolve_rect(self, node, base) }
    #[inline] fn param_overrides(&self, node: NodeId) -> &[NvParamOverride] { CompositorFrameHookList::param_overrides(self, node) }
    #[inline] fn has_param_overrides(&self) -> bool { CompositorFrameHookList::has_param_overrides(self) }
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
