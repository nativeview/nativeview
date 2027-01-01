//! Post-layout in-tree element anchoring (`anchor_target` + `anchor-fill` size matching),
//! the sizes of hoisted overlays, and `@container anchored(fallback: ...)` propagation for
//! [`TaffyStoreLayout`].

pub(in crate::taffy_store) mod overlay;
mod relayout;

use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    AnchorFlags, AnchorPlacement, Display, Layout as NvLayout, Position as NvPosition, ResolvedAnchorFallback,
    Responsive,
};

use crate::anchor::{
    AnchoredFallbackSubtreeRules, is_ancestor_of, is_scroll_container,
    subtree_has_anchored_fallback_rules,
};
pub(crate) use crate::anchor::AnchorIndex;
use crate::overlay::{
    PositionOptions, Rect, Size, Viewport as OverlayViewport, compute_overlay_position,
};
use super::super::responsive::sync::NodeStyleFlags;
use super::super::{TaffyStoreLayout, gen_tag};

const MAX_ANCHOR_CHAIN_DEPTH: usize = 8;

impl TaffyStoreLayout {
    #[inline]
    pub(super) fn has_valid_rect(&self, id: NodeId) -> bool {
        let idx = id.index();
        idx < self.rect_gen.len()
            && self.rect_valid_gen != 0
            && self.rect_gen[idx] == self.rect_valid_gen
            && self.node_gens[idx] == gen_tag(id)
    }

    #[inline]
    fn effective_pos_display(
        &self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> (NvPosition, Display) {
        let flags = self
            .style_flags
            .get(id.index())
            .copied()
            .unwrap_or(NodeStyleFlags::empty());
        let needs_resp =
            self.responsive_node_count > 0 && flags.contains(NodeStyleFlags::RESPONSIVE);
        let needs_state =
            interaction.is_some() && flags.contains(NodeStyleFlags::HAS_STATE_BOX);
        let needs_layout_rules = flags.contains(NodeStyleFlags::LAYOUT_RULES);
        if !needs_resp && !needs_state && !needs_layout_rules {
            return store
                .try_row::<NvLayout>(id)
                .map_or((NvPosition::Static, Display::Flex), |l| {
                    (l.position(), l.display())
                });
        }
        let scope = self.resolved_container_scope.get(id).unwrap_or_default();
        let pass = super::super::responsive::PassPatches {
            media: &self.media_env,
            container_scope: scope,
            container_records: Some(&self.container_records),
        };
        let responsive: &dyn crate::scene::ResponsivePatches = if needs_resp {
            &pass
        } else {
            &crate::scene::NoResponsivePatches
        };
        let eff = crate::scene::StyleCascade {
            responsive,
            interaction: needs_state.then_some(interaction).flatten(),
            inert: None,
        }
        .effective_box(store, id);
        (eff.position, eff.display)
    }

    /// Single shared eligibility predicate for in-tree anchored nodes (used during initial pass,
    /// recursive chain resolution, and subtree translation).
    #[inline]
    pub(super) fn is_eligible_in_tree_anchor(
        &self,
        store: &NodeStore,
        nid: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        if nid.is_null()
            || !store.is_connected(nid)
            || store.is_inline(nid)
            || self.top_layer.is_hoisted(nid)
            || !self.has_valid_rect(nid)
        {
            return false;
        }
        if !store
            .try_row::<Responsive>(nid)
            .is_some_and(|r| r.has_anchor_target())
        {
            return false;
        }
        let (pos, disp) = self.effective_pos_display(store, nid, interaction);
        matches!(pos, NvPosition::Absolute | NvPosition::Fixed)
            && !matches!(disp, Display::None | Display::Contents)
    }

    /// Returns `true` when `anchor_id` has a valid laid-out rect and neither `anchor_id` nor any
    /// ancestor is `display: none` or a closed overlay.
    fn is_anchor_visible(
        &self,
        store: &NodeStore,
        anchor_id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        if !self.has_valid_rect(anchor_id) {
            return false;
        }
        let mut cur = Some(anchor_id);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(nid) = cur else {
                break;
            };
            if self.top_layer.state(nid) == nativeview_tables::tables::TopLayerState::Hidden {
                return false;
            }
            let (_, disp) = self.effective_pos_display(store, nid, interaction);
            if disp == Display::None {
                return false;
            }
            cur = store.parent(nid).filter(|&p| p != nid);
        }
        true
    }

    /// Returns `true` when any strict ancestor of `id` has an active transform (which establishes
    /// a containing block for `position: fixed` descendants per CSS Transforms Level 1).
    fn has_transformed_ancestor(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut cur = store.parent(id).filter(|&p| p != id);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(anc) = cur else {
                break;
            };
            if self.was_transformed.get(anc.index()).copied().unwrap_or(false) {
                return true;
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
        false
    }

    /// Computes the collision-clipping bounds `(x, y, w, h)` in layout space for an in-tree
    /// anchored element `id`: viewport for `position: fixed` (without transformed ancestor), or
    /// the owning scrollport shifted by its live scroll offset for `position: absolute`.
    fn in_tree_collision_bounds(
        &self,
        store: &NodeStore,
        id: NodeId,
        is_viewport_fixed: bool,
        viewport: Viewport,
        scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
    ) -> (f32, f32, f32, f32) {
        if is_viewport_fixed {
            return (0.0, 0.0, viewport.width, viewport.height);
        }
        let mut cur = store.parent(id).filter(|&p| p != id);
        let mut sum_sx = 0.0f32;
        let mut sum_sy = 0.0f32;
        let mut scrollport: Option<(f32, f32, f32, f32)> = None;
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(anc) = cur else {
                break;
            };
            if is_scroll_container(store, anc) {
                let (sx, sy) = scroll_offset(anc);
                sum_sx += sx;
                sum_sy += sy;
                if scrollport.is_none() && self.has_valid_rect(anc) {
                    let sr = self.rects[anc.index()];
                    scrollport = Some((sr.x + sx, sr.y + sy, sr.width, sr.height));
                }
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
        scrollport.unwrap_or((sum_sx, sum_sy, viewport.width, viewport.height))
    }

    /// Post-layout in-tree anchor resolution with zero scroll offsets (standalone layout pass).
    pub(crate) fn resolve_in_tree_anchors(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
        self.resolve_in_tree_anchors_with_scene(
            store,
            root,
            viewport,
            interaction,
            &|_| (0.0, 0.0),
            None,
        );
    }

    /// Post-layout / post-scroll in-tree anchor resolution (`Responsive::anchor_target` +
    /// `anchor_scope` + `anchor-fill` + `ResolvedAnchorFallback`) with live scene scroll offsets
    /// and pre-resolved transform-aware visual rects for `position: fixed` anchors. `scene_rects` is `None` before there is a
    /// scene, when nobody knows yet where words are.
    ///
    /// Fast-exits in 1 branch with 0 allocations when no in-tree anchors exist or were active.
    pub(crate) fn resolve_in_tree_anchors_with_scene(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
        scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
        scene_rects: Option<&[(NodeId, LayoutRect)]>,
    ) -> bool {
        if self.anchored_node_count == 0 && self.active_in_tree_anchors.is_empty() {
            return false;
        }
        let prev_changed_len = self.changed_rects.len();
        let mut index = core::mem::take(&mut self.anchor_index);
        index.anchored_list.clear();
        index.re_resolve_list.clear();

        let mut prev_active = core::mem::take(&mut self.prev_active_in_tree_anchors);
        prev_active.clear();
        prev_active.extend_from_slice(&self.active_in_tree_anchors);
        self.active_in_tree_anchors.clear();

        if self.anchored_node_count > 0
            && let Some(TableStorage {
                owners, row_count, ..
            }) = store.table_storage(Responsive::slot())
        {
            for &nid in owners.iter().take(row_count) {
                if self.is_eligible_in_tree_anchor(store, nid, interaction) {
                    index.anchored_list.push(nid);
                }
            }
        }

        if !index.anchored_list.is_empty() {
            index.rebuild_named(store);
            let mut anchored = core::mem::take(&mut index.anchored_list);
            index.order_stacks(store, &mut anchored);
            index.anchored_list = anchored;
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
                    scroll_offset,
                    scene_rects,
                    &mut index,
                    id,
                    visiting_mark,
                    done_mark,
                    0,
                );
            }

            // Re-resolve any nested anchored children whose parent ran `relayout_anchored_subtree`.
            let mut rr_i = 0usize;
            while rr_i < index.re_resolve_list.len() {
                let child = index.re_resolve_list[rr_i];
                rr_i += 1;
                self.resolve_one_in_tree_anchor(
                    store,
                    root,
                    viewport,
                    interaction,
                    scroll_offset,
                    scene_rects,
                    &mut index,
                    child,
                    visiting_mark,
                    done_mark,
                    0,
                );
            }
        }

        // Clear stale fallbacks for any previously active in-tree anchored node that lost its
        // target, hid, became static, or un-anchored.
        let mut any_cleared_changed = false;
        for &old_id in &prev_active {
            if !self.active_in_tree_anchors.contains(&old_id) {
                let (changed, needs_relayout) =
                    self.clear_anchored_node_fallback(store, old_id, &mut index.dfs_stack);
                any_cleared_changed |= changed;
                if needs_relayout && store.is_live(old_id) && self.has_valid_rect(old_id) {
                    let cur = self.rects[old_id.index()];
                    let (w, h) = self.compute_anchored_subtree_layout(
                        store,
                        root,
                        old_id,
                        (None, None),
                        viewport,
                        interaction,
                    );
                    self.commit_anchored_subtree_round(
                        store,
                        root,
                        old_id,
                        LayoutRect {
                            x: cur.x,
                            y: cur.y,
                            width: w,
                            height: h,
                        },
                        interaction,
                    );
                }
            }
        }
        self.has_anchor_fallbacks =
            !self.active_in_tree_anchors.is_empty() || !self.overlay_anchor_fallbacks.is_empty();
        if any_cleared_changed {
            self.responsive_epoch = self.responsive_epoch.wrapping_add(1).max(1);
            if self.responsive_node_count > 0 {
                self.sync_committed_responsive_paragraphs(store, interaction);
            }
        }

        self.prev_active_in_tree_anchors = prev_active;
        self.anchor_index = index;
        self.changed_rects.len() > prev_changed_len
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_one_in_tree_anchor(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
        scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
        scene_rects: Option<&[(NodeId, LayoutRect)]>,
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
            || !self.is_eligible_in_tree_anchor(store, id, interaction)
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

        let is_stacked = placement == AnchorPlacement::Stack;
        let from_scene = scene_rects.and_then(|rects| rects.iter().find(|&&(node, _)| node == id)).map(|&(_, rect)| rect);
        let has_place = |anchor: NodeId| match store.is_inline(anchor) {
            true => scene_rects.is_none() || from_scene.is_some(),
            false => self.is_anchor_visible(store, anchor, interaction),
        };
        let Some(anchor_id) = index.anchor_of(store, id, target, is_stacked, has_place) else {
            index.resolved_marks[idx] = done_mark;
            return;
        };
        // Reject self-anchoring and ancestor-to-descendant anchoring (prevents frame-by-frame drift).
        if anchor_id == id || is_ancestor_of(store, id, anchor_id) {
            index.resolved_marks[idx] = done_mark;
            return;
        }

        // Resolve chained anchor target first ONLY when it is itself an eligible in-tree anchor.
        if self.is_eligible_in_tree_anchor(store, anchor_id, interaction) {
            self.resolve_one_in_tree_anchor(
                store,
                root,
                viewport,
                interaction,
                scroll_offset,
                scene_rects,
                index,
                anchor_id,
                visiting_mark,
                done_mark,
                depth + 1,
            );
        }

        let is_known = if store.is_inline(anchor_id) { from_scene.is_some() } else { self.is_anchor_visible(store, anchor_id, interaction) };
        if !is_known {
            index.resolved_marks[idx] = done_mark;
            return;
        }

        let (own_pos, _) = self.effective_pos_display(store, id, interaction);
        let is_viewport_fixed =
            own_pos == NvPosition::Fixed && !self.has_transformed_ancestor(store, id);
        let ar = from_scene
            .filter(|_| is_viewport_fixed || store.is_inline(anchor_id))
            .unwrap_or_else(|| self.rects[anchor_id.index()]);
        let above_end = index.above(id).filter(|&above| self.has_valid_rect(above)).map(|above| {
            let rect = self.rects[above.index()];
            rect.y + rect.height
        });
        let cur = self.rects[idx];

        let (known_w, known_h) = self.clamp_matched_size(
            store,
            id,
            size_match,
            Some(ar.width),
            Some(ar.height),
            viewport,
        );
        let is_text = store.is_inline_context_root(id);
        let has_children = !is_text && !store.children(id).is_empty();
        let matched_w_changed = known_w.is_some_and(|w| (w - cur.width).abs() > 1e-3);
        let matched_h_changed = known_h.is_some_and(|h| (h - cur.height).abs() > 1e-3);
        let size_changed = matched_w_changed || matched_h_changed;

        let mut did_subtree_layout = false;
        let (mut final_w, mut final_h) = if size_changed
            && (has_children || is_text || (known_w.is_some() != known_h.is_some()))
        {
            did_subtree_layout = true;
            self.compute_anchored_subtree_layout(
                store,
                root,
                id,
                (known_w, known_h),
                viewport,
                interaction,
            )
        } else {
            (known_w.unwrap_or(cur.width), known_h.unwrap_or(cur.height))
        };

        let (clip_x, clip_y, clip_w, clip_h) =
            self.in_tree_collision_bounds(store, id, is_viewport_fixed, viewport, scroll_offset);
        let scale = self.last_scale_factor;
        let compute_pos = |w: f32, h: f32| match placement.adjacent() {
            None if is_stacked => {
                let level = ar.y + if offset.is_finite() { offset } else { 0.0 };
                (cur.x, above_end.map_or(level, |end| level.max(end)), ResolvedAnchorFallback::inset())
            }
            None => (ar.x, ar.y, ResolvedAnchorFallback::inset()),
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
                    Rect::new(ar.x - clip_x, ar.y - clip_y, ar.width, ar.height),
                    Size::new(w, h),
                    OverlayViewport::new(clip_w, clip_h),
                    &opts,
                );
                (
                    crate::pixel_grid::round_to_pixel_grid(computed.x + clip_x, scale),
                    crate::pixel_grid::round_to_pixel_grid(computed.y + clip_y, scale),
                    computed.fallback,
                )
            }
        };
        let (mut new_x, mut new_y, fallback) = compute_pos(final_w, final_h);

        if !self.active_in_tree_anchors.contains(&id) {
            self.active_in_tree_anchors.push(id);
        }
        let prev_fb = self.anchor_fallbacks.get(id);
        let fb_changed = prev_fb != Some(fallback);
        self.anchor_fallbacks.set(id, fallback);
        self.has_anchor_fallbacks = true;

        let fb_rules = if fb_changed {
            subtree_has_anchored_fallback_rules(store, id, &mut index.dfs_stack)
        } else {
            AnchoredFallbackSubtreeRules::default()
        };

        if fb_changed && fb_rules.has_layout_rules {
            self.invalidate_subtree_caches(store, id, &mut index.dfs_stack);
            let (rw, rh) = self.compute_anchored_subtree_layout(
                store,
                root,
                id,
                (known_w, known_h),
                viewport,
                interaction,
            );
            did_subtree_layout = true;
            if (rw - final_w).abs() > 1e-3 || (rh - final_h).abs() > 1e-3 {
                final_w = rw;
                final_h = rh;
                let (rx, ry, _) = compute_pos(final_w, final_h);
                new_x = rx;
                new_y = ry;
            }
        }

        if did_subtree_layout {
            self.commit_anchored_subtree_round(
                store,
                root,
                id,
                LayoutRect {
                    x: new_x,
                    y: new_y,
                    width: final_w,
                    height: final_h,
                },
                interaction,
            );
            if has_children {
                self.queue_nested_anchored_descendants(
                    store,
                    id,
                    interaction,
                    &mut relayout::NestedAnchorQueue {
                        done_mark,
                        resolved_marks: &mut index.resolved_marks,
                        stack: &mut index.dfs_stack,
                        re_resolve: &mut index.re_resolve_list,
                    },
                );
            }
            if fb_changed && fb_rules.any() {
                self.responsive_epoch = self.responsive_epoch.wrapping_add(1).max(1);
                if self.responsive_node_count > 0 {
                    self.sync_committed_responsive_paragraphs(store, interaction);
                }
            }
        } else {
            let dx = new_x - cur.x;
            let dy = new_y - cur.y;
            let pos_changed = dx.abs() > 1e-3 || dy.abs() > 1e-3;
            let final_size_changed =
                (final_w - cur.width).abs() > 1e-3 || (final_h - cur.height).abs() > 1e-3;
            if pos_changed || final_size_changed {
                self.rects[idx] = LayoutRect {
                    x: new_x,
                    y: new_y,
                    width: final_w,
                    height: final_h,
                };
                self.changed_rects.push(id);
                if pos_changed && has_children {
                    self.translate_subtree_rects(
                        store,
                        id,
                        dx,
                        dy,
                        interaction,
                        &mut index.dfs_stack,
                    );
                }
            }
            if fb_changed && fb_rules.any() {
                self.propagate_anchored_fallback_to_subtree(
                    store,
                    id,
                    Some(fallback),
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
}
