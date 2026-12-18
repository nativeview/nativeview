//! Shared zero-allocation hit-test geometry over [`LaidOutScene`] driven by [`StackingPlan`]:
//! CSS 2.1 Appendix E reverse stacking walk, top-layer [`Overlay`] modal/scrim hit-blocking,
//! containing-block overflow clipping & scroll shifts, sticky clamping, `Transform2D` inverse
//! mapping (with optional animated transform override), `display: contents` flattening, and
//! DOM ancestor bubbling.

use nativeview_engine::LayoutRect;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::layout_ext::compute_sticky_offset;
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{Interaction, Layout as NvLayout, Overlay, Position};
use nativeview_tables::transform::Transform2D;

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

mod chain;
pub(crate) mod helpers;
mod outset;
mod overrides;
mod walk;

pub use overrides::{
    EpochTransformOverrides, HitOverrideSourceId, HitOverrides, TransformOverrides,
};

pub(crate) use helpers::HitScratch;
use helpers::{HitScratchGuard, bubble_dom_ancestors};
use overrides::HitStackingOverrides;
pub(crate) use outset::{HIT_OUTSET_WORDS, scene_has_hit_outsets};
use outset::hit_pads_of;
use walk::PlanHitWalk;
use super::scroll::extent::intersects_clip;
use super::stacking::{
    BAND_CULL_MIN_ITEMS, ItemPaintPhase, SceneStackingStyleSource, StackingPlan,
    store_has_state_rules, store_stacking_epoch, visible_item_band,
};
use super::{LaidOutScene, StackingOverrideState};

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Nearest ancestor of `id` that generates a box (skips cascaded `display: contents` ancestors).
    fn box_parent(&self, store: &NodeStore, id: NodeId) -> Option<NodeId> {
        let cascade = self.style_cascade();
        let mut cur = store.parent(id);
        for _ in 0..MAX_TREE_DEPTH {
            let anc = cur?;
            if !cascade.is_display_contents(store, anc) {
                return Some(anc);
            }
            cur = store.parent(anc);
        }
        None
    }

    /// Computes sticky offset `(dx, dy)` for `id` against its nearest scroll ancestor.
    pub fn compute_sticky_delta(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        if self.style_cascade().is_display_contents(store, id) {
            return (0.0, 0.0);
        }
        self.sticky_delta_of_box(store, id)
    }

    pub(crate) fn sticky_delta_of_box(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        if !store.is_live(id) {
            return (0.0, 0.0);
        }
        let l = store.row::<NvLayout>(id);
        // Position and insets through the cascade, in one visit.
        let (mut position, mut top, mut right, mut bottom, mut left) =
            (l.position(), l.inset_top(), l.inset_right(), l.inset_bottom(), l.inset_left());
        self.style_cascade().visit(store, id, |_, pv| {
            position = pv.get_prop(NvLayout::POSITION).unwrap_or(position);
            top = pv.get_prop(NvLayout::INSET_TOP).unwrap_or(top);
            right = pv.get_prop(NvLayout::INSET_RIGHT).unwrap_or(right);
            bottom = pv.get_prop(NvLayout::INSET_BOTTOM).unwrap_or(bottom);
            left = pv.get_prop(NvLayout::INSET_LEFT).unwrap_or(left);
        });
        if position != Position::Sticky {
            return (0.0, 0.0);
        }
        let Some(node_rect) = self.layout.layout_of(id) else {
            return (0.0, 0.0);
        };
        let Some(parent_id) = self.box_parent(store, id) else {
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
            let is_scroll = self.is_scroll_container(store, anc);
            if has_offset || is_scroll {
                scroller = anc;
                scroll = self.compositor_scroll_offset(raw);
                break;
            }
            cur = self.box_parent(store, anc);
        }

        let vp_rect = self.layout.layout_of(scroller).unwrap_or(LayoutRect {
            x: 0.0,
            y: 0.0,
            width: self.viewport.width,
            height: self.viewport.height,
        });
        let (cq_w, cq_h) = self.layout.committed_cq_basis(id);
        let resolve = |len: Length, vp_axis: f32| {
            len.resolve_with_container(vp_axis, cq_w, cq_h).map_or(
                nativeview_abi::Dimension::Auto,
                nativeview_abi::Dimension::Points,
            )
        };
        let insets = nativeview_tables::layout_ext::PositionInsets {
            top: resolve(top, vp_rect.height),
            right: resolve(right, vp_rect.width),
            bottom: resolve(bottom, vp_rect.height),
            left: resolve(left, vp_rect.width),
        };
        compute_sticky_offset(
            (node_rect.x, node_rect.y, node_rect.width, node_rect.height),
            (cb_rect.x, cb_rect.y, cb_rect.width, cb_rect.height),
            (vp_rect.x, vp_rect.y, vp_rect.width, vp_rect.height),
            scroll,
            insets,
        )
    }

    /// Reads the `Transform2D` of `id` merged word-by-word across `base -> @media -> @container -> state`,
    /// if `id` generates a box.
    pub fn effective_transform(&self, store: &NodeStore, id: NodeId) -> Option<Transform2D> {
        self.style_cascade().effective_transform(store, id)
    }

    /// Whether any node of `store` has a base or rule-patched hit outset (O(1) steady state). A
    /// caller-supplied paint plan ([`Self::hit_test_with_plan`]) pads its bands for paint only, so
    /// with outsets it must hit-test on the scene's own plan instead.
    #[inline]
    pub fn has_hit_outsets(&self, store: &NodeStore) -> bool {
        scene_has_hit_outsets(self, store)
    }

    /// Returns `true` when `id` subscribes to any UI event via its `Interaction` table.
    #[inline]
    pub fn is_event_target(store: &NodeStore, id: NodeId) -> bool {
        store
            .try_row::<Interaction>(id)
            .is_some_and(|i| !i.listeners().is_empty())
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
        let (cl, _, cr, _) = self.paragraph_content_insets(store, para_id, rect.width);
        let content_w = (rect.width - cl - cr).max(0.0);
        self.text_measurer()
            .hit_test_paragraph(&para, content_w, local_x, local_y)
    }

    /// Returns `true` when `id` is a scroll container: either its `Scroll` row permits scrolling
    /// on at least one axis or its cascaded `Visual` overflow resolves to `Overflow::Auto` or
    /// `Overflow::Scroll` (matching [`Self::scroll_axes_allow`]).
    #[inline]
    pub fn is_scroll_container(&self, store: &NodeStore, id: NodeId) -> bool {
        let (ax, ay) = self.scroll_axes_allow(store, id);
        ax || ay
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
    /// container (`Scroll` row or cascaded `Overflow::{Auto, Scroll}`).
    pub fn hit_test_scroll_container(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        self.hit_test_where(store, x, y, |id| self.is_scroll_container(store, id))
    }

    /// The cache key of the stacking plan for `store`'s current commit, interaction state,
    /// overlays, and responsive (`@media` / `@container`) resolution.
    pub(crate) fn stacking_cache_key(&self, store: &NodeStore) -> super::StackingCacheKey {
        let has_state_rules = store_has_state_rules(store);
        super::StackingCacheKey {
            store: store.instance_id(),
            stacking_epoch: store_stacking_epoch(store, has_state_rules),
            interaction_epoch: if has_state_rules {
                self.interaction_epochs.stacking
            } else {
                0
            },
            overlay_gen: self.overlays.generation(),
            responsive_epoch: self.layout.responsive_epoch(),
        }
    }

    /// Runs `f` with a reference to this scene's cached zero-allocation [`StackingPlan`] (including
    /// precomputed viewport-banded scroll metadata), rebuilding it in-place only on cache miss.
    #[inline]
    pub(crate) fn with_stacking_plan<R>(
        &self,
        store: &NodeStore,
        f: impl FnOnce(&StackingPlan) -> R,
    ) -> R {
        let key = self.stacking_cache_key(store);
        let mut plan = self.stacking_cache.take();
        let rebuilt = self.stacking_cache_overrides.get() != StackingOverrideState::None
            || self.stacking_cache_key.get() != key
            || plan.is_empty();
        if rebuilt {
            let style = SceneStackingStyleSource::new(self.style_cascade(), |_, base| base);
            plan.build(store, self.overlays.open_overlays(), &[], &style);
            self.stacking_build_count.set(self.stacking_build_count.get() + 1);
            self.stacking_cache_key.set(key);
            self.stacking_cache_overrides.set(StackingOverrideState::None);
        }
        if rebuilt || self.stacking_bands_epoch.get() != self.layout_epoch {
            plan.build_scope_bands(
                BAND_CULL_MIN_ITEMS,
                |id| self.layout.layout_of(id),
                hit_pads_of(self, store),
            );
            self.stacking_bands_epoch.set(self.layout_epoch);
        }
        let result = f(&plan);
        self.stacking_cache.set(plan);
        result
    }

    /// Returns `true` iff at least one live, non-`display: none` descendant of `node` clips
    /// overflow (O(1) flat bitset query on the cached [`StackingPlan`]; returns `false` in O(1)
    /// for detached, hidden, or dead nodes).
    #[inline]
    pub fn has_clipping_descendant(&self, store: &NodeStore, node: NodeId) -> bool {
        if !store.is_live(node) || !store.is_connected(node) {
            return false;
        }
        self.with_stacking_plan(store, |plan| plan.has_clipping_descendant(node))
    }

    /// Returns `true` iff `node` itself or any live descendant in its subtree clips overflow
    /// (O(1) query; returns `false` for detached, hidden, or dead nodes).
    #[inline]
    pub fn subtree_clips(&self, store: &NodeStore, node: NodeId) -> bool {
        if !store.is_live(node) || !store.is_connected(node) {
            return false;
        }
        self.with_stacking_plan(store, |plan| plan.subtree_has_clip(node))
    }

    /// Visits every live clipping descendant under `root` in pre-order while skipping entire
    /// subtrees in **O(1)** whenever `!has_clipping_descendant(node)` (0 heap allocations up to
    /// depth 64; immediate O(1) no-op when `root` is detached or has no clipping descendants).
    pub fn for_each_clipping_descendant(
        &self,
        store: &NodeStore,
        root: NodeId,
        mut visit: impl FnMut(NodeId),
    ) -> usize {
        if !store.is_live(root) || !store.is_connected(root) {
            return 0;
        }
        self.with_stacking_plan(store, |plan| {
            if !plan.has_clipping_descendant(root) {
                return 0;
            }
            let mut visited = 0usize;
            let mut inline = [NodeId::NULL; 64];
            let mut len = 0usize;
            let mut scratch_guard = HitScratchGuard::take(&self.hit_scratch);
            let overflow = &mut scratch_guard.scratch.clip_descendants;
            overflow.clear();
            #[inline(always)]
            fn push_clip_child(
                inline: &mut [NodeId; 64],
                len: &mut usize,
                overflow: &mut Vec<NodeId>,
                store: &NodeStore,
                plan: &StackingPlan,
                cid: NodeId,
            ) {
                if !store.has::<Overlay>(cid) && plan.subtree_has_clip(cid) {
                    if *len < inline.len() && overflow.is_empty() {
                        inline[*len] = cid;
                        *len += 1;
                    } else {
                        overflow.push(cid);
                    }
                }
            }
            for &cid in store.children(root).iter().rev() {
                push_clip_child(&mut inline, &mut len, overflow, store, plan, cid);
            }
            while len > 0 || !overflow.is_empty() {
                let id = if let Some(ov) = overflow.pop() {
                    ov
                } else {
                    len -= 1;
                    inline[len]
                };
                if plan.node_clips(id) {
                    visit(id);
                    visited += 1;
                }
                if plan.has_clipping_descendant(id) {
                    for &cid in store.children(id).iter().rev() {
                        push_clip_child(&mut inline, &mut len, overflow, store, plan, cid);
                    }
                }
            }
            visited
        })
    }

    /// Visits direct stacking children of clipping scroll container `scroll_node` inside its
    /// visible viewport expanded by `buffer_px`, returning the number of visited items.
    ///
    /// Uses **O(log N)** binary search ([`visible_item_band`]) with **0 allocations** for
    /// monotonic vertical, LTR horizontal, and RTL horizontal scrollers, falling back cleanly to
    /// exact linear clip testing for non-monotonic or small containers.
    pub fn for_each_visible_scroll_item(
        &self,
        store: &NodeStore,
        scroll_node: NodeId,
        buffer_px: f32,
        mut visit: impl FnMut(NodeId),
    ) -> usize {
        if !store.is_live(scroll_node) || !store.is_connected(scroll_node) {
            return 0;
        }
        let Some(vp_rect) = self.layout.layout_of(scroll_node) else {
            return 0;
        };
        let (shift_x, shift_y) = self.compositor_scroll_shift(store, scroll_node);
        let child_offset = (-shift_x, -shift_y);
        let buf = if buffer_px.is_finite() && buffer_px > 0.0 {
            buffer_px
        } else {
            0.0
        };
        self.with_stacking_plan(store, |plan| {
            let Some(scope_idx) = plan.scope_for_node(scroll_node) else {
                return 0;
            };
            let items = plan.scope_items(scope_idx);
            if items.is_empty() {
                return 0;
            }
            let band = plan.scope_band(scope_idx);
            if band.is_active() {
                let (lo, hi) = visible_item_band(band, items, vp_rect, child_offset, buf, |id| {
                    self.layout.layout_of(id)
                });
                let mut count = 0usize;
                for it in &items[lo..hi] {
                    if it.paint_phase == ItemPaintPhase::FgOnly {
                        continue;
                    }
                    visit(it.node_id);
                    count += 1;
                }
                return count;
            }
            let own_cs = plan.scope_child_cs(scope_idx);
            let mut count = 0usize;
            for it in items {
                if it.paint_phase == ItemPaintPhase::FgOnly {
                    continue;
                }
                let Some(r) = self.layout.layout_of(it.node_id) else {
                    continue;
                };
                let (is_sticky, has_tf, has_escaping_desc) = if it.child_scope.is_some() {
                    let cs = plan.scopes[it.child_scope.index()];
                    (
                        cs.is_sticky(),
                        cs.has_transform,
                        !plan.is_clip_descendant(cs.min_descendant_clip, own_cs),
                    )
                } else {
                    (false, false, false)
                };
                let scrolled = plan.is_clip_descendant(it.clip_scroll, own_cs);
                let off = if scrolled { child_offset } else { (0.0, 0.0) };
                let (stx, sty) = if is_sticky {
                    self.sticky_delta_of_box(store, it.node_id)
                } else {
                    (0.0, 0.0)
                };
                let shifted = LayoutRect {
                    x: r.x + off.0 + stx,
                    y: r.y + off.1 + sty,
                    width: r.width,
                    height: r.height,
                };
                if has_tf || has_escaping_desc || intersects_clip(vp_rect, shifted, buf) {
                    visit(it.node_id);
                    count += 1;
                }
            }
            count
        })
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
        self.with_stacking_plan(store, |plan| {
            self.hit_test_with_plan(store, plan, x, y, |_, base| base, accepts)
        })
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
        self.hit_test_with_plan_and_overrides(store, plan, x, y, TransformOverrides(resolve_transform), accepts)
    }

    /// Like [`Self::hit_test_with_plan`], also applying live publish-time / animated overrides
    /// `ov` ([`HitOverrides`]): rects, promoted top-layer boxes, and clip overrides. Hits inside
    /// a promoted scope bubble on to its document ancestors (it never left the DOM).
    pub fn hit_test_with_plan_and_overrides(
        &self,
        store: &NodeStore,
        plan: &StackingPlan,
        x: f32,
        y: f32,
        ov: impl HitOverrides,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let walk = PlanHitWalk { scene: self, store, plan, ov, outsets: scene_has_hit_outsets(self, store) };
        for tl in plan.top_layers.iter().rev() {
            if let Some(hit_box) = walk.walk_scope(tl.scope, (x, y)) {
                let stop_at = (!tl.is_promoted).then_some(tl.node_id);
                return bubble_dom_ancestors(store, hit_box, stop_at, &accepts);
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
        self.hit_test_where_with_overrides(store, x, y, TransformOverrides(resolve_transform), accepts)
    }

    /// Like [`Self::hit_test_where_with_transform`], resolving every live override channel of
    /// `ov` ([`HitOverrides`]), its promoted nodes included, on the cached plan (rebuilt only when
    /// a transform, clip override, or promotion flips; zero allocations once warm).
    pub fn hit_test_where_with_overrides(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
        ov: impl HitOverrides,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let key = self.stacking_cache_key(store);
        // Normalize guaranteed-empty `(HitOverrideSourceId::EMPTY, 0)` (e.g. `NoFrameHooks`) to
        // `StackingOverrideState::None` so mixing `hit_test` and `hit_test_where_with_overrides`
        // never triggers an O(N) mismatch scan or redundant rebuild.
        let ov_state = match ov.overrides_epoch() {
            Some((src, ep)) if src == HitOverrideSourceId::EMPTY && ep == 0 => {
                StackingOverrideState::None
            }
            Some((src, ep)) => StackingOverrideState::Epoch(src, ep),
            None => StackingOverrideState::Unkeyed,
        };
        let mut plan = self.stacking_cache.take();
        let key_changed = self.stacking_cache_key.get() != key || plan.is_empty();
        let override_epoch_hit = !key_changed
            && ov_state != StackingOverrideState::Unkeyed
            && self.stacking_cache_overrides.get() == ov_state;
        let needs_rebuild = if override_epoch_hit {
            false
        } else {
            let style =
                SceneStackingStyleSource::new(self.style_cascade(), HitStackingOverrides(&ov));
            let rebuild = key_changed || plan.has_override_mismatch(store, &style, ov.promoted());
            if rebuild {
                plan.build(store, self.overlays.open_overlays(), ov.promoted(), &style);
                self.stacking_build_count.set(self.stacking_build_count.get() + 1);
                self.stacking_cache_key.set(key);
            }
            self.stacking_cache_overrides.set(ov_state);
            rebuild
        };
        if needs_rebuild || self.stacking_bands_epoch.get() != self.layout_epoch {
            plan.build_scope_bands(
                BAND_CULL_MIN_ITEMS,
                |id| self.layout.layout_of(id),
                hit_pads_of(self, store),
            );
            self.stacking_bands_epoch.set(self.layout_epoch);
        }
        let result = self.hit_test_with_plan_and_overrides(store, &plan, x, y, &ov, accepts);
        self.stacking_cache.set(plan);
        result
    }
}
