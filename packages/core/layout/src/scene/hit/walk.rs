//! The reverse CSS 2.1 Appendix E stacking walk of one hit test over a [`StackingPlan`]
//! ([`LaidOutScene::hit_test_with_plan`]): scopes front to back, containing-block clips and
//! scroll shifts, sticky clamping, inverse transforms, `pointer-events`, hidden scopes,
//! [`LeafHitTestHook`](crate::LeafHitTestHook) hooks, and paragraph runs. Zero allocations.

use nativeview_abi::NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS;
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Interaction, PointerEvents};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::LaidOutScene;
use super::helpers::{
    HitFrame, HitScratch, HitScratchGuard, HitStack, SpatialCandStack, point_in_text_foreground,
};
use super::overrides::{HitOverrides, clip_override_shape};
use super::super::stacking::{ClipScrollIdx, ScopeIdx, ScopeKind, StackingPlan, visible_point_band};

const MAX_INLINE_CLIP_CHAIN: usize = 64;

pub(crate) struct PlanHitWalk<'a, L: StoreLayoutEngine, O> {
    pub(crate) scene: &'a LaidOutScene<L>,
    pub(crate) store: &'a NodeStore,
    pub(crate) plan: &'a StackingPlan,
    pub(crate) ov: O,
}

impl<L: StoreLayoutEngine, O: HitOverrides> PlanHitWalk<'_, L, O> {
    /// `(rect, delta)` of box `id`: its (overridden) layout rect, plus the offset to where it
    /// paints — an open overlay's resolved box, a promoted node's top-layer box
    /// ([`LaidOutScene::promoted_box`]), or its sticky clamp.
    #[inline]
    fn box_rect_and_delta(&self, id: NodeId, is_top_layer: bool, is_sticky: bool) -> Option<(LayoutRect, (f32, f32))> {
        let mut rect = self.ov.resolve_rect(id, self.scene.layout.layout_of(id))?;
        if is_top_layer {
            let tl = match self.scene.overlays.get(id) {
                Some(ro) => LayoutRect { x: ro.origin_x, y: ro.origin_y, width: ro.width, height: ro.height },
                None => self.scene.promoted_box(self.store, id, self.ov.promoted_rect(id), |n, base| {
                    self.ov.resolve_rect(n, base)
                })?,
            };
            let delta = (tl.x - rect.x, tl.y - rect.y);
            rect.width = tl.width;
            rect.height = tl.height;
            return Some((rect, delta));
        }
        let delta = if is_sticky {
            self.scene.sticky_delta_of_box(self.store, id)
        } else {
            (0.0, 0.0)
        };
        Some((rect, delta))
    }

    /// Whether local `(lx, ly)` in `id`'s `w x h` box lies inside its live clip override, else
    /// its authored `clip-path` (`true` without either).
    #[inline]
    fn point_in_clip(&self, id: NodeId, lx: f32, ly: f32, w: f32, h: f32) -> bool {
        match clip_override_shape(&self.ov, id, w, h) {
            Some(shape) => shape.contains_point(lx, ly, w, h),
            None => self.scene.point_in_clip_path(self.store, id, lx, ly, w, h),
        }
    }

    /// Collects `(verified_clip -> target_clip]` into `stack_buf` (inline up to 64) or
    /// `clip_chain` overflow, returning `(reached_verified, len, use_overflow)`.
    #[inline]
    fn collect_clip_chain(
        &self,
        verified_clip: ClipScrollIdx,
        target_clip: ClipScrollIdx,
        stack_buf: &mut [ClipScrollIdx; MAX_INLINE_CLIP_CHAIN],
        clip_chain: &mut Vec<ClipScrollIdx>,
    ) -> (bool, usize, bool) {
        let mut len = 0usize;
        let mut use_overflow = false;
        let mut cur = target_clip;
        let mut reached_verified = cur == verified_clip;
        while cur.is_some() && !reached_verified {
            if len < MAX_INLINE_CLIP_CHAIN {
                stack_buf[len] = cur;
                len += 1;
            } else {
                if !use_overflow {
                    clip_chain.clear();
                    clip_chain.extend_from_slice(stack_buf);
                    use_overflow = true;
                }
                clip_chain.push(cur);
            }
            cur = self.plan.clips[cur.index()].parent;
            if cur == verified_clip {
                reached_verified = true;
            }
        }
        (reached_verified, len, use_overflow)
    }

    /// Verifies every clip node on `(verified_clip -> target_clip]` against `point` and accumulates
    /// all sticky/top-layer/scroll offsets along the chain. Zero steady-state heap allocations at
    /// any depth (inline up to 64, reusable `clip_chain` scratch beyond 64).
    fn eval_clip_chain(
        &self,
        verified_clip: ClipScrollIdx,
        verified_offset: (f32, f32),
        target_clip: ClipScrollIdx,
        point: (f32, f32),
        clip_chain: &mut Vec<ClipScrollIdx>,
    ) -> Option<(f32, f32)> {
        if target_clip == verified_clip {
            return Some(verified_offset);
        }
        let mut stack_buf = [ClipScrollIdx::NONE; MAX_INLINE_CLIP_CHAIN];
        let (reached_verified, len, use_overflow) =
            self.collect_clip_chain(verified_clip, target_clip, &mut stack_buf, clip_chain);
        let mut offset = if reached_verified { verified_offset } else { (0.0, 0.0) };
        let chain: &[ClipScrollIdx] = if use_overflow {
            clip_chain.as_slice()
        } else {
            &stack_buf[..len]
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
            if cs.has_clip_path()
                && !self.point_in_clip(
                    cs.owner,
                    point.0 - wx,
                    point.1 - wy,
                    rect.width,
                    rect.height,
                )
            {
                return None;
            }
            if cs.clips()
                && cs.has_border_shape()
                && !self.scene.point_in_border_shape(
                    self.store,
                    cs.owner,
                    point.0 - wx,
                    point.1 - wy,
                    rect.width,
                    rect.height,
                )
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

    /// Accumulates sticky/top-layer/scroll offsets along `(verified_clip -> target_clip]` without
    /// testing intermediate overflow clip boxes (used to anchor a stacking scope's own `clip-path`
    /// even when escaping positioned descendants lower `entry_clip` above `scope.clip_scroll`).
    fn eval_clip_offset_only(
        &self,
        verified_clip: ClipScrollIdx,
        verified_offset: (f32, f32),
        target_clip: ClipScrollIdx,
        clip_chain: &mut Vec<ClipScrollIdx>,
    ) -> Option<(f32, f32)> {
        if target_clip == verified_clip {
            return Some(verified_offset);
        }
        let mut stack_buf = [ClipScrollIdx::NONE; MAX_INLINE_CLIP_CHAIN];
        let (reached_verified, len, use_overflow) =
            self.collect_clip_chain(verified_clip, target_clip, &mut stack_buf, clip_chain);
        let mut offset = if reached_verified { verified_offset } else { (0.0, 0.0) };
        let chain: &[ClipScrollIdx] = if use_overflow {
            clip_chain.as_slice()
        } else {
            &stack_buf[..len]
        };
        for &cs_idx in chain.iter().rev() {
            let cs = self.plan.clips[cs_idx.index()];
            let (_, delta) =
                self.box_rect_and_delta(cs.owner, cs.is_top_layer(), cs.is_sticky())?;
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
            && self.point_in_clip(
                id,
                point.0 - wx,
                point.1 - wy,
                rect.width,
                rect.height,
            )
            && self.scene.point_in_border_shape(
                self.store,
                id,
                point.0 - wx,
                point.1 - wy,
                rect.width,
                rect.height,
            )
            && self.scene.leaf_hit_test(
                self.store,
                id,
                point.0 - wx,
                point.1 - wy,
                rect.width,
                rect.height,
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn make_frame(
        &self,
        scope_idx: ScopeIdx,
        point: (f32, f32),
        verified_clip: ClipScrollIdx,
        verified_offset: (f32, f32),
        depth: u16,
        clip_chain: &mut Vec<ClipScrollIdx>,
        spatial_cands: &mut SpatialCandStack<'_>,
    ) -> Option<HitFrame> {
        if depth as usize > MAX_TREE_DEPTH {
            return None;
        }
        let scope = *self.plan.scopes.get(scope_idx.index())?;
        let entry_clip = scope.min_descendant_clip;
        let entry_offset =
            self.eval_clip_chain(verified_clip, verified_offset, entry_clip, point, clip_chain)?;
        let (scope_point, own_offset) = if scope.has_transform {
            let (rect, delta) =
                self.box_rect_and_delta(scope.node_id, scope.is_top_layer(), scope.is_sticky())?;
            let wx = rect.x + entry_offset.0 + delta.0;
            let wy = rect.y + entry_offset.1 + delta.1;
            let eff_tf = self.ov.resolve_transform(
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
        // CSS Masking 1: a `clip-path` establishes a stacking context and clips the entire painted
        // scope — including `position: fixed`/`absolute` descendants that escape intermediate
        // overflow clips and `NodeId::ROOT` itself.
        let scope_cs = self.plan.scope_child_cs(scope_idx);
        if scope_cs.is_some()
            && self.plan.clips[scope_cs.index()].owner == scope.node_id
            && self.plan.clips[scope_cs.index()].has_clip_path()
        {
            let clip_off = own_offset.or_else(|| {
                self.eval_clip_offset_only(entry_clip, entry_offset, scope.clip_scroll, clip_chain)
            })?;
            let (rect, delta) =
                self.box_rect_and_delta(scope.node_id, scope.is_top_layer(), scope.is_sticky())?;
            let wx = rect.x + clip_off.0 + delta.0;
            let wy = rect.y + clip_off.1 + delta.1;
            if !self.point_in_clip(
                scope.node_id,
                scope_point.0 - wx,
                scope_point.1 - wy,
                rect.width,
                rect.height,
            ) {
                return None;
            }
        }
        let items_start = scope.items_start;
        let items_len = scope.items_len.get();
        let neg_end = scope.neg_end.min(items_len);
        let mut stop_at = if scope.kind == ScopeKind::RealStackingContext {
            items_start
        } else {
            items_start + neg_end
        };
        let mut cursor = items_start + items_len;
        let mut use_spatial = false;
        let mut spatial_start = 0u32;
        let mut spatial_cursor = 0u32;
        if !self.ov.has_rect_overrides() && items_len > 0 {
            if let Some(spatial) = self.plan.scope_spatial_grid(scope_idx) {
                let cand_start = spatial_cands.len() as u32;
                if let Some(child_off) = self.eval_clip_chain(
                    entry_clip,
                    entry_offset,
                    spatial.common_cs,
                    scope_point,
                    clip_chain,
                ) {
                    let local_x = scope_point.0 - child_off.0;
                    let local_y = scope_point.1 - child_off.1;
                    spatial.grid.for_each_at_point(local_x, local_y, |rel_idx| {
                        let abs_idx = items_start + rel_idx;
                        if abs_idx >= stop_at {
                            spatial_cands.push(abs_idx);
                        }
                    });
                    let cand_end = spatial_cands.len() as u32;
                    if cand_end - cand_start > 1 {
                        spatial_cands.as_mut_slice()[cand_start as usize..cand_end as usize]
                            .sort_unstable();
                    }
                    spatial_cursor = cand_end;
                } else {
                    spatial_cursor = cand_start;
                }
                spatial_start = cand_start;
                use_spatial = true;
            } else if neg_end == 0 {
                let band = self.plan.scope_band(scope_idx);
                if band.is_active() {
                    match self.eval_clip_chain(
                        entry_clip,
                        entry_offset,
                        band.child_cs,
                        scope_point,
                        clip_chain,
                    ) {
                        Some(child_off) => {
                            let span = &self.plan.ordered_items
                                [items_start as usize..(items_start + items_len) as usize];
                            let (lo, hi) =
                                visible_point_band(band, span, scope_point, child_off, |id| {
                                    self.scene.layout.layout_of(id)
                                });
                            stop_at = items_start + lo as u32;
                            cursor = items_start + hi as u32;
                        }
                        None => {
                            // Pointer lies outside this clipping scroll container: skip all clipped
                            // children in O(1) while still testing the container's own border box.
                            cursor = stop_at;
                        }
                    }
                }
            }
        }
        Some(HitFrame {
            scope_idx,
            cursor,
            stop_at,
            spatial_start,
            spatial_cursor,
            entry_clip,
            entry_offset,
            scope_point,
            own_offset,
            depth,
            checked_fg: false,
            use_spatial,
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
        if (para.flags & NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS) == 0 {
            return id;
        }
        let Some((rect, delta)) = self.box_rect_and_delta(id, is_top_layer, is_sticky) else {
            return id;
        };
        let wx = rect.x + offset.0 + delta.0;
        let wy = rect.y + offset.1 + delta.1;
        let (cl, ct, cr, _) = self.scene.paragraph_content_insets(self.store, id, rect.width);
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
        scope: super::super::stacking::StackingScope,
        frame: &HitFrame,
        clip_chain: &mut Vec<ClipScrollIdx>,
    ) -> Option<(f32, f32)> {
        let id = scope.node_id;
        let has_full_fg = self.scene.has_leaf_foreground(self.store, id)
            || self
                .store
                .try_row::<Interaction>(id)
                .is_some_and(|i| i.captures_text_keys());
        let off = frame.own_offset.or_else(|| {
            self.eval_clip_chain(
                frame.entry_clip,
                frame.entry_offset,
                scope.clip_scroll,
                frame.scope_point,
                clip_chain,
            )
        })?;
        let (rect, delta) = self.box_rect_and_delta(id, scope.is_top_layer(), scope.is_sticky())?;
        let wx = rect.x + off.0 + delta.0;
        let wy = rect.y + off.1 + delta.1;
        let pt = frame.scope_point;
        if rect.width <= 0.0
            || rect.height <= 0.0
            || pt.0 < wx
            || pt.0 > wx + rect.width
            || pt.1 < wy
            || pt.1 > wy + rect.height
            || !self.scene.point_in_border_shape(
                self.store,
                id,
                pt.0 - wx,
                pt.1 - wy,
                rect.width,
                rect.height,
            )
        {
            return None;
        }
        let cascade = self.scene.style_cascade();
        if (has_full_fg
            && self.scene.leaf_hit_test(
                self.store,
                id,
                pt.0 - wx,
                pt.1 - wy,
                rect.width,
                rect.height,
            ))
            || point_in_text_foreground(
                self.store,
                &*self.scene.text_measurer,
                self.scene.paragraphs(),
                &cascade,
                id,
                wx,
                wy,
                rect,
                pt,
            )
        {
            return Some(off);
        }
        None
    }

    pub(crate) fn walk_scope(&self, start_scope: ScopeIdx, start_point: (f32, f32)) -> Option<NodeId> {
        let mut scratch_guard = HitScratchGuard::take(&self.scene.hit_scratch);
        let HitScratch { hit_overflow, clip_chain, spatial_candidates, .. } =
            &mut scratch_guard.scratch;
        let mut spatial_cands = SpatialCandStack::new(spatial_candidates);
        let root_frame = self.make_frame(
            start_scope,
            start_point,
            ClipScrollIdx::NONE,
            (0.0, 0.0),
            0,
            clip_chain,
            &mut spatial_cands,
        )?;
        let mut stack = HitStack::new(hit_overflow);
        stack.push(root_frame);
        while let Some(top) = stack.top_mut() {
            let scope = self.plan.scopes[top.scope_idx.index()];
            let neg_end = scope.neg_end.min(scope.items_len.get());
            let at_fg_boundary = if top.use_spatial {
                top.spatial_cursor == top.spatial_start
                    || spatial_cands.as_slice()[(top.spatial_cursor - 1) as usize]
                        < scope.items_start + neg_end
            } else {
                top.cursor == scope.items_start + neg_end
            };
            if !top.checked_fg
                && scope.kind == ScopeKind::RealStackingContext
                && neg_end > 0
                && at_fg_boundary
            {
                top.checked_fg = true;
                if !scope.hidden
                    && !self.pointer_events_none(scope.node_id)
                    && let Some(off) = self.point_in_step7_foreground(scope, top, clip_chain)
                {
                    return Some(self.resolve_paragraph_hit(
                        scope.node_id, scope.is_top_layer(), scope.is_sticky(), top.scope_point, off,
                    ));
                }
            }
            let next_item_idx = if top.use_spatial {
                if top.spatial_cursor > top.spatial_start {
                    top.spatial_cursor -= 1;
                    Some(spatial_cands.as_slice()[top.spatial_cursor as usize])
                } else {
                    None
                }
            } else if top.cursor > top.stop_at {
                top.cursor -= 1;
                Some(top.cursor)
            } else {
                None
            };
            if let Some(item_idx) = next_item_idx {
                let item = self.plan.ordered_items[item_idx as usize];
                let (pt, ec, eo, nd) =
                    (top.scope_point, top.entry_clip, top.entry_offset, top.depth.saturating_add(1));
                if item.child_scope.is_some() {
                    if let Some(cf) = self.make_frame(
                        item.child_scope,
                        pt,
                        ec,
                        eo,
                        nd,
                        clip_chain,
                        &mut spatial_cands,
                    ) {
                        stack.push(cf);
                    }
                } else if !item.hidden
                    && !self.pointer_events_none(item.node_id)
                    && let Some(offset) = self.eval_clip_chain(ec, eo, item.clip_scroll, pt, clip_chain)
                    && self.point_in_node_box(item.node_id, false, false, pt, offset)
                {
                    return Some(self.resolve_paragraph_hit(item.node_id, false, false, pt, offset));
                }
            } else if let Some(done) = stack.pop() {
                if done.use_spatial {
                    spatial_cands.truncate(done.spatial_start as usize);
                }
                let scope = self.plan.scopes[done.scope_idx.index()];
                if !scope.hidden && !self.pointer_events_none(scope.node_id) {
                    let own_off = done.own_offset.or_else(|| {
                        self.eval_clip_chain(
                            done.entry_clip,
                            done.entry_offset,
                            scope.clip_scroll,
                            done.scope_point,
                            clip_chain,
                        )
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
