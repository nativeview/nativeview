//! Incremental `ChangeSet` delta synchronization for [`YogaLayoutEngine`].

use nativeview_engine::InteractionTracker;
use nativeview_layout::{InheritedText, MAX_TREE_DEPTH};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{
    Accessibility, DebugId, Layout, Overlay, Responsive, Scroll, Transform, Typography, Visual,
};

use crate::measure::node_depth_within_limit;
use crate::real::YogaLayoutEngine;
use crate::responsive::display_env_of;
use crate::sizing::{
    YogaLayoutCtx, preserve_scroll_child_intrinsic_size, static_node_forms_containing_block,
};
use crate::sizing_ratio::{child_pct_height_state, stretches_over_ratio};
use crate::width_sizing::{child_pct_width_state, child_post_width_flags};

impl YogaLayoutEngine {
    fn resync_table_delta_children(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        slot: TableSlot,
        word_mask: u32,
        epoch: u32,
        interaction: Option<&InteractionTracker>,
    ) {
        let Some(td) = changes.table(slot) else { return };
        for id in td.nodes.iter().zip(&td.masks)
            .filter_map(|(&id, &m)| (m & word_mask != 0).then_some(id))
            .chain(td.detached.iter().copied())
        {
            if store.is_live(id) && !store.is_inline(id) && !store.is_inline_context_root(id) && !store.children(id).is_empty() {
                self.resync_children_if_shrink_changed(store, id, epoch, interaction);
            }
        }
    }

    pub(crate) fn resync_children_if_shrink_changed(
        &mut self,
        store: &NodeStore,
        parent: NodeId,
        epoch: u32,
        interaction: Option<&InteractionTracker>,
    ) {
        let mut stack = core::mem::take(&mut self.sync_stack);
        stack.clear();
        for &cid in store.children(parent) {
            stack.push((cid, 1, true));
        }
        let hook_mask = self.measure_hooks.registered_mask();
        while let Some((cid, depth, is_direct)) = stack.pop() {
            if depth > MAX_TREE_DEPTH || !store.is_live(cid) || store.is_inline(cid) { continue; }
            let Some(entry) = self.nodes.get(&cid) else { continue };
            if entry.is_display_contents {
                for &gc in store.children(cid) { stack.push((gc, depth + 1, is_direct)); }
                continue;
            }
            let ctx = YogaLayoutCtx {
                store,
                top_layer: &self.top_layer,
                resp: &self.resp,
                interaction,
                active_root: self.active_root,
                root_width_is_fit_content: self.root_width_is_fit_content,
            };
            let shrink_flip = is_direct
                && preserve_scroll_child_intrinsic_size(store, &self.top_layer, cid) != entry.shrink_preserved;
            let (next_indef, next_host) = child_pct_height_state(
                &ctx, cid, entry.is_hoisted_overlay, hook_mask,
            );
            let (next_w_def, next_w_host) = child_pct_width_state(
                &ctx, cid, entry.is_hoisted_overlay, hook_mask,
            );
            let (next_def_calc, next_ar_dep, next_ar_flex) =
                child_post_width_flags(&ctx, cid, entry.is_hoisted_overlay, hook_mask, next_w_host);
            let pct_h_flip = entry.pct_height_indefinite != next_indef
                || entry.deferred_stretch_host != next_host
                || entry.pct_width_deferred != next_w_def
                || entry.deferred_width_host != next_w_host
                || entry.definite_pct_calc != next_def_calc
                || entry.ar_pct_cb_dep != next_ar_dep
                || entry.ar_flex_resync != next_ar_flex
                || entry.ratio_stretched != stretches_over_ratio(&ctx, cid, hook_mask);
            if (shrink_flip || pct_h_flip) && (epoch == 0 || entry.synced_epoch != epoch) {
                self.sync_node_props_with_interaction(store, cid, epoch, interaction);
                self.layout_dirty = true;
            }
            if !store.is_inline_context_root(cid) && depth < MAX_TREE_DEPTH {
                let shields_subtree = !store.has::<Responsive>(cid)
                    && store.try_row::<Layout>(cid).is_some_and(|l| {
                        l.width().is_points()
                            && l.width().value().is_finite()
                            && l.height().is_points()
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
        let responsive_touched = changes.table(Responsive::slot()).is_some();
        let container_flag_touched = changes.table(Layout::slot()).is_some()
            || !changes.created.is_empty()
            || !changes.removed.is_empty();
        if responsive_touched || container_flag_touched {
            self.resp.counts_dirty = true;
        }
        if responsive_touched {
            self.resp.media_signature_dirty = true;
            self.resp.media_props_dirty = true;
            self.resp.para_last_env_hash.reset_all();
            self.typo_dirty = true;
            self.layout_dirty = true;
        }
        if responsive_touched
            || (self.has_in_tree_anchors && changes.table(DebugId::slot()).is_some())
        {
            self.has_in_tree_anchors = self.has_live_in_tree_anchors(store);
            self.layout_dirty = true;
        }
        if self.resp.counts_dirty && self.resp.rebuild_counts(store) {
            self.typo_dirty = true;
            self.layout_dirty = true;
            self.top_layer.invalidate();
        }
        let env = display_env_of(&self.resp, interaction);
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

        if self.resp.active() {
            let scopes = &self.resp.container_scopes;
            let records = &self.resp.container_records;
            let lookup = |n: NodeId| {
                nativeview_layout::responsive::scope::committed_container_scope(scopes, n)
            };
            let resp_env = nativeview_layout::ResponsiveTextEnv::new(
                &self.resp.media_env,
                &lookup,
                Some(records),
            );
            self.paragraphs.sync_changes(
                store,
                changes,
                InheritedText {
                    text: &self.resolved_text,
                    rtl: &self.resolved_rtl,
                    responsive: Some(resp_env),
                },
                interaction,
                self.typo_dirty,
            );
        } else {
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
        }
        if !self.paragraphs.box_to_inline_transitions().is_empty()
            || !self.paragraphs.inline_to_box_transitions().is_empty()
        {
            self.typo_dirty = true;
        }

        let any_box_layout_touch = scroll_axes_changed
            || overlay_changed
            || responsive_touched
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
            let idx = id.index();
            self.resp.container_records.clear_slot(idx);
            self.resp.container_scopes.clear_slot(idx);
            self.resp.para_last_env_hash.clear_slot(idx);
            if idx < self.indef_row_leaves.len() {
                self.indef_row_leaves[idx] = 0;
            }
            if let Some(entry) = self.nodes.remove(&id) {
                if entry.deferred_stretch_host.is_some() {
                    self.deferred_stretch_count = self.deferred_stretch_count.saturating_sub(1);
                }
                if entry.deferred_width_host.is_some() {
                    self.deferred_width_count = self.deferred_width_count.saturating_sub(1);
                }
                if entry.definite_pct_calc || entry.ar_pct_cb_dep || entry.ar_flex_resync {
                    self.post_width_resync_count = self.post_width_resync_count.saturating_sub(1);
                }
                entry.detach_and_free_node();
                self.layout_dirty = true;
            }
            self.computed_rects.remove(&id);
        }

        for i in 0..self.paragraphs.box_to_inline_transitions().len() {
            let id = self.paragraphs.box_to_inline_transitions()[i];
            let idx = id.index();
            if idx < self.indef_row_leaves.len() {
                self.indef_row_leaves[idx] = 0;
            }
            if let Some(entry) = self.nodes.remove(&id) {
                if entry.deferred_stretch_host.is_some() {
                    self.deferred_stretch_count = self.deferred_stretch_count.saturating_sub(1);
                }
                if entry.deferred_width_host.is_some() {
                    self.deferred_width_count = self.deferred_width_count.saturating_sub(1);
                }
                if entry.definite_pct_calc || entry.ar_pct_cb_dep || entry.ar_flex_resync {
                    self.post_width_resync_count = self.post_width_resync_count.saturating_sub(1);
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
                self.sync_children_of(store, id, epoch, interaction);
            }
            if let Some(parent) = store.parent(id)
                && store.is_live(parent)
                && !store.is_inline(parent)
                && !store.is_inline_context_root(parent)
                && node_depth_within_limit(store, parent).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                let _ = self.ensure_node_with_state(store, parent, epoch, interaction, fallback_w);
                self.sync_children_of(store, parent, epoch, interaction);
            }
        }
        for &id in &changes.created {
            if store.is_live(id)
                && !store.is_inline(id)
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
                && node_depth_within_limit(store, id).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                self.sync_children_of(store, id, epoch, interaction);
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
                self.sync_children_of(store, id, epoch, interaction);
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
        if let Some(td) = changes.table(Responsive::slot()) {
            for &id in &td.detached {
                if store.is_live(id)
                    && !store.is_inline(id)
                    && node_depth_within_limit(store, id).is_some()
                {
                    let _ = self.ensure_node_with_state(store, id, epoch, interaction, fallback_w);
                }
            }
            for &id in td.nodes.iter().chain(&td.detached) {
                if store.is_live(id)
                    && !store.is_inline(id)
                    && !store.is_inline_context_root(id)
                    && !store.children(id).is_empty()
                {
                    self.resync_children_if_shrink_changed(store, id, epoch, interaction);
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
                        self.sync_node_props_with_interaction(store, id, epoch, interaction);
                        self.resync_children_if_shrink_changed(store, id, epoch, interaction);
                        self.layout_dirty = true;
                    }
                }
            }
        }
        self.resync_table_delta_children(
            store, changes, Scroll::slot(), scroll_axes_mask, epoch, interaction,
        );
        self.resync_table_delta_children(
            store,
            changes,
            Layout::slot(),
            (1u32 << Layout::DISPLAY.word())
                | (1u32 << Layout::FLEX_DIRECTION.word())
                | (1u32 << Layout::WIDTH.word())
                | (1u32 << Layout::MIN_WIDTH.word())
                | (1u32 << Layout::MAX_WIDTH.word())
                | (1u32 << Layout::HEIGHT.word())
                | (1u32 << Layout::FLEX_BASIS.word())
                | (1u32 << Layout::FLEX_GROW.word())
                | (1u32 << Layout::FLEX_SHRINK.word())
                | (1u32 << Layout::ALIGN_ITEMS.word())
                | (1u32 << Layout::ALIGN_SELF.word())
                | (1u32 << Layout::FLEX_WRAP.word())
                | (1u32 << Layout::POSITION.word())
                | (1u32 << Layout::INSET_TOP.word())
                | (1u32 << Layout::INSET_BOTTOM.word())
                | (1u32 << Layout::INSET_LEFT.word())
                | (1u32 << Layout::INSET_RIGHT.word())
                | (1u32 << Layout::MARGIN_LEFT.word())
                | (1u32 << Layout::MARGIN_RIGHT.word()),
            epoch,
            interaction,
        );
        self.resync_table_delta_children(
            store,
            changes,
            Visual::slot(),
            (1u32 << Visual::OVERFLOW_X.word()) | (1u32 << Visual::OVERFLOW_Y.word()),
            epoch,
            interaction,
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
                    self.sync_children_of(store, id, 0, interaction);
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
                            self.sync_children_of(store, p, 0, interaction);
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
                    self.resync_children_if_shrink_changed(store, parent, epoch, interaction);
                }
                self.sync_children_of(store, parent, epoch, interaction);
            }
        }
    }
}
