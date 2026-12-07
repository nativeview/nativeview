//! Post-layout in-tree element anchoring (`anchor_target` + `anchor-fill` size matching) and
//! `@container anchored(fallback: ...)` propagation for [`TaffyStoreLayout`].

use std::cell::RefCell;

use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    AnchorFallbackKind, AnchorFlags, Display, Layout as NvLayout, Position as NvPosition,
    ResolvedAnchorFallback, Responsive, Side,
};
use taffy::geometry::Size as TaffySize;
use taffy::style::AvailableSpace;
use taffy::tree::{LayoutInput, RequestedAxis, RunMode, SizingMode};

use crate::overlay::{
    PositionOptions, Rect, Size, Viewport as OverlayViewport, compute_overlay_position,
};

pub(crate) use super::anchor_index::AnchorIndex;
use super::anchor_index::subtree_has_anchored_fallback_rules;
use super::super::TaffyStoreLayout;
use super::super::view::LayoutView;
use super::scope::{ActiveContainer, ContainerScope, scope_with_anchors};

const MAX_ANCHOR_CHAIN_DEPTH: usize = 8;

impl TaffyStoreLayout {
    /// Post-layout in-tree anchor resolution (`Responsive::anchor_target` + `anchor_scope` +
    /// `anchor_size_match` / `anchor-fill` + `ResolvedAnchorFallback`).
    ///
    /// Fast-exits in 1 branch with 0 allocations when `self.anchored_node_count == 0`.
    pub(crate) fn resolve_in_tree_anchors(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
        if self.anchored_node_count == 0 {
            return;
        }
        let mut index = core::mem::take(&mut self.anchor_index);
        index.anchored_list.clear();

        if let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Responsive::slot())
        {
            for &nid in owners.iter().take(row_count) {
                if nid.is_null()
                    || !store.is_connected(nid)
                    || store.is_inline(nid)
                    || self.top_layer.is_hoisted(nid)
                {
                    continue;
                }
                if store
                    .try_row::<Responsive>(nid)
                    .is_some_and(|r| r.has_anchor_target())
                {
                    let idx = nid.index();
                    if idx < self.rect_gen.len()
                        && self.rect_gen[idx] == self.rect_valid_gen
                        && self.node_gens[idx] == super::super::gen_tag(nid)
                    {
                        let pos = store
                            .try_row::<NvLayout>(nid)
                            .map_or(NvPosition::Static, |l| l.position());
                        let disp = store
                            .try_row::<NvLayout>(nid)
                            .map_or(Display::Flex, |l| l.display());
                        if matches!(pos, NvPosition::Absolute | NvPosition::Fixed)
                            && !matches!(disp, Display::None | Display::Contents)
                        {
                            index.anchored_list.push(nid);
                        }
                    }
                }
            }
        }

        if index.anchored_list.is_empty() {
            self.anchor_index = index;
            return;
        }

        index.rebuild_named(store);
        index.rebuild_debug_ids(store);
        self.anchor_fallbacks.ensure_len(store.capacity());
        self.resolved_container_scope.ensure_len(store.capacity());
        let (visiting_mark, done_mark) = index.begin_resolve_pass(store.capacity());

        let count = index.anchored_list.len();
        for i in 0..count {
            let id = index.anchored_list[i];
            self.resolve_one_in_tree_anchor(
                store,
                root,
                viewport,
                interaction,
                &mut index,
                id,
                visiting_mark,
                done_mark,
                0,
            );
        }

        self.anchor_index = index;
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_one_in_tree_anchor(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
        index: &mut AnchorIndex,
        id: NodeId,
        visiting_mark: u32,
        done_mark: u32,
        depth: usize,
    ) {
        let idx = id.index();
        if idx >= index.resolved_marks.len()
            || index.resolved_marks[idx] == done_mark
            || index.resolved_marks[idx] == visiting_mark
            || depth >= MAX_ANCHOR_CHAIN_DEPTH
        {
            return;
        }
        index.resolved_marks[idx] = visiting_mark;

        let Some(resp) = store.try_row::<Responsive>(id) else {
            index.resolved_marks[idx] = done_mark;
            return;
        };
        let target = resp.anchor_target();
        let placement = resp.anchor_placement();
        let size_match = resp.anchor_size_match();
        let offset = resp.anchor_offset_px();
        let flags = resp.anchor_flags();

        let Some(anchor_id) = index.lookup_scoped(store, id, target, true) else {
            index.resolved_marks[idx] = done_mark;
            return;
        };

        // Resolve chained anchor target first if it is itself anchored.
        if store
            .try_row::<Responsive>(anchor_id)
            .is_some_and(|r| r.has_anchor_target())
        {
            self.resolve_one_in_tree_anchor(
                store,
                root,
                viewport,
                interaction,
                index,
                anchor_id,
                visiting_mark,
                done_mark,
                depth + 1,
            );
        }

        let aidx = anchor_id.index();
        if aidx >= self.rect_gen.len()
            || self.rect_gen[aidx] != self.rect_valid_gen
            || self.node_gens[aidx] != super::super::gen_tag(anchor_id)
        {
            index.resolved_marks[idx] = done_mark;
            return;
        }

        let ar = self.rects[aidx];
        let cur = self.rects[idx];
        let new_w = if size_match.matches_width() {
            ar.width
        } else {
            cur.width
        };
        let new_h = if size_match.matches_height() {
            ar.height
        } else {
            cur.height
        };

        let (new_x, new_y, fallback) = match placement.to_overlay_placement() {
            None => (
                ar.x,
                ar.y,
                ResolvedAnchorFallback::new(AnchorFallbackKind::None, Side::Bottom),
            ),
            Some(ov_placement) => {
                let opts = PositionOptions {
                    placement: ov_placement,
                    offset: if offset.is_finite() { offset } else { 0.0 },
                    viewport_padding: 0.0,
                    flip: flags.contains(AnchorFlags::FLIP),
                    shift: flags.contains(AnchorFlags::SHIFT),
                    auto_size: false,
                    fallback_placements: Vec::new(),
                };
                let computed = compute_overlay_position(
                    Rect::new(ar.x, ar.y, ar.width, ar.height),
                    Size::new(new_w, new_h),
                    OverlayViewport::new(viewport.width, viewport.height),
                    &opts,
                );
                (computed.x.round(), computed.y.round(), computed.fallback)
            }
        };

        let prev_fb = self.anchor_fallbacks.get(id);
        let fb_changed = prev_fb != Some(fallback);
        self.anchor_fallbacks.set(id, fallback);
        self.has_anchor_fallbacks = true;

        let (has_fb_rules, has_layout_fb_rules) = if fb_changed {
            subtree_has_anchored_fallback_rules(store, id, &mut index.dfs_stack)
        } else {
            (false, false)
        };

        let size_changed =
            (new_w - cur.width).abs() > 1e-3 || (new_h - cur.height).abs() > 1e-3;
        let dx = new_x - cur.x;
        let dy = new_y - cur.y;
        let pos_changed = dx.abs() > 1e-3 || dy.abs() > 1e-3;
        let has_children = !store.is_inline_context_root(id) && !store.children(id).is_empty();

        if (size_changed && has_children) || (fb_changed && has_layout_fb_rules) {
            if fb_changed {
                self.invalidate_subtree_caches(store, id, &mut index.dfs_stack);
            }
            self.relayout_anchored_subtree(
                store,
                root,
                id,
                new_x,
                new_y,
                new_w,
                new_h,
                viewport,
                interaction,
            );
            if fb_changed && has_fb_rules {
                self.responsive_epoch = self.responsive_epoch.wrapping_add(1).max(1);
                if self.responsive_node_count > 0 {
                    self.sync_committed_responsive_paragraphs(store, interaction);
                }
            }
        } else {
            if pos_changed || size_changed {
                self.rects[idx] = LayoutRect {
                    x: new_x,
                    y: new_y,
                    width: new_w,
                    height: new_h,
                };
                self.changed_rects.push(id);
                if pos_changed && has_children {
                    self.translate_subtree_rects(store, id, dx, dy, &mut index.dfs_stack);
                }
            }
            if fb_changed && has_fb_rules {
                self.propagate_anchored_fallback_to_subtree(
                    store,
                    id,
                    fallback,
                    &mut index.dfs_stack,
                );
                self.responsive_epoch = self.responsive_epoch.wrapping_add(1).max(1);
                if self.responsive_node_count > 0 {
                    self.sync_committed_responsive_paragraphs(store, interaction);
                }
            }
        }

        index.resolved_marks[idx] = done_mark;
    }

    /// Syncs top-layer overlay [`ResolvedAnchorFallback`] values from `LaidOutScene::overlays`
    /// into this layout engine so descendants with `@container anchored(fallback: ...)` see them
    /// immediately through `StyleCascade`. Returns `true` when a layout-affecting fallback rule
    /// changed and requires a localized layout pass.
    pub(crate) fn sync_overlay_anchor_fallbacks(
        &mut self,
        store: &NodeStore,
        overlays: &[(NodeId, ResolvedAnchorFallback)],
    ) -> bool {
        if overlays.is_empty() && self.overlay_anchor_fallbacks.is_empty() {
            return false;
        }
        let mut any_changed = false;
        let mut needs_relayout = false;
        let mut stack = core::mem::take(&mut self.anchor_index.dfs_stack);

        // Clear fallbacks for overlays that closed or became unanchored.
        for &(old_id, _) in &self.overlay_anchor_fallbacks {
            if !overlays.iter().any(|&(nid, _)| nid == old_id) {
                self.anchor_fallbacks.clear_slot(old_id.index());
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
            let (has_rules, has_layout) =
                subtree_has_anchored_fallback_rules(store, node, &mut stack);
            if has_rules {
                self.propagate_anchored_fallback_to_subtree(store, node, fb, &mut stack);
                any_changed = true;
                if has_layout {
                    self.invalidate_subtree_caches(store, node, &mut stack);
                    self.mark_dirty(store, node);
                    needs_relayout = true;
                }
            }
        }

        self.overlay_anchor_fallbacks.clear();
        self.overlay_anchor_fallbacks.extend_from_slice(overlays);
        self.anchor_index.dfs_stack = stack;

        if any_changed {
            self.responsive_epoch = self.responsive_epoch.wrapping_add(1).max(1);
            if self.responsive_node_count > 0 {
                self.sync_committed_responsive_paragraphs(store, None);
            }
        }
        needs_relayout
    }

    fn invalidate_subtree_caches(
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

    fn translate_subtree_rects(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        dx: f32,
        dy: f32,
        stack: &mut Vec<NodeId>,
    ) {
        stack.clear();
        stack.extend_from_slice(store.children(root));
        while let Some(nid) = stack.pop() {
            if !store.is_live(nid)
                || store.is_inline(nid)
                || self.top_layer.is_hoisted(nid)
                || store
                    .try_row::<Responsive>(nid)
                    .is_some_and(|r| r.has_anchor_target())
            {
                continue;
            }
            let idx = nid.index();
            if idx < self.rect_gen.len()
                && self.rect_gen[idx] == self.rect_valid_gen
                && self.node_gens[idx] == super::super::gen_tag(nid)
            {
                self.rects[idx].x += dx;
                self.rects[idx].y += dy;
                self.changed_rects.push(nid);
            }
            if !store.is_inline_context_root(nid) {
                stack.extend_from_slice(store.children(nid));
            }
        }
    }

    fn propagate_anchored_fallback_to_subtree(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        fb: ResolvedAnchorFallback,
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
            if store
                .try_row::<Responsive>(nid)
                .is_some_and(|r| r.has_anchor_target())
            {
                continue;
            }
            if store
                .try_row::<nativeview_tables::tables::Overlay>(nid)
                .is_some_and(|ov| !ov.anchor_id().is_empty())
            {
                continue;
            }
            stack.extend_from_slice(store.children(nid));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn relayout_anchored_subtree(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        id: NodeId,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
        let enclosing = if self.container_node_count > 0 || self.has_anchor_fallbacks {
            scope_with_anchors(
                store,
                &self.container_records,
                Some(&self.anchor_fallbacks),
                id,
            )
        } else {
            ContainerScope::default()
        };
        self.caches[id.index()].clear();
        self.flex_scratch.clear();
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
            anchor_fallbacks: Some(&self.anchor_fallbacks),
            boundary_records: None,
            active_container: ActiveContainer::detached(enclosing),
            measure_paragraphs: RefCell::new(&mut self.measure_paragraphs),
            resp_memo_slot: &self.resp_memo_slot,
            resp_memo,
            resp_pass_gen: self.resp_pass_gen,
            cache_gen: None,
            boxes: &mut self.boxes,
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
                width: Some(w),
                height: Some(h),
            },
            known_dimensions_are_definite: TaffySize {
                width: true,
                height: true,
            },
            parent_size: TaffySize {
                width: Some(w),
                height: Some(h),
            },
            available_space: TaffySize {
                width: AvailableSpace::Definite(w),
                height: AvailableSpace::Definite(h),
            },
            vertical_margins_are_collapsible: taffy::geometry::Line::FALSE,
        };
        let _ = view.compute_child_layout_inner(taffy::NodeId::from(id.index() as u64), inputs);
        self.boxes[id.index()].x = 0.0;
        self.boxes[id.index()].y = 0.0;
        self.boxes[id.index()].w = w;
        self.boxes[id.index()].h = h;
        let _ = self.commit_round_boundary(
            store,
            root,
            id,
            (x, y),
            enclosing,
            false,
            interaction,
        );
    }
}
