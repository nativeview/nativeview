//! Shared zero-allocation hit-test geometry over [`LaidOutScene`] driven by [`StackingPlan`]:
//! CSS 2.1 Appendix E reverse stacking walk, top-layer [`Overlay`] modal/scrim hit-blocking,
//! containing-block overflow clipping & scroll shifts, sticky clamping, `Transform2D` inverse
//! mapping (with optional animated transform override), `display: contents` flattening, and
//! DOM ancestor bubbling.

use nve_abi::NVE_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS;
use nve_engine::LayoutRect;
use nve_store::{NodeId, NodeStore};
use nve_tables::layout_ext::compute_sticky_offset;
use nve_tables::snapshots::transform_from_patch_view;
use nve_tables::tables::{
    Interaction, Layout as NveLayout, Link, Overflow, PointerEvents, Position, Scroll,
    TextInput, Transform as TransformTable, generates_box,
};
use nve_tables::transform::Transform2D;

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::hit_test_helpers::{
    HitFrame, HitStack, bubble_dom_ancestors, paragraph_content_insets, point_in_text_foreground,
};
use super::stacking::{
    ClipScrollIdx, SceneStackingStyleSource, ScopeIdx, ScopeKind, StackingPlan,
};
use super::{LaidOutScene, length_to_dim};

const MAX_INLINE_CLIP_CHAIN: usize = 64;

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Nearest ancestor of `id` that generates a box (skips `display: contents` ancestors).
    fn box_parent(store: &NodeStore, id: NodeId) -> Option<NodeId> {
        let mut cur = store.parent(id);
        for _ in 0..MAX_TREE_DEPTH {
            let anc = cur?;
            if generates_box(store, anc) {
                return Some(anc);
            }
            cur = store.parent(anc);
        }
        None
    }

    /// Computes sticky offset `(dx, dy)` for `id` against its nearest scroll ancestor.
    pub fn compute_sticky_delta(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        if !generates_box(store, id) {
            return (0.0, 0.0);
        }
        self.sticky_delta_of_box(store, id)
    }

    pub(crate) fn sticky_delta_of_box(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        let Some(l) = store.try_row::<NveLayout>(id) else {
            return (0.0, 0.0);
        };
        // Position and insets through the cascade, in one visit.
        let (mut position, mut top, mut right, mut bottom, mut left) =
            (l.position(), l.inset_top(), l.inset_right(), l.inset_bottom(), l.inset_left());
        self.style_cascade().visit(store, id, |_, pv| {
            position = pv.get_prop(NveLayout::POSITION).unwrap_or(position);
            top = pv.get_prop(NveLayout::INSET_TOP).unwrap_or(top);
            right = pv.get_prop(NveLayout::INSET_RIGHT).unwrap_or(right);
            bottom = pv.get_prop(NveLayout::INSET_BOTTOM).unwrap_or(bottom);
            left = pv.get_prop(NveLayout::INSET_LEFT).unwrap_or(left);
        });
        if position != Position::Sticky {
            return (0.0, 0.0);
        }
        let Some(node_rect) = self.layout.layout_of(id) else {
            return (0.0, 0.0);
        };
        let Some(parent_id) = Self::box_parent(store, id) else {
            return (0.0, 0.0);
        };
        let Some(cb_rect) = self.layout.layout_of(parent_id) else {
            return (0.0, 0.0);
        };

        let mut scroller = parent_id;
        let mut cur = Some(parent_id);
        let mut scroll = (0.0f32, 0.0f32);
        let mut steps = 0usize;
        while let Some(anc) = cur {
            if steps > MAX_TREE_DEPTH {
                break;
            }
            steps += 1;
            let raw = anc;
            let has_offset = self.scroll.contains(raw);
            let is_scroll = store.has::<Scroll>(anc) || {
                let style = self.style_cascade().stacking_style(store, anc);
                let scrolls = |o: Option<Overflow>| {
                    matches!(o, Some(Overflow::Scroll | Overflow::Auto))
                };
                scrolls(style.overflow_x) || scrolls(style.overflow_y)
            };
            if has_offset || is_scroll {
                scroller = anc;
                scroll = self.compositor_scroll_offset(raw);
                break;
            }
            cur = Self::box_parent(store, anc);
        }

        let vp_rect = self.layout.layout_of(scroller).unwrap_or(LayoutRect {
            x: 0.0,
            y: 0.0,
            width: self.viewport.width,
            height: self.viewport.height,
        });
        let insets = nve_tables::layout_ext::PositionInsets {
            top: length_to_dim(top),
            right: length_to_dim(right),
            bottom: length_to_dim(bottom),
            left: length_to_dim(left),
        };
        compute_sticky_offset(
            (node_rect.x, node_rect.y, node_rect.width, node_rect.height),
            (cb_rect.x, cb_rect.y, cb_rect.width, cb_rect.height),
            (vp_rect.x, vp_rect.y, vp_rect.width, vp_rect.height),
            scroll,
            insets,
        )
    }

    /// Reads the `Transform2D` of `id` from `NodeStore`'s `Transform` table (including active
    /// `StateRules` overrides), if `id` generates a box.
    pub fn effective_transform(&self, store: &NodeStore, id: NodeId) -> Option<Transform2D> {
        if !generates_box(store, id) {
            return None;
        }
        let mut base = Self::transform_of_box(store, id);
        self.visit_effective_patches(store, id, |pv| {
            if let Some(tf) = transform_from_patch_view(pv) {
                base = (!tf.is_identity()).then_some(tf);
            }
        });
        base
    }

    fn transform_of_box(store: &NodeStore, id: NodeId) -> Option<Transform2D> {
        let t = store.try_row::<TransformTable>(id)?;
        let tf = Transform2D {
            translate_x: t.translate_x(),
            translate_y: t.translate_y(),
            scale_x: t.scale_x(),
            scale_y: t.scale_y(),
            rotate_deg: t.rotate_deg(),
            origin_x: t.origin_x(),
            origin_y: t.origin_y(),
        };
        (!tf.is_identity()).then_some(tf)
    }

    /// Returns `true` when `id` subscribes to any UI event via its `Interaction` table or is a `Link`.
    #[inline]
    pub fn is_event_target(store: &NodeStore, id: NodeId) -> bool {
        store
            .try_row::<Interaction>(id)
            .is_some_and(|i| !i.listeners().is_empty())
            || store.has::<Link>(id)
    }

    /// Directly hit-tests local coordinates `(local_x, local_y)` inside paragraph root `para_id`'s
    /// content box, returning the hit run's leaf `NodeId` (`None` on trailing whitespace / miss).
    pub fn hit_test_paragraph_leaf(
        &self,
        store: &NodeStore,
        para_id: NodeId,
        local_x: f32,
        local_y: f32,
    ) -> Option<NodeId> {
        let para = self.paragraphs()?.paragraph_view(store, para_id)?;
        let rect = self.layout.layout_of(para_id)?;
        let (cl, _, cr, _) = paragraph_content_insets(store, para_id, rect.width);
        let content_w = (rect.width - cl - cr).max(0.0);
        self.text_measurer()
            .hit_test_paragraph(&para, content_w, local_x, local_y)
    }

    /// Returns `true` when `id` is a scroll container (it owns a `Scroll` row, which also carries
    /// its `ScrollEvent` listeners).
    #[inline]
    pub fn is_scroll_container(store: &NodeStore, id: NodeId) -> bool {
        store.has::<Scroll>(id)
    }

    /// Hit-tests `(x, y)` in reverse CSS 2.1 Appendix E paint order for the deepest node
    /// subscribing to events.
    pub fn hit_test(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_where(store, x, y, |id| Self::is_event_target(store, id))
    }

    /// The deepest painted node at `(x, y)`, unfiltered: the press hit of [`super::top_layer_press`].
    pub fn hit_test_painted(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_where(store, x, y, |_| true)
    }

    /// Hit-tests `(x, y)` in reverse CSS 2.1 Appendix E paint order for the deepest scroll
    /// container (`Scroll` row).
    pub fn hit_test_scroll_container(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        self.hit_test_where(store, x, y, |id| Self::is_scroll_container(store, id))
    }

    /// The cache key of the stacking plan for `store`'s current commit, interaction state,
    /// overlays, and responsive (`@media` / `@container`) resolution.
    pub(crate) fn stacking_cache_key(&self, store: &NodeStore) -> super::StackingCacheKey {
        super::StackingCacheKey {
            store: store.instance_id(),
            commit_epoch: store.commit_epoch(),
            interaction_epoch: self.interaction_epoch,
            overlay_gen: self.overlays.generation(),
            responsive_epoch: self.layout.responsive_epoch(),
        }
    }

    /// Hit-tests `(x, y)` in reverse CSS 2.1 Appendix E paint order for the deepest node
    /// `accepts` admits (O(1) cached `StackingPlan`, 0 steady-state heap allocations).
    pub fn hit_test_where(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let key = self.stacking_cache_key(store);
        let mut plan = self.stacking_cache.take();
        if self.stacking_cache_has_tf_override.get()
            || self.stacking_cache_key.get() != key
            || plan.is_empty()
        {
            let style = SceneStackingStyleSource::new(self.style_cascade(), |_, base| base);
            plan.build(store, self.overlays.open_overlays(), &style);
            self.stacking_cache_key.set(key);
            self.stacking_cache_has_tf_override.set(false);
        }
        let result = self.hit_test_with_plan(store, &plan, x, y, |_, base| base, accepts);
        self.stacking_cache.set(plan);
        result
    }

    /// Hit-tests `(x, y)` using a caller-supplied pre-built [`StackingPlan`] (such as
    /// `SkiaBackend`'s retained `CompositorScene::stacking`), guaranteeing exact 1:1 paint/hit
    /// parity at O(1) zero rebuild cost and 0 heap allocations.
    pub fn hit_test_with_plan(
        &self,
        store: &NodeStore,
        plan: &StackingPlan,
        x: f32,
        y: f32,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        self.hit_test_with_plan_and_fg(store, plan, x, y, resolve_transform, |_| false, accepts)
    }

    /// Like [`Self::hit_test_with_plan`], also accepting a predicate reporting backend-specific
    /// Step 7 foreground content (such as registered plugin tables) painted above `NegSc` children.
    #[allow(clippy::too_many_arguments)]
    pub fn hit_test_with_plan_and_fg(
        &self,
        store: &NodeStore,
        plan: &StackingPlan,
        x: f32,
        y: f32,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        has_plugin_fg: impl Fn(NodeId) -> bool,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let walk = PlanHitWalk {
            scene: self,
            store,
            plan,
            resolve_transform,
            has_plugin_fg,
        };
        for tl in plan.top_layers.iter().rev() {
            if let Some(hit_box) = walk.walk_scope(tl.scope, (x, y)) {
                return bubble_dom_ancestors(store, hit_box, Some(tl.node_id), &accepts);
            }
            // A modal and a non-modal backdrop scrim both block pointers to everything painted
            // below them. Only a modal makes that content inert (`is_inert_under_modal`: focus,
            // scroll latching, a11y); a scrim'd popover is light-dismissed, never inert.
            if tl.is_modal || tl.backdrop.is_some() {
                return None;
            }
        }
        let root_scope = plan.root?;
        let hit_box = walk.walk_scope(root_scope, (x, y))?;
        bubble_dom_ancestors(store, hit_box, None, &accepts)
    }

    /// Hit-tests `(x, y)` allowing backends to supply an animated `Transform2D` override per node
    /// while reusing the cached zero-alloc [`StackingPlan`] and detecting live `identity <->
    /// non-identity` animated transform transitions even without a store commit.
    pub fn hit_test_where_with_transform(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let key = self.stacking_cache_key(store);
        let style = SceneStackingStyleSource::new(self.style_cascade(), &resolve_transform);
        let mut plan = self.stacking_cache.take();
        let needs_rebuild = self.stacking_cache_key.get() != key
            || plan.is_empty()
            || plan.has_transform_mismatch(store, &style);
        if needs_rebuild {
            plan.build(store, self.overlays.open_overlays(), &style);
            self.stacking_cache_key.set(key);
            self.stacking_cache_has_tf_override.set(true);
        }
        let result = self.hit_test_with_plan(store, &plan, x, y, resolve_transform, accepts);
        self.stacking_cache.set(plan);
        result
    }
}


struct PlanHitWalk<'a, L: StoreLayoutEngine, T, F> {
    scene: &'a LaidOutScene<L>,
    store: &'a NodeStore,
    plan: &'a StackingPlan,
    resolve_transform: T,
    has_plugin_fg: F,
}

impl<
    L: StoreLayoutEngine,
    T: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    F: Fn(NodeId) -> bool,
> PlanHitWalk<'_, L, T, F>
{
    #[inline]
    fn box_rect_and_delta(&self, id: NodeId, is_top_layer: bool, is_sticky: bool) -> Option<(LayoutRect, (f32, f32))> {
        let mut rect = self.scene.layout.layout_of(id)?;
        if is_top_layer && let Some(ro) = self.scene.overlays.get(id) {
            let delta = (ro.origin_x - rect.x, ro.origin_y - rect.y);
            rect.width = ro.width;
            rect.height = ro.height;
            return Some((rect, delta));
        }
        let delta = if is_sticky {
            self.scene.sticky_delta_of_box(self.store, id)
        } else {
            (0.0, 0.0)
        };
        Some((rect, delta))
    }

    /// Verifies every clip node on `(verified_clip -> target_clip]` against `point` and accumulates
    /// all sticky/top-layer/scroll offsets along the chain. Zero heap allocations up to depth 64.
    fn eval_clip_chain(
        &self,
        verified_clip: ClipScrollIdx,
        verified_offset: (f32, f32),
        target_clip: ClipScrollIdx,
        point: (f32, f32),
    ) -> Option<(f32, f32)> {
        if target_clip == verified_clip {
            return Some(verified_offset);
        }
        // Collect chain from `target_clip` back to `verified_clip` (or `NONE` if `target_clip`
        // does not descend from `verified_clip`).
        let mut stack_buf = [ClipScrollIdx::NONE; MAX_INLINE_CLIP_CHAIN];
        let mut len = 0usize;
        let mut overflow: Option<Vec<ClipScrollIdx>> = None;
        let mut cur = target_clip;
        let mut reached_verified = cur == verified_clip;
        while cur.is_some() && !reached_verified {
            if len < MAX_INLINE_CLIP_CHAIN {
                stack_buf[len] = cur;
                len += 1;
            } else {
                let v = overflow.get_or_insert_with(|| stack_buf.to_vec());
                v.push(cur);
            }
            cur = self.plan.clips[cur.index()].parent;
            if cur == verified_clip {
                reached_verified = true;
            }
        }

        let mut offset = if reached_verified {
            verified_offset
        } else {
            (0.0, 0.0)
        };

        let chain: &[ClipScrollIdx] = match overflow.as_deref() {
            Some(v) => v,
            None => &stack_buf[..len],
        };
        for &cs_idx in chain.iter().rev() {
            let cs = self.plan.clips[cs_idx.index()];
            let (rect, delta) =
                self.box_rect_and_delta(cs.owner, cs.is_top_layer(), cs.is_sticky())?;
            let wx = rect.x + offset.0 + delta.0;
            let wy = rect.y + offset.1 + delta.1;
            if cs.clips()
                && cs.owner != NodeId::ROOT
                && (rect.width <= 0.0
                    || rect.height <= 0.0
                    || point.0 < wx
                    || point.0 > wx + rect.width
                    || point.1 < wy
                    || point.1 > wy + rect.height)
            {
                return None;
            }
            let (sx, sy) = if cs.has_scroll() {
                self.scene.compositor_scroll_shift(self.store, cs.owner)
            } else {
                (0.0, 0.0)
            };
            offset = (offset.0 + delta.0 - sx, offset.1 + delta.1 - sy);
        }
        Some(offset)
    }

    #[inline]
    fn point_in_node_box(
        &self,
        id: NodeId,
        is_top_layer: bool,
        is_sticky: bool,
        point: (f32, f32),
        offset: (f32, f32),
    ) -> bool {
        let Some((rect, delta)) = self.box_rect_and_delta(id, is_top_layer, is_sticky) else {
            return false;
        };
        let wx = rect.x + offset.0 + delta.0;
        let wy = rect.y + offset.1 + delta.1;
        rect.width > 0.0
            && rect.height > 0.0
            && point.0 >= wx
            && point.0 <= wx + rect.width
            && point.1 >= wy
            && point.1 <= wy + rect.height
    }

    fn make_frame(
        &self,
        scope_idx: ScopeIdx,
        point: (f32, f32),
        verified_clip: ClipScrollIdx,
        verified_offset: (f32, f32),
        depth: u16,
    ) -> Option<HitFrame> {
        if depth as usize > MAX_TREE_DEPTH {
            return None;
        }
        let scope = *self.plan.scopes.get(scope_idx.index())?;
        let entry_clip = scope.min_descendant_clip;
        let entry_offset = self.eval_clip_chain(verified_clip, verified_offset, entry_clip, point)?;
        let (scope_point, own_offset) = if scope.has_transform {
            let (rect, delta) =
                self.box_rect_and_delta(scope.node_id, scope.is_top_layer(), scope.is_sticky())?;
            let wx = rect.x + entry_offset.0 + delta.0;
            let wy = rect.y + entry_offset.1 + delta.1;
            let eff_tf = (self.resolve_transform)(
                scope.node_id,
                self.scene.effective_transform(self.store, scope.node_id),
            );
            let mapped = match eff_tf {
                Some(tf) if !tf.is_identity() => tf.inverse_map_surface_point(
                    point.0, point.1, wx, wy, rect.width, rect.height,
                )?,
                _ => point,
            };
            (mapped, Some(entry_offset))
        } else {
            (point, (scope.clip_scroll == entry_clip).then_some(entry_offset))
        };
        let items_start = scope.items_start;
        let items_len = scope.items_len.get();
        let neg_end = scope.neg_end.min(items_len);
        let stop_at = if scope.kind == ScopeKind::RealStackingContext {
            items_start
        } else {
            items_start + neg_end
        };
        Some(HitFrame {
            scope_idx,
            cursor: items_start + items_len,
            stop_at,
            entry_clip,
            entry_offset,
            scope_point,
            own_offset,
            depth,
            checked_fg: false,
        })
    }

    /// Refines a box hit on an inline paragraph root carrying interactive runs to the exact hit
    /// inline run `NodeId` (returning `id` unchanged on trailing whitespace / miss so DOM bubbling
    /// never clamps onto an adjacent inline link).
    #[inline]
    fn resolve_paragraph_hit(
        &self,
        id: NodeId,
        is_top_layer: bool,
        is_sticky: bool,
        point: (f32, f32),
        offset: (f32, f32),
    ) -> NodeId {
        if !self.store.is_inline_context_root(id) {
            return id;
        }
        let Some(paras) = self.scene.paragraphs() else {
            return id;
        };
        let Some(para) = paras.paragraph_view(self.store, id) else {
            return id;
        };
        if (para.flags & NVE_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS) == 0 {
            return id;
        }
        let Some((rect, delta)) = self.box_rect_and_delta(id, is_top_layer, is_sticky) else {
            return id;
        };
        let wx = rect.x + offset.0 + delta.0;
        let wy = rect.y + offset.1 + delta.1;
        let (cl, ct, cr, _) = paragraph_content_insets(self.store, id, rect.width);
        let lx = point.0 - wx - cl;
        let ly = point.1 - wy - ct;
        let cw = (rect.width - cl - cr).max(0.0);
        self.scene
            .text_measurer()
            .hit_test_paragraph(&para, cw, lx, ly)
            .filter(|&run_id| !self.pointer_events_none(run_id))
            .unwrap_or(id)
    }

    /// Resolves CSS-inherited `Interaction::pointer_events`: skips `id` when `id` or its nearest
    /// ancestor with an explicit `pointer_events` sets `PointerEvents::None`.
    #[inline]
    fn pointer_events_none(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else {
                break;
            };
            if let Some(pe) = self
                .store
                .try_row::<Interaction>(nid)
                .and_then(|i| i.pointer_events())
            {
                return pe == PointerEvents::None;
            }
            cur = self.store.parent(nid).filter(|&p| p != nid);
        }
        false
    }

    fn point_in_step7_foreground(
        &self,
        scope: super::stacking::StackingScope,
        frame: &HitFrame,
    ) -> Option<(f32, f32)> {
        let id = scope.node_id;
        let has_full_fg = self.store.has::<TextInput>(id) || (self.has_plugin_fg)(id);
        let off = frame.own_offset.or_else(|| {
            self.eval_clip_chain(frame.entry_clip, frame.entry_offset, scope.clip_scroll, frame.scope_point)
        })?;
        let (rect, delta) = self.box_rect_and_delta(id, scope.is_top_layer(), scope.is_sticky())?;
        let wx = rect.x + off.0 + delta.0;
        let wy = rect.y + off.1 + delta.1;
        let pt = frame.scope_point;
        if rect.width <= 0.0 || rect.height <= 0.0 || pt.0 < wx || pt.0 > wx + rect.width || pt.1 < wy || pt.1 > wy + rect.height {
            return None;
        }
        if has_full_fg
            || point_in_text_foreground(self.store, &*self.scene.text_measurer, id, wx, wy, rect, pt)
        {
            return Some(off);
        }
        None
    }

    fn walk_scope(&self, start_scope: ScopeIdx, start_point: (f32, f32)) -> Option<NodeId> {
        let root_frame =
            self.make_frame(start_scope, start_point, ClipScrollIdx::NONE, (0.0, 0.0), 0)?;
        let mut stack = HitStack::new();
        stack.push(root_frame);
        while let Some(top) = stack.top_mut() {
            let scope = self.plan.scopes[top.scope_idx.index()];
            let neg_end = scope.neg_end.min(scope.items_len.get());
            if !top.checked_fg
                && scope.kind == ScopeKind::RealStackingContext
                && neg_end > 0
                && top.cursor == scope.items_start + neg_end
            {
                top.checked_fg = true;
                if !scope.hidden
                    && !self.pointer_events_none(scope.node_id)
                    && let Some(off) = self.point_in_step7_foreground(scope, top)
                {
                    return Some(self.resolve_paragraph_hit(
                        scope.node_id, scope.is_top_layer(), scope.is_sticky(), top.scope_point, off,
                    ));
                }
            }
            if top.cursor > top.stop_at {
                top.cursor -= 1;
                let item = self.plan.ordered_items[top.cursor as usize];
                let (pt, ec, eo, nd) =
                    (top.scope_point, top.entry_clip, top.entry_offset, top.depth.saturating_add(1));
                if item.child_scope.is_some() {
                    if let Some(cf) = self.make_frame(item.child_scope, pt, ec, eo, nd) {
                        stack.push(cf);
                    }
                } else if !item.hidden
                    && !self.pointer_events_none(item.node_id)
                    && let Some(offset) = self.eval_clip_chain(ec, eo, item.clip_scroll, pt)
                    && self.point_in_node_box(item.node_id, false, false, pt, offset)
                {
                    return Some(self.resolve_paragraph_hit(item.node_id, false, false, pt, offset));
                }
            } else if let Some(done) = stack.pop() {
                let scope = self.plan.scopes[done.scope_idx.index()];
                if !scope.hidden && !self.pointer_events_none(scope.node_id) {
                    let own_off = done.own_offset.or_else(|| {
                        self.eval_clip_chain(done.entry_clip, done.entry_offset, scope.clip_scroll, done.scope_point)
                    });
                    if let Some(off) = own_off
                        && self.point_in_node_box(
                            scope.node_id, scope.is_top_layer(), scope.is_sticky(), done.scope_point, off,
                        )
                    {
                        return Some(self.resolve_paragraph_hit(
                            scope.node_id, scope.is_top_layer(), scope.is_sticky(), done.scope_point, off,
                        ));
                    }
                }
            }
        }
        None
    }
}
