//! The reverse CSS 2.1 Appendix E stacking walk of one hit test over a [`StackingPlan`]
//! ([`LaidOutScene::hit_test_with_plan`]): scopes front to back, containing-block clips and
//! scroll shifts, sticky clamping, inverse transforms, `pointer-events`, hidden scopes,
//! [`LeafHitTestHook`](crate::LeafHitTestHook) hooks, paragraph runs, and hit outsets
//! ([`super::outset`]). Zero allocations.

use nativeview_abi::NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS;
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{BackfaceVisibility, Interaction, PointerEvents, TransformStyle};
use nativeview_tables::transform::Mat4;

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::LaidOutScene;
use super::helpers::{
    HitFrame, HitScratch, HitScratchGuard, HitStack, SpatialCandStack, point_in_text_foreground,
};
use super::outset::OutsetCandidates;
use super::overrides::{HitOverrides, clip_override_shape};
use super::super::stacking::{ClipScrollIdx, ScopeIdx, ScopeKind, StackingPlan, visible_point_band};

pub(crate) struct PlanHitWalk<'a, L: StoreLayoutEngine, O> {
    pub(crate) scene: &'a LaidOutScene<L>,
    pub(crate) store: &'a NodeStore,
    pub(crate) plan: &'a StackingPlan,
    pub(crate) ov: O,
    /// Whether the store has any [`HitOutset`](nativeview_tables::tables::HitOutset) to test.
    pub(crate) outsets: bool,
}

impl<L: StoreLayoutEngine, O: HitOverrides> PlanHitWalk<'_, L, O> {
    /// `(rect, delta)` of box `id`: its (overridden) layout rect, plus the offset to where it
    /// paints — an open overlay's resolved box, a promoted node's top-layer box
    /// ([`LaidOutScene::promoted_box`]), or its sticky clamp.
    #[inline]
    pub(super) fn box_rect_and_delta(&self, id: NodeId, is_top_layer: bool, is_sticky: bool) -> Option<(LayoutRect, (f32, f32))> {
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
    pub(super) fn point_in_clip(&self, id: NodeId, lx: f32, ly: f32, w: f32, h: f32) -> bool {
        match clip_override_shape(&self.ov, id, w, h) {
            Some(shape) => nativeview_engine::shape::box_shape_contains_point(&shape, lx, ly, w, h),
            None => self.scene.point_in_clip_path(self.store, id, lx, ly, w, h),
        }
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
            && self.scene.point_in_mask_image(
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

    #[inline]
    fn is_inert_or_until_found(&self, id: NodeId) -> bool {
        nativeview_engine::is_subtree_inert(self.store, id)
            || nativeview_engine::is_subtree_until_found(self.store, id)
    }

    #[allow(clippy::too_many_arguments)]
    fn make_frame(
        &self,
        scope_idx: ScopeIdx,
        point: (f32, f32),
        screen_point: (f32, f32),
        parent_child_mat: Mat4,
        parent_has_3d: bool,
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
        if self.is_inert_or_until_found(scope.node_id) {
            return None;
        }
        let entry_clip = scope.min_descendant_clip;
        let entry_offset =
            self.eval_clip_chain(verified_clip, verified_offset, entry_clip, point, clip_chain)?;
        let eff_tf = if scope.has_transform {
            self.ov.resolve_transform(
                scope.node_id,
                self.scene.effective_transform(self.store, scope.node_id),
            )
        } else {
            None
        };
        let is_3d = parent_has_3d || eff_tf.is_some_and(|t| t.has_3d());
        let (scope_point, own_offset, child_mat, own_hidden_backface) = if is_3d {
            let (rect, delta) =
                self.box_rect_and_delta(scope.node_id, scope.is_top_layer(), scope.is_sticky())?;
            let wx = rect.x + entry_offset.0 + delta.0;
            let wy = rect.y + entry_offset.1 + delta.1;
            let local_mat = match eff_tf {
                Some(tf) if tf.has_transform_ops() => {
                    tf.to_surface_matrix_3d(wx, wy, rect.width, rect.height)
                }
                _ => Mat4::IDENTITY,
            };
            let own_mat = if parent_has_3d {
                parent_child_mat.mul(&local_mat)
            } else {
                local_mat
            };
            let preserve_3d = eff_tf
                .is_some_and(|t| t.transform_style == TransformStyle::Preserve3d);
            let hide_backface = eff_tf
                .is_some_and(|t| t.backface_visibility == BackfaceVisibility::Hidden);
            let cx = wx + rect.width * 0.5;
            let cy = wy + rect.height * 0.5;
            let mut own_culled = hide_backface && own_mat.is_backface(cx, cy);
            if own_culled && !preserve_3d {
                // Flattened element (default `transform-style: flat`) facing away from the viewer
                // with `backface-visibility: hidden`: cull the box and its entire subtree.
                return None;
            }
            let mapped = match own_mat.unproject_point_2d(screen_point.0, screen_point.1) {
                Some(pt) => pt,
                None if preserve_3d => {
                    // Edge-on `preserve-3d` container cannot hit its own plane, but perpendicular
                    // 3D children may still face the viewer.
                    own_culled = true;
                    point
                }
                None => return None,
            };
            let next_child_mat = if let Some(p_mat) =
                eff_tf.and_then(|tf| tf.to_child_perspective_matrix(wx, wy, rect.width, rect.height))
            {
                own_mat.mul(&p_mat)
            } else if preserve_3d {
                own_mat
            } else {
                own_mat.flatten_z()
            };
            (mapped, Some(entry_offset), next_child_mat, own_culled)
        } else if scope.has_transform {
            let (rect, delta) =
                self.box_rect_and_delta(scope.node_id, scope.is_top_layer(), scope.is_sticky())?;
            let wx = rect.x + entry_offset.0 + delta.0;
            let wy = rect.y + entry_offset.1 + delta.1;
            let mapped = match eff_tf {
                Some(tf) if !tf.is_identity() => tf.inverse_map_surface_point(
                    point.0, point.1, wx, wy, rect.width, rect.height,
                )?,
                _ => point,
            };
            (mapped, Some(entry_offset), Mat4::IDENTITY, false)
        } else {
            (
                point,
                (scope.clip_scroll == entry_clip).then_some(entry_offset),
                Mat4::IDENTITY,
                false,
            )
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
        if nativeview_tables::usage::mask_image_used()
            && scope.kind == ScopeKind::RealStackingContext
            && let Some(mask_rid) = self.scene.effective_mask_image_res(self.store, scope.node_id)
        {
            let clip_off = own_offset.or_else(|| {
                self.eval_clip_offset_only(entry_clip, entry_offset, scope.clip_scroll, clip_chain)
            })?;
            let (rect, delta) =
                self.box_rect_and_delta(scope.node_id, scope.is_top_layer(), scope.is_sticky())?;
            let wx = rect.x + clip_off.0 + delta.0;
            let wy = rect.y + clip_off.1 + delta.1;
            if !self.scene.point_in_mask_image_res(
                self.store,
                mask_rid,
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
            child_mat,
            depth,
            checked_fg: false,
            use_spatial,
            has_3d: is_3d,
            own_hidden_backface,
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
        let mut explicit = false;
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else { break };
            if self.ov.is_inert(nid) { return true; }
            if !explicit && let Some(pe) = self.store.try_row::<Interaction>(nid).and_then(|i| i.pointer_events()) {
                if pe == PointerEvents::None { return true; }
                explicit = true;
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
            || !self.scene.point_in_mask_image(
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
                self.scene.paragraph_content_insets(self.store, id, rect.width),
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
            start_point,
            Mat4::IDENTITY,
            false,
            ClipScrollIdx::NONE,
            (0.0, 0.0),
            0,
            clip_chain,
            &mut spatial_cands,
        )?;
        let mut stack = HitStack::new(hit_overflow);
        stack.push(root_frame);
        let mut outsets = OutsetCandidates::new();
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
                    && !top.own_hidden_backface
                    && !self.is_inert_or_until_found(scope.node_id)
                    && !self.pointer_events_none(scope.node_id)
                    && let Some(off) = self.point_in_step7_foreground(scope, top, clip_chain)
                {
                    let run = self.resolve_paragraph_hit(
                        scope.node_id, scope.is_top_layer(), scope.is_sticky(), top.scope_point, off,
                    );
                    return Some(outsets.resolve(self.store, scope.node_id, run));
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
                let (pt, cm, h3d, ec, eo, nd) = (
                    top.scope_point,
                    top.child_mat,
                    top.has_3d,
                    top.entry_clip,
                    top.entry_offset,
                    top.depth.saturating_add(1),
                );
                if item.child_scope.is_some() {
                    if let Some(cf) = self.make_frame(
                        item.child_scope,
                        pt,
                        start_point,
                        cm,
                        h3d,
                        ec,
                        eo,
                        nd,
                        clip_chain,
                        &mut spatial_cands,
                    ) {
                        stack.push(cf);
                    }
                } else if !item.hidden
                    && !self.is_inert_or_until_found(item.node_id)
                    && !self.pointer_events_none(item.node_id)
                    && let Some(offset) = self.eval_clip_chain(ec, eo, item.clip_scroll, pt, clip_chain)
                {
                    if self.point_in_node_box(item.node_id, false, false, pt, offset) {
                        let run = self.resolve_paragraph_hit(item.node_id, false, false, pt, offset);
                        return Some(outsets.resolve(self.store, item.node_id, run));
                    }
                    self.note_outset(&mut outsets, item.node_id, false, false, pt, offset);
                }
            } else if let Some(done) = stack.pop() {
                if done.use_spatial {
                    spatial_cands.truncate(done.spatial_start as usize);
                }
                let scope = self.plan.scopes[done.scope_idx.index()];
                if !scope.hidden
                    && !done.own_hidden_backface
                    && !self.is_inert_or_until_found(scope.node_id)
                    && !self.pointer_events_none(scope.node_id)
                {
                    let own_off = done.own_offset.or_else(|| {
                        self.eval_clip_chain(
                            done.entry_clip,
                            done.entry_offset,
                            scope.clip_scroll,
                            done.scope_point,
                            clip_chain,
                        )
                    });
                    if let Some(off) = own_off {
                        let (tl, sticky, pt) = (scope.is_top_layer(), scope.is_sticky(), done.scope_point);
                        if self.point_in_node_box(scope.node_id, tl, sticky, pt, off) {
                            let run = self.resolve_paragraph_hit(scope.node_id, tl, sticky, pt, off);
                            return Some(outsets.resolve(self.store, scope.node_id, run));
                        }
                        self.note_outset(&mut outsets, scope.node_id, tl, sticky, pt, off);
                    }
                }
            }
        }
        outsets.first()
    }
}
