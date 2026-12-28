//! Incremental `ChangeSet` delta synchronization for [`YogaLayoutEngine`].

use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_layout::{InheritedText, MAX_TREE_DEPTH};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{
    Accessibility, DebugId, Layout, Overlay, Responsive, Scroll, Transform, Typography, Visual,
};

use crate::ffi::nv_yg_node_get_layout_rect;
use crate::measure::node_depth_within_limit;
use crate::real::YogaLayoutEngine;
use crate::sizing::{
    child_pct_height_state, preserve_scroll_child_intrinsic_size,
    static_node_forms_containing_block,
};
use super::{paragraph_content_insets_yoga, widget_margins_yoga};

impl YogaLayoutEngine {
    fn resync_table_delta_children(
        &mut self, store: &NodeStore, changes: &ChangeSet, slot: TableSlot, word_mask: u32, epoch: u32,
    ) {
        let Some(td) = changes.table(slot) else { return };
        for id in td.nodes.iter().zip(&td.masks)
            .filter_map(|(&id, &m)| (m & word_mask != 0).then_some(id))
            .chain(td.detached.iter().copied())
        {
            if store.is_live(id) && !store.is_inline(id) && !store.is_inline_context_root(id) && !store.children(id).is_empty() {
                self.resync_children_if_shrink_changed(store, id, epoch);
            }
        }
    }

    fn resync_children_if_shrink_changed(&mut self, store: &NodeStore, parent: NodeId, epoch: u32) {
        let mut stack = core::mem::take(&mut self.sync_stack);
        stack.clear();
        for &cid in store.children(parent) {
            stack.push((cid, 1, true));
        }
        while let Some((cid, depth, is_direct)) = stack.pop() {
            if depth > MAX_TREE_DEPTH || !store.is_live(cid) || store.is_inline(cid) { continue; }
            let Some(entry) = self.nodes.get(&cid) else { continue };
            if entry.is_display_contents {
                for &gc in store.children(cid) { stack.push((gc, depth + 1, is_direct)); }
                continue;
            }
            let shrink_flip = is_direct
                && preserve_scroll_child_intrinsic_size(store, &self.top_layer, cid) != entry.shrink_preserved;
            let (next_indef, next_host) = child_pct_height_state(
                store, &self.top_layer, self.active_root, cid, entry.is_hoisted_overlay,
            );
            let pct_h_flip = entry.pct_height_indefinite != next_indef
                || entry.deferred_stretch_host != next_host;
            if (shrink_flip || pct_h_flip) && (epoch == 0 || entry.synced_epoch != epoch) {
                self.sync_node_props(store, cid, epoch);
                self.layout_dirty = true;
            }
            if !store.is_inline_context_root(cid) && depth < MAX_TREE_DEPTH {
                let shields_subtree = store.try_row::<Layout>(cid).is_some_and(|l| {
                    l.height().is_points()
                        && l.height().value().is_finite()
                        && (l.position() != nativeview_tables::tables::Position::Static
                            || static_node_forms_containing_block(store, cid))
                });
                if !shields_subtree {
                    for &gc in store.children(cid) { stack.push((gc, depth + 1, false)); }
                }
            }
        }
        self.sync_stack = stack;
    }

    pub(crate) fn sync_changes_impl(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        self.ensure_inherit_capacity(store.capacity());
        if cfg!(debug_assertions)
            && !self.warned_responsive
            && let Some(rtd) = changes.table(Responsive::slot())
            && rtd
                .nodes
                .iter()
                .any(|&nid| {
                    store
                        .try_row::<Responsive>(nid)
                        .is_some_and(|r| r.show_on().is_some() || r.has_style_rules())
                })
        {
            self.warned_responsive = true;
            eprintln!(
                "nativeview-layout-yoga: `@media` / `@container` rules (`Responsive` rows) are ignored by \
                 the Yoga engine; use the default `TaffyStoreLayout` for responsive styles"
            );
        }
        if changes.table(Responsive::slot()).is_some()
            || (self.has_in_tree_anchors && changes.table(DebugId::slot()).is_some())
        {
            self.has_in_tree_anchors = self.has_live_in_tree_anchors(store);
            self.layout_dirty = true;
        }
        // The index recomputes only when overlay rows changed or a `display` / `input_kind` /
        // structural change touched an overlay owner's ancestor chain. Yoga has no `@media` /
        // `@container` support, so its effective display is the static rows plus `StateRules`.
        let env = nativeview_layout::DisplayEnv::with_interaction(interaction);
        let top_layer_changed = self.top_layer.sync(store, changes, &env);
        // Committed `StyleRules` / base `Layout` / `Visual` edits on a node in an active
        // pseudo-state re-resolve its effective display and state insets.
        if let Some(interaction) = interaction
            && let Some(td) = changes.table(Responsive::slot())
        {
            for &id in td.nodes.iter().chain(&td.detached) {
                let _ = self.refresh_state_display(store, id, interaction);
            }
        }
        for slot in [Layout::slot(), Visual::slot()] {
            if let Some(td) = changes.table(slot) {
                for &id in td.nodes.iter().chain(&td.detached) {
                    if let Some(e) = self.nodes.get_mut(&id) { e.resolved_pct_insets = None; }
                    if let Some(interaction) = interaction
                        && (self.nodes.get(&id).is_some_and(|e| e.state_insets.is_some()) || store.has::<Responsive>(id))
                    {
                        let _ = self.refresh_state_display(store, id, interaction);
                    }
                }
            }
        }
        let layout_effect = nativeview_store::effect::LAYOUT | nativeview_store::effect::MEASURE;
        let box_typo_changed = changes.table(Typography::slot()).is_some_and(|td| {
            td.nodes
                .iter()
                .chain(&td.detached)
                .any(|&id| store.inherits_into_boxes(id))
        });
        let dir_mask = 1u32 << Layout::DIRECTION.word();
        let box_dir_changed = changes.table(Layout::slot()).is_some_and(|td| {
            td.detached.iter().any(|&id| store.inherits_into_boxes(id))
                || td
                    .nodes
                    .iter()
                    .zip(&td.masks)
                    .any(|(&id, &m)| (m & dir_mask != 0) && store.inherits_into_boxes(id))
        });
        let scroll_axes_mask = 1u32 << Scroll::AXES.word();
        let scroll_axes_changed = changes.table(Scroll::slot()).is_some_and(|td| {
            !td.detached.is_empty() || td.masks.iter().any(|&m| m & scroll_axes_mask != 0)
        });
        let overlay_changed = changes.table(Overlay::slot()).is_some() || top_layer_changed;
        let box_topology_changed = changes.created.iter().any(|&id| !store.is_inline(id))
            || changes
                .removed
                .iter()
                .any(|&id| self.paragraphs.owner_paragraph(id).is_none())
            || changes.children.iter().any(|&id| store.child_edit_reaches_boxes(id));
        if box_topology_changed
            || box_typo_changed
            || box_dir_changed
            || (changes.tokens_changed && store.tokens().has_bindings())
        {
            self.typo_dirty = true;
        }
        if top_layer_changed {
            self.overlays_dirty = true;
        }

        // `@media` / `@container` typography needs the canonical `TaffyStoreLayout` engine.
        self.paragraphs.sync_changes(
            store,
            changes,
            InheritedText {
                text: &self.resolved_text,
                rtl: &self.resolved_rtl,
                responsive: None,
            },
            interaction,
            self.typo_dirty,
        );
        if !self.paragraphs.box_to_inline_transitions().is_empty()
            || !self.paragraphs.inline_to_box_transitions().is_empty()
        {
            self.typo_dirty = true;
        }

        let any_box_layout_touch = scroll_axes_changed
            || overlay_changed
            || changes
                .touched
                .iter()
                .zip(&changes.effects)
                .any(|(&id, &fx)| {
                    !store.is_inline(id)
                        && (fx & nativeview_store::effect::LAYOUT != 0
                            || (fx & nativeview_store::effect::MEASURE != 0
                                && !store.is_inline_context_root(id)))
                });
        let para_status_changed = changes.touched.iter().any(|&id| {
            store.is_live(id)
                && !store.is_inline(id)
                && self
                    .nodes
                    .get(&id)
                    .is_some_and(|e| e.is_paragraph != store.is_inline_context_root(id))
        });
        let para_layout_dirty = !self.paragraphs.dirty_layout_paragraphs().is_empty();
        if box_topology_changed || any_box_layout_touch || para_layout_dirty || para_status_changed
        {
            self.layout_dirty = true;
        }

        for i in 0..self.paragraphs.dirty_layout_paragraphs().len() {
            let pid = self.paragraphs.dirty_layout_paragraphs()[i];
            self.mark_paragraph_dirty(pid);
        }

        let cb_tables_touched = changes.table(Transform::slot()).is_some()
            || changes.table(Accessibility::slot()).is_some();
        if changes.removed.is_empty()
            && !box_topology_changed
            && !any_box_layout_touch
            && !para_layout_dirty
            && !para_status_changed
            && !cb_tables_touched
            && self.paragraphs.box_to_inline_transitions().is_empty()
            && self.paragraphs.inline_to_box_transitions().is_empty()
        {
            return;
        }

        let epoch = self.next_sync_epoch();

        for &id in &changes.removed {
            if let Some(entry) = self.nodes.remove(&id) {
                if entry.deferred_stretch_host.is_some() {
                    self.deferred_stretch_count = self.deferred_stretch_count.saturating_sub(1);
                }
                entry.detach_and_free_node();
                self.layout_dirty = true;
            }
            self.computed_rects.remove(&id);
        }

        for i in 0..self.paragraphs.box_to_inline_transitions().len() {
            let id = self.paragraphs.box_to_inline_transitions()[i];
            if let Some(entry) = self.nodes.remove(&id) {
                if entry.deferred_stretch_host.is_some() {
                    self.deferred_stretch_count = self.deferred_stretch_count.saturating_sub(1);
                }
                entry.detach_and_free_node();
                self.layout_dirty = true;
            }
            self.computed_rects.remove(&id);
        }

        let fallback_w = self.last_pass.map_or(0.0, |(_, vw, _, _)| vw);
        for &id in &changes.created {
            if store.is_live(id)
                && !store.is_inline(id)
                && node_depth_within_limit(store, id).is_some()
            {
                let _ = self.ensure_node_with_state(store, id, epoch, interaction, fallback_w);
            }
        }
        for i in 0..self.paragraphs.inline_to_box_transitions().len() {
            let id = self.paragraphs.inline_to_box_transitions()[i];
            if store.is_live(id)
                && !store.is_inline(id)
                && node_depth_within_limit(store, id).is_some()
            {
                let _ = self.ensure_node_with_state(store, id, epoch, interaction, fallback_w);
                self.layout_dirty = true;
            }
        }
        for i in 0..self.paragraphs.inline_to_box_transitions().len() {
            let id = self.paragraphs.inline_to_box_transitions()[i];
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            if !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
                && node_depth_within_limit(store, id).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                self.sync_children_of_with_env(store, id, epoch, &env);
            }
            if let Some(parent) = store.parent(id)
                && store.is_live(parent)
                && !store.is_inline(parent)
                && !store.is_inline_context_root(parent)
                && node_depth_within_limit(store, parent).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                let _ = self.ensure_node_with_state(store, parent, epoch, interaction, fallback_w);
                self.sync_children_of_with_env(store, parent, epoch, &env);
            }
        }
        for &id in &changes.created {
            if store.is_live(id)
                && !store.is_inline(id)
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
                && node_depth_within_limit(store, id).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                self.sync_children_of_with_env(store, id, epoch, &env);
            }
        }

        for (&id, &fx) in changes.touched.iter().zip(&changes.effects) {
            let status_flip = self
                .nodes
                .get(&id)
                .is_some_and(|e| e.is_paragraph != store.is_inline_context_root(id));
            if (fx & layout_effect == 0 && !status_flip)
                || !store.is_live(id)
                || store.is_inline(id)
                || node_depth_within_limit(store, id).is_none()
            {
                continue;
            }
            let _ = self.ensure_node_with_state(store, id, epoch, interaction, fallback_w);
            if status_flip
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
                && node_depth_within_limit(store, id).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                self.sync_children_of_with_env(store, id, epoch, &env);
            }
        }

        if let Some(td) = changes.table(Scroll::slot()) {
            for &id in &td.detached {
                if store.is_live(id)
                    && !store.is_inline(id)
                    && node_depth_within_limit(store, id).is_some()
                {
                    let _ = self.ensure_node_with_state(store, id, epoch, interaction, fallback_w);
                }
            }
        }
        // Re-sync `alwaysFormsContainingBlock` only when `ListItem` or non-identity `Transform`
        // actually flips so continuous 120 Hz transform animations never dirty Yoga layout.
        for slot in [Transform::slot(), Accessibility::slot()] {
            if let Some(td) = changes.table(slot) {
                for &id in td.nodes.iter().chain(&td.detached) {
                    if !store.is_live(id) || store.is_inline(id) {
                        continue;
                    }
                    let next_cb = static_node_forms_containing_block(store, id);
                    if self.nodes.get(&id).is_some_and(|e| e.forms_cb != next_cb) {
                        self.sync_node_props(store, id, epoch);
                        self.resync_children_if_shrink_changed(store, id, epoch);
                        self.layout_dirty = true;
                    }
                }
            }
        }
        self.resync_table_delta_children(store, changes, Scroll::slot(), scroll_axes_mask, epoch);
        self.resync_table_delta_children(
            store,
            changes,
            Layout::slot(),
            (1u32 << Layout::FLEX_DIRECTION.word())
                | (1u32 << Layout::HEIGHT.word())
                | (1u32 << Layout::FLEX_BASIS.word())
                | (1u32 << Layout::FLEX_GROW.word())
                | (1u32 << Layout::ALIGN_ITEMS.word())
                | (1u32 << Layout::ALIGN_SELF.word())
                | (1u32 << Layout::FLEX_WRAP.word())
                | (1u32 << Layout::POSITION.word())
                | (1u32 << Layout::INSET_TOP.word())
                | (1u32 << Layout::INSET_BOTTOM.word()),
            epoch,
        );
        self.resync_table_delta_children(
            store,
            changes,
            Visual::slot(),
            (1u32 << Visual::OVERFLOW_X.word()) | (1u32 << Visual::OVERFLOW_Y.word()),
            epoch,
        );
        // Re-sort enclosing box parent children when `Layout::ORDER` or `DISPLAY` changes
        // (walking through any `display: contents` wrappers).
        if let Some(td) = changes.table(Layout::slot()) {
            let disp_mask = 1u32 << Layout::DISPLAY.word();
            let order_or_display_mask = (1u32 << Layout::ORDER.word()) | disp_mask;
            for (&id, display_changed) in td
                .nodes
                .iter()
                .zip(&td.masks)
                .filter_map(|(id, &m)| (m & order_or_display_mask != 0).then_some((id, m & disp_mask != 0)))
                .chain(td.detached.iter().map(|id| (id, true)))
            {
                if display_changed
                    && store.is_live(id)
                    && !store.is_inline(id)
                    && !store.is_inline_context_root(id)
                    && !store.children(id).is_empty()
                    && node_depth_within_limit(store, id).is_some_and(|d| d < MAX_TREE_DEPTH)
                {
                    let _ = self.ensure_node_with_state(store, id, epoch, interaction, fallback_w);
                    self.sync_children_of_with_env(store, id, 0, &env);
                    self.layout_dirty = true;
                }
                let mut cur = store.parent(id);
                let mut hops = 0usize;
                while let Some(p) = cur {
                    if hops >= MAX_TREE_DEPTH || !store.is_live(p) { break; }
                    hops += 1;
                    if !self.nodes.get(&p).is_some_and(|e| e.is_display_contents) {
                        if !store.is_inline(p)
                            && !store.is_inline_context_root(p)
                            && node_depth_within_limit(store, p).is_some_and(|d| d < MAX_TREE_DEPTH)
                        {
                            let _ = self.ensure_node_with_state(store, p, epoch, interaction, fallback_w);
                            self.sync_children_of_with_env(store, p, 0, &env);
                            self.layout_dirty = true;
                        }
                        break;
                    }
                    cur = store.parent(p).filter(|&gp| gp != p);
                }
            }
        }

        for &parent in &changes.children {
            if !store.is_live(parent) || store.is_inline(parent) {
                continue;
            }
            let Some(depth) = node_depth_within_limit(store, parent) else {
                continue;
            };
            let _ = self.ensure_node_with_state(store, parent, epoch, interaction, fallback_w);
            if depth < MAX_TREE_DEPTH && !store.is_inline_context_root(parent) {
                if !store.children(parent).is_empty() {
                    self.resync_children_if_shrink_changed(store, parent, epoch);
                }
                self.sync_children_of_with_env(store, parent, epoch, &env);
            }
        }
    }

    pub(crate) fn reconcile_clipped_placeholders_impl(&mut self, store: &NodeStore) {
        use nativeview_abi::{TextRunFlags, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS};
        let mut ordered_spans = core::mem::take(&mut self.ph_scratch.ordered_spans);
        ordered_spans.clear();
        for (si, span) in self.paragraphs.spans().iter().enumerate() {
            if (span.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) == 0 { continue; }
            let (mut depth, mut cur) = (0u16, store.parent(span.owner_node_id));
            while let Some(p) = cur {
                depth = depth.saturating_add(1);
                if depth as usize >= MAX_TREE_DEPTH { break; }
                cur = store.parent(p).filter(|&gp| gp != p);
            }
            ordered_spans.push((depth, si));
        }
        if ordered_spans.is_empty() {
            self.ph_scratch.ordered_spans = ordered_spans;
            return;
        }
        ordered_spans.sort_unstable_by_key(|&(d, _)| d);
        let mut stack = core::mem::take(&mut self.ph_scratch.trans_stack);
        let mut vis_ids = core::mem::take(&mut self.ph_scratch.vis_ids);
        let mut places = core::mem::take(&mut self.ph_scratch.places);
        let mut nested_places = core::mem::take(&mut self.ph_scratch.nested_places);
        let push_box_descendants = |parent: NodeId, out: &mut Vec<NodeId>, top_layer: &nativeview_layout::TopLayerIndex, nodes: &std::collections::HashMap<NodeId, crate::measure::YogaNodeEntry>| {
            if store.is_inline_context_root(parent) {
                store.for_each_box_child_rev(parent, |gc| {
                    if !top_layer.is_hoisted(gc) && !store.is_out_of_flow(gc) && !nodes.get(&gc).is_some_and(|e| e.is_hoisted_overlay) {
                        out.push(gc);
                    }
                });
            } else {
                for &gc in store.children(parent).iter().rev() {
                    if !store.is_inline(gc) && !top_layer.is_hoisted(gc) && !store.is_out_of_flow(gc) && !nodes.get(&gc).is_some_and(|e| e.is_hoisted_overlay) {
                        out.push(gc);
                    }
                }
            }
        };
        for &(_, si) in &ordered_spans {
            let pid = self.paragraphs.spans()[si].owner_node_id;
            let Some(&p_rect) = self.computed_rects.get(&pid) else { continue };
            let para_hidden = self.nodes.get(&pid).is_some_and(|e| e.committed_hidden || e.is_display_none);
            let visible = self.paragraphs.paragraph_runs_slice(pid);
            vis_ids.clear();
            if !para_hidden {
                for r in visible {
                    if r.run_flags.contains(TextRunFlags::PLACEHOLDER) { vis_ids.push(r.node_id); }
                }
                vis_ids.sort_unstable();
            }
            let (mut clipped_any, mut restored_any) = (false, false);
            stack.clear();
            store.for_each_box_child_rev(pid, |child| {
                if self.top_layer.is_hoisted(child) || store.is_out_of_flow(child)
                    || self.nodes.get(&child).is_some_and(|e| e.is_hoisted_overlay)
                { return; }
                let vis = !para_hidden && vis_ids.binary_search(&child).is_ok();
                if !vis { clipped_any = true; stack.push(child); }
                else if self.computed_rects.get(&child).is_none_or(|r| *r == LayoutRect::default()) { restored_any = true; }
            });
            if clipped_any {
                while let Some(nid) = stack.pop() {
                    self.computed_rects.insert(nid, LayoutRect::default());
                    push_box_descendants(nid, &mut stack, &self.top_layer, &self.nodes);
                }
            }
            let painted_view = self.paragraphs.paragraph_view(store, pid);
            let layout_view = self.paragraphs.layout_paragraph_view(store, pid);
            let truncated = matches!((&layout_view, &painted_view), (Some(lv), Some(pv)) if lv.runs != pv.runs || lv.run_count != pv.run_count);
            if restored_any || (!para_hidden && truncated) {
                let (pb_l, pb_t, content_w) = self.paragraphs.last_overflow_content_box(pid).unwrap_or_else(|| {
                    let (l, t, r) = self.nodes.get(&pid).map(|e| (e.content_insets.0, e.content_insets.1, e.content_insets.2)).unwrap_or_else(|| {
                        let cb_w = self.containing_block_width_laid_out(store, pid, self.last_pass.map_or(p_rect.width, |(_, vw, _, _)| vw), None);
                        let (l, t, r, _) = paragraph_content_insets_yoga(store, pid, cb_w, None);
                        (l, t, r)
                    });
                    (l, t, (p_rect.width - l - r).max(0.0))
                });
                if let Some(view) = painted_view.or(layout_view) {
                    places.clear();
                    let _ = self.text_measurer.layout_paragraph_placeholders(&view, Some(content_w), &mut places);
                    for pl in &places {
                        if vis_ids.binary_search(&pl.node_id).is_err() { continue; }
                        let (ml, mr, mt, mb) = widget_margins_yoga(store, pl.node_id, content_w);
                        let w_rect = LayoutRect {
                            x: p_rect.x + pb_l + pl.x + ml, y: p_rect.y + pb_t + pl.y + mt,
                            width: (pl.width - ml - mr).max(0.0), height: (pl.height - mt - mb).max(0.0),
                        };
                        let prev = self.computed_rects.insert(pl.node_id, w_rect);
                        if let Some(pr) = prev && pr != LayoutRect::default() {
                            let (dx, dy) = (w_rect.x - pr.x, w_rect.y - pr.y);
                            if dx != 0.0 || dy != 0.0 {
                                stack.clear();
                                push_box_descendants(pl.node_id, &mut stack, &self.top_layer, &self.nodes);
                                while let Some(nid) = stack.pop() {
                                    if let Some(r) = self.computed_rects.get_mut(&nid) && *r != LayoutRect::default() {
                                        r.x += dx; r.y += dy;
                                    }
                                    push_box_descendants(nid, &mut stack, &self.top_layer, &self.nodes);
                                }
                            }
                            continue;
                        }
                        self.rect_stack.clear();
                        stack.clear();
                        push_box_descendants(pl.node_id, &mut stack, &self.top_layer, &self.nodes);
                        for &gc in &stack { self.rect_stack.push((gc, w_rect.x, w_rect.y, 1, false)); }
                        while let Some((id, ox, oy, depth, ancestor_hidden)) = self.rect_stack.pop() {
                            if depth > MAX_TREE_DEPTH || store.is_inline(id) { continue; }
                            let Some(entry) = self.nodes.get(&id) else { continue };
                            let hidden = ancestor_hidden || entry.is_display_none;
                            let (r, cx, cy) = if hidden {
                                (LayoutRect::default(), ox, oy)
                            } else if entry.is_display_contents {
                                (LayoutRect { x: ox, y: oy, width: 0.0, height: 0.0 }, ox, oy)
                            } else {
                                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                                let raw = unsafe { nv_yg_node_get_layout_rect(entry.yg_node) };
                                let rr = LayoutRect { x: ox + raw.x, y: oy + raw.y, width: raw.width, height: raw.height };
                                (rr, rr.x, rr.y)
                            };
                            self.computed_rects.insert(id, r);
                            if depth < MAX_TREE_DEPTH && !store.is_inline_context_root(id) {
                                for &gc in store.children(id).iter().rev() {
                                    if !store.is_inline(gc) && !self.top_layer.is_hoisted(gc)
                                        && !store.is_out_of_flow(gc) && !self.nodes.get(&gc).is_some_and(|e| e.is_hoisted_overlay)
                                    { self.rect_stack.push((gc, cx, cy, depth + 1, hidden)); }
                                }
                            } else if depth < MAX_TREE_DEPTH && !hidden && self.paragraphs.has_placeholders(id)
                                && let Some(nv) = self.paragraphs.paragraph_view(store, id).or_else(|| self.paragraphs.layout_paragraph_view(store, id))
                            {
                                let (npl, npt, ncw) = self.paragraphs.last_overflow_content_box(id).unwrap_or_else(|| {
                                    let (l, t, r_in) = self.nodes.get(&id).map(|e| (e.content_insets.0, e.content_insets.1, e.content_insets.2)).unwrap_or_else(|| {
                                        let cb_w = self.containing_block_width_laid_out(store, id, self.last_pass.map_or(r.width, |(_, vw, _, _)| vw), None);
                                        let (l, t, r_in, _) = paragraph_content_insets_yoga(store, id, cb_w, None);
                                        (l, t, r_in)
                                    });
                                    (l, t, (r.width - l - r_in).max(0.0))
                                });
                                nested_places.clear();
                                let _ = self.text_measurer.layout_paragraph_placeholders(&nv, Some(ncw), &mut nested_places);
                                for npl_item in &nested_places {
                                    let wid = npl_item.node_id;
                                    if !store.is_live(wid) || self.top_layer.is_hoisted(wid) || self.nodes.get(&wid).is_some_and(|e| e.is_hoisted_overlay) { continue; }
                                    let (nml, nmr, nmt, nmb) = widget_margins_yoga(store, wid, ncw);
                                    let nr = LayoutRect {
                                        x: r.x + npl + npl_item.x + nml, y: r.y + npt + npl_item.y + nmt,
                                        width: (npl_item.width - nml - nmr).max(0.0), height: (npl_item.height - nmt - nmb).max(0.0),
                                    };
                                    self.computed_rects.insert(wid, nr);
                                    stack.clear();
                                    push_box_descendants(wid, &mut stack, &self.top_layer, &self.nodes);
                                    for &gc in &stack { self.rect_stack.push((gc, nr.x, nr.y, depth + 2, false)); }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.ph_scratch.ordered_spans = ordered_spans;
        self.ph_scratch.trans_stack = stack;
        self.ph_scratch.vis_ids = vis_ids;
        self.ph_scratch.places = places;
        self.ph_scratch.nested_places = nested_places;
    }

    /// Re-evaluates active state insets and base percentage padding against laid-out containing-block content widths.
    pub(crate) fn refresh_active_state_insets_after_layout(
        &mut self, store: &NodeStore, viewport_w: f32, interaction: Option<&InteractionTracker>,
    ) -> bool {
        let mut cands = core::mem::take(&mut self.ph_scratch.avail_chain);
        cands.clear();
        for (&id, entry) in &self.nodes {
            if !store.is_live(id) { continue; }
            let has_base_pct = entry.state_insets.is_none()
                && store.try_row::<Layout>(id).is_some_and(|l| {
                    l.padding_left().is_percent() || l.padding_right().is_percent()
                        || l.padding_top().is_percent() || l.padding_bottom().is_percent()
                });
            if (interaction.is_some() && entry.state_insets.is_some()) || has_base_pct {
                cands.push(id);
            }
        }
        if cands.is_empty() { self.ph_scratch.avail_chain = cands; return false; }
        let cascade = nativeview_layout::StyleCascade {
            responsive: &nativeview_layout::NoResponsivePatches, interaction, inert: None,
        };
        let mut dirty = core::mem::take(&mut self.ph_scratch.wids);
        dirty.clear();
        for &id in &cands {
            let basis = self.containing_block_width_laid_out(store, id, viewport_w, interaction);
            let next = cascade.paragraph_content_insets(store, id, basis);
            if let Some(entry) = self.nodes.get_mut(&id) {
                if entry.state_insets.is_some() {
                    if entry.state_insets != Some(next) { entry.state_insets = Some(next); dirty.push(id); }
                } else if entry.resolved_pct_insets != Some(next) {
                    entry.resolved_pct_insets = Some(next);
                    entry.content_insets = next;
                    dirty.push(id);
                }
            }
        }
        let changed = !dirty.is_empty();
        for &id in &dirty { self.sync_node_props(store, id, 0); self.mark_paragraph_dirty(id); }
        (self.ph_scratch.avail_chain, self.ph_scratch.wids) = (cands, dirty);
        changed
    }
}
