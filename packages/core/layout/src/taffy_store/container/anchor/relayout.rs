//! Localized anchored-subtree relayout, overlay `size_match` relayout, and `@container
//! anchored(fallback: ...)` propagation & cleanup for [`TaffyStoreLayout`].

use std::cell::RefCell;

use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AnchorSizeMatch, CalcEvalEnv, CalcTable, CalcTableView, Layout as NvLayout, Overlay,
    ResolvedAnchorFallback, Responsive,
};
use taffy::geometry::Size as TaffySize;
use taffy::style::AvailableSpace;
use taffy::tree::{LayoutInput, RequestedAxis, RunMode, SizingMode};

use crate::anchor::subtree_has_anchored_fallback_rules;
use super::super::scope::{
    ActiveContainer, ContainerScope, enclosing_anchor_fallback, scope_with_anchors,
};
use super::super::super::TaffyStoreLayout;
use super::super::super::view::LayoutView;

#[inline]
fn resolve_constraint(
    len: Length,
    ref_size: f32,
    cq: (f32, f32),
    env: &CalcEvalEnv,
    calc_table: Option<CalcTableView<'_>>,
) -> Option<f32> {
    if len.is_auto() || len.is_intrinsic_keyword() {
        return None;
    }
    let resolved = if let Some(slot) = len.calc_slot() {
        calc_table.and_then(|t| t.get(slot)).map(|e| e.eval(ref_size, env))
    } else if let Some(v) = len.resolve_viewport(env.vw, env.vh, env.dvh, env.svh, env.lvh) {
        Some(v)
    } else {
        len.resolve_with_container(ref_size, cq.0, cq.1)
    };
    resolved.filter(|v| v.is_finite() && *v >= 0.0)
}

#[inline]
fn clamp_axis(val: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    let mut v = if val.is_finite() { val.max(0.0) } else { 0.0 };
    if let Some(mx) = max {
        v = v.min(mx);
    }
    if let Some(mn) = min {
        v = v.max(mn);
    }
    v
}

/// Borrowed scratch state for queuing nested anchored descendants for re-resolution.
pub(super) struct NestedAnchorQueue<'a> {
    pub(super) done_mark: u32,
    pub(super) resolved_marks: &'a mut [u32],
    pub(super) stack: &'a mut Vec<NodeId>,
    pub(super) re_resolve: &'a mut Vec<NodeId>,
}

impl TaffyStoreLayout {
    /// Clamps `size_match` axes against `id`'s resolved `min_*` / `max_*` constraints.
    pub(super) fn clamp_matched_size(
        &self,
        store: &NodeStore,
        id: NodeId,
        size_match: AnchorSizeMatch,
        raw_w: Option<f32>,
        raw_h: Option<f32>,
        viewport: Viewport,
    ) -> (Option<f32>, Option<f32>) {
        let env = self.resolved_container_env(id);
        let cq = (
            env.inline_pt.unwrap_or(viewport.width),
            env.size_pt.map_or(viewport.height, |(_, h)| h),
        );
        let layout = store.try_row::<NvLayout>(id);
        let calc_table = layout
            .as_ref()
            .and_then(|l| store.resource::<CalcTable>(l.calc_exprs()));
        let m = &self.media_env;
        let clean = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let vh = clean(viewport.height);
        let calc_env = CalcEvalEnv {
            vw: clean(viewport.width),
            vh,
            dvh: if m.dvh_px.is_finite() && m.dvh_px > 0.0 { m.dvh_px } else { vh },
            svh: if m.svh_px.is_finite() && m.svh_px > 0.0 { m.svh_px } else { vh },
            lvh: if m.lvh_px.is_finite() && m.lvh_px > 0.0 { m.lvh_px } else { vh },
            cq_w: clean(cq.0),
            cq_h: clean(cq.1),
            safe_top: clean(m.safe_top_px),
            safe_right: clean(m.safe_right_px),
            safe_bottom: clean(m.safe_bottom_px),
            safe_left: clean(m.safe_left_px),
            kb_bottom: clean(m.kb_bottom_px),
        };
        let kw = if size_match.matches_width() {
            raw_w.map(|w| {
                let (mn, mx) = layout.as_ref().map_or((None, None), |l| {
                    (
                        resolve_constraint(l.min_width(), viewport.width, cq, &calc_env, calc_table),
                        resolve_constraint(l.max_width(), viewport.width, cq, &calc_env, calc_table),
                    )
                });
                clamp_axis(w, mn, mx)
            })
        } else {
            None
        };
        let kh = if size_match.matches_height() {
            raw_h.map(|h| {
                let (mn, mx) = layout.as_ref().map_or((None, None), |l| {
                    (
                        resolve_constraint(l.min_height(), viewport.height, cq, &calc_env, calc_table),
                        resolve_constraint(l.max_height(), viewport.height, cq, &calc_env, calc_table),
                    )
                });
                clamp_axis(h, mn, mx)
            })
        } else {
            None
        };
        (kw, kh)
    }

    /// Re-lays out a hoisted overlay subtree `id` with matched anchor dimensions
    /// `known_size = (known_w, known_h)` (clamped by `id`'s `min_*`/`max_*`), updating `id` and
    /// all its children's committed rects.
    pub(crate) fn relayout_overlay_with_size(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        id: NodeId,
        known_size: (Option<f32>, Option<f32>),
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> Option<(f32, f32)> {
        if !store.is_live(id) || !self.has_valid_rect(id) {
            return None;
        }
        let (known_w, known_h) = known_size;
        let size_match = match (known_w.is_some(), known_h.is_some()) {
            (true, true) => AnchorSizeMatch::Both,
            (true, false) => AnchorSizeMatch::Width,
            (false, true) => AnchorSizeMatch::Height,
            (false, false) => return None,
        };
        let clamped =
            self.clamp_matched_size(store, id, size_match, known_w, known_h, viewport);
        let cur = self.rects[id.index()];
        let (out_w, out_h) = self.compute_anchored_subtree_layout(
            store,
            root,
            id,
            clamped,
            viewport,
            interaction,
        );
        self.commit_anchored_subtree_round(
            store,
            root,
            id,
            LayoutRect {
                x: cur.x,
                y: cur.y,
                width: out_w,
                height: out_h,
            },
            interaction,
        );
        Some((out_w, out_h))
    }

    /// Syncs top-layer overlay [`ResolvedAnchorFallback`] values from `LaidOutScene::overlays`
    /// into this layout engine so descendants with `@container anchored(fallback: ...)` see them
    /// immediately through `StyleCascade`. Returns `true` when a layout-affecting fallback rule
    /// changed and requires a localized layout pass.
    pub(crate) fn sync_overlay_anchor_fallbacks(
        &mut self,
        store: &NodeStore,
        overlays: &[(NodeId, ResolvedAnchorFallback)],
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        if overlays.is_empty() && self.overlay_anchor_fallbacks.is_empty() {
            return false;
        }
        let mut any_changed = false;
        let mut needs_relayout = false;
        let mut stack = core::mem::take(&mut self.anchor_index.dfs_stack);

        // Clear fallbacks for overlays that closed or became unanchored, restoring enclosing scope.
        let prev_len = self.overlay_anchor_fallbacks.len();
        for i in 0..prev_len {
            let old_id = self.overlay_anchor_fallbacks[i].0;
            if !overlays.iter().any(|&(nid, _)| nid == old_id) {
                let (changed, relayout) =
                    self.clear_anchored_node_fallback(store, old_id, &mut stack);
                any_changed |= changed;
                needs_relayout |= relayout;
            }
        }

        if !overlays.is_empty() {
            let cap = store.capacity();
            self.anchor_fallbacks.ensure_len(cap);
            self.resolved_container_scope.ensure_len(cap);
        }

        for &(node, fb) in overlays {
            let prev = self.anchor_fallbacks.get(node);
            if prev == Some(fb) {
                continue;
            }
            self.anchor_fallbacks.set(node, fb);
            self.has_anchor_fallbacks = true;
            let fb_rules = subtree_has_anchored_fallback_rules(store, node, &mut stack);
            if fb_rules.any() {
                self.propagate_anchored_fallback_to_subtree(store, node, Some(fb), &mut stack);
                any_changed = true;
                if fb_rules.has_layout_rules {
                    self.invalidate_subtree_caches(store, node, &mut stack);
                    self.mark_dirty(store, node);
                    needs_relayout = true;
                }
            }
        }

        self.overlay_anchor_fallbacks.clear();
        self.overlay_anchor_fallbacks.extend_from_slice(overlays);
        self.has_anchor_fallbacks =
            !self.active_in_tree_anchors.is_empty() || !self.overlay_anchor_fallbacks.is_empty();
        self.anchor_index.dfs_stack = stack;

        if any_changed {
            self.responsive_epoch = self.responsive_epoch.wrapping_add(1).max(1);
            if self.responsive_node_count > 0 {
                self.sync_committed_responsive_paragraphs(store, interaction);
            }
        }
        needs_relayout
    }

    /// Clears `id`'s `anchor_fallbacks` slot and restores the enclosing ancestor fallback (or
    /// `None`) across `id`'s descendants. Returns `(any_rule_affected, layout_rule_affected)`.
    pub(super) fn clear_anchored_node_fallback(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        stack: &mut Vec<NodeId>,
    ) -> (bool, bool) {
        if self.anchor_fallbacks.get(id).is_none() {
            self.anchor_fallbacks.clear_slot(id.index());
            return (false, false);
        }
        self.anchor_fallbacks.clear_slot(id.index());
        if !store.is_live(id) {
            return (true, false);
        }
        let enclosing_fb = enclosing_anchor_fallback(store, &self.anchor_fallbacks, id);
        let fb_rules = subtree_has_anchored_fallback_rules(store, id, stack);
        self.propagate_anchored_fallback_to_subtree(store, id, enclosing_fb, stack);
        if fb_rules.has_layout_rules {
            self.invalidate_subtree_caches(store, id, stack);
            self.mark_dirty(store, id);
        }
        (fb_rules.any(), fb_rules.has_layout_rules)
    }

    pub(super) fn invalidate_subtree_caches(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        stack: &mut Vec<NodeId>,
    ) {
        stack.clear();
        stack.push(root);
        while let Some(nid) = stack.pop() {
            let idx = nid.index();
            if idx < self.caches.len() {
                self.caches[idx].clear();
            }
            if store.is_live(nid) && !store.is_inline_context_root(nid) {
                stack.extend_from_slice(store.children(nid));
            }
        }
    }

    pub(super) fn queue_nested_anchored_descendants(
        &self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
        queue: &mut NestedAnchorQueue<'_>,
    ) {
        queue.stack.clear();
        queue.stack.extend_from_slice(store.children(root));
        while let Some(nid) = queue.stack.pop() {
            if !store.is_live(nid) || store.is_inline(nid) || self.top_layer.is_hoisted(nid) {
                continue;
            }
            if self.is_eligible_in_tree_anchor(store, nid, interaction) {
                let cidx = nid.index();
                if cidx < queue.resolved_marks.len() && queue.resolved_marks[cidx] == queue.done_mark {
                    queue.resolved_marks[cidx] = 0;
                    queue.re_resolve.push(nid);
                }
            }
            if !store.is_inline_context_root(nid) {
                queue.stack.extend_from_slice(store.children(nid));
            }
        }
    }

    pub(super) fn translate_subtree_rects(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        dx: f32,
        dy: f32,
        interaction: Option<&InteractionTracker>,
        stack: &mut Vec<NodeId>,
    ) {
        stack.clear();
        stack.extend_from_slice(store.children(root));
        while let Some(nid) = stack.pop() {
            if !store.is_live(nid)
                || store.is_inline(nid)
                || self.top_layer.is_hoisted(nid)
                || self.is_eligible_in_tree_anchor(store, nid, interaction)
            {
                continue;
            }
            if self.has_valid_rect(nid) {
                let idx = nid.index();
                self.rects[idx].x += dx;
                self.rects[idx].y += dy;
                self.changed_rects.push(nid);
            }
            if !store.is_inline_context_root(nid) {
                stack.extend_from_slice(store.children(nid));
            }
        }
    }

    pub(super) fn propagate_anchored_fallback_to_subtree(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        fb: Option<ResolvedAnchorFallback>,
        stack: &mut Vec<NodeId>,
    ) {
        stack.clear();
        stack.extend_from_slice(store.children(root));
        while let Some(nid) = stack.pop() {
            if !store.is_live(nid) {
                continue;
            }
            let cur_scope = self.resolved_container_scope.get(nid).unwrap_or_default();
            self.resolved_container_scope
                .set(nid, cur_scope.with_anchored_fallback(fb));
            if let Some(mut rec) = self.container_records.get(nid) {
                rec.inner = rec.inner.with_anchored_fallback(fb);
                self.container_records.set(nid, rec);
            }
            // Stop descending at nested anchored containers that own their own fallback state.
            if self.anchor_fallbacks.get(nid).is_some()
                || store
                    .try_row::<Responsive>(nid)
                    .is_some_and(|r| r.has_anchor_target())
                || store
                    .try_row::<Overlay>(nid)
                    .is_some_and(|ov| !ov.anchor_id().is_empty())
            {
                continue;
            }
            stack.extend_from_slice(store.children(nid));
        }
    }

    pub(super) fn compute_anchored_subtree_layout(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        id: NodeId,
        known_size: (Option<f32>, Option<f32>),
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> (f32, f32) {
        let (known_w, known_h) = known_size;
        let enclosing = if self.container_node_count > 0 || self.has_anchor_fallbacks {
            scope_with_anchors(
                store,
                &self.container_records,
                self.has_anchor_fallbacks.then_some(&self.anchor_fallbacks),
                id,
            )
        } else {
            ContainerScope::default()
        };
        self.caches[id.index()].clear();
        self.flex_scratch.clear();
        self.subgrid_scratch.clear();
        let calc_scratch = self.calc_scratch.get_mut();
        calc_scratch.get_mut().clear();
        let calc_ctx = super::super::super::calc::CalcContext::new(
            (viewport.width, viewport.height),
            &self.media_env,
            calc_scratch,
        );
        let resp_memo = &self.resp_memo.get_mut()[..self.resp_memo_len.0];
        let mut view = LayoutView {
            store,
            root_index: root.index() as u32,
            root_fills_viewport: true,
            dry_run: false,
            viewport: (viewport.width, viewport.height),
            media_env: self.media_env,
            media_signature: self.media_signature,
            responsive_node_count: self.responsive_node_count,
            container_node_count: self.container_node_count,
            has_anchor_fallbacks: self.has_anchor_fallbacks,
            resolved_rtl: &self.resolved_rtl,
            resolved_text: &self.resolved_text,
            subtree_has_responsive: &self.subtree_has_responsive,
            has_responsive_typo: &self.has_responsive_typo,
            style_flags: &self.style_flags,
            paragraphs: &self.paragraphs,
            caches: &mut self.caches,
            cached_env_hash: &mut self.cached_env_hash,
            container_records: &mut self.container_records,
            anchor_fallbacks: self.has_anchor_fallbacks.then_some(&self.anchor_fallbacks),
            boundary_records: None,
            active_container: ActiveContainer::detached(enclosing),
            measure_paragraphs: RefCell::new(&mut self.measure_paragraphs),
            resp_memo_slot: &self.resp_memo_slot,
            resp_memo,
            resp_pass_gen: self.resp_pass_gen,
            cache_gen: None,
            boxes: &mut self.boxes,
            placeholder_meta: Some(&mut self.placeholder_meta),
            placeholder_scratch: Some(&mut self.placeholder_scratch),
            box_edges: self
                .capture_box_edges
                .then_some(self.box_edges.as_mut_slice()),
            hoisted: Some(&mut self.hoisted),
            box_children: &self.box_children,
            top_layer: &self.top_layer,
            interaction,
            measurer: &*self.measurer,
            measure_hooks: &self.measure_hooks,
            flex_scratch: &mut self.flex_scratch,
            subgrid_scratch: &mut self.subgrid_scratch,
            calc_ctx: &calc_ctx,
            #[cfg(test)]
            force_taffy_flexbox: self.force_taffy_flexbox,
            #[cfg(test)]
            flex1d_hits: &mut self.flex1d_hits,
        };
        let inputs = LayoutInput {
            run_mode: RunMode::PerformLayout,
            sizing_mode: SizingMode::InherentSize,
            axis: RequestedAxis::Both,
            known_dimensions: TaffySize {
                width: known_w,
                height: known_h,
            },
            known_dimensions_are_definite: TaffySize {
                width: known_w.is_some(),
                height: known_h.is_some(),
            },
            parent_size: TaffySize {
                width: Some(viewport.width),
                height: Some(viewport.height),
            },
            available_space: TaffySize {
                width: AvailableSpace::Definite(known_w.unwrap_or(viewport.width)),
                height: AvailableSpace::Definite(known_h.unwrap_or(viewport.height)),
            },
            vertical_margins_are_collapsible: taffy::geometry::Line::FALSE,
        };
        let out = view.compute_child_layout_inner(taffy::NodeId::from(id.index() as u64), inputs);
        (out.size.width, out.size.height)
    }

    pub(super) fn commit_anchored_subtree_round(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        id: NodeId,
        rect: LayoutRect,
        interaction: Option<&InteractionTracker>,
    ) {
        let enclosing = if self.container_node_count > 0 || self.has_anchor_fallbacks {
            scope_with_anchors(
                store,
                &self.container_records,
                self.has_anchor_fallbacks.then_some(&self.anchor_fallbacks),
                id,
            )
        } else {
            ContainerScope::default()
        };
        self.boxes[id.index()].x = 0.0;
        self.boxes[id.index()].y = 0.0;
        self.boxes[id.index()].w = rect.width;
        self.boxes[id.index()].h = rect.height;
        let (vw, vh) = self.last_viewport.map_or((0.0, 0.0), |(_, w, h)| (w, h));
        let root_concentric = self.concentric.root_parent(vw, vh);
        let _ = self.commit_round_boundary(
            store,
            root,
            id,
            (rect.x, rect.y),
            enclosing,
            root_concentric,
            false,
            interaction,
        );
        self.sync_placeholder_run_sizes(store);
        self.reconcile_placeholder_text_overflow(store, interaction, true);
    }
}
