//! Incremental `ChangeSet` delta synchronization for [`YogaLayoutEngine`].

use nativeview_engine::InteractionTracker;
use nativeview_layout::{InheritedText, MAX_TREE_DEPTH};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{
    Accessibility, DebugId, Layout, Overlay, Responsive, Scroll, Transform, Typography, Visual,
};

use crate::measure::{node_depth_within_limit, preserve_scroll_child_intrinsic_size};
use crate::real::YogaLayoutEngine;

impl YogaLayoutEngine {
    fn resync_table_delta_children(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        slot: TableSlot,
        word_mask: u32,
        epoch: u32,
    ) {
        let Some(td) = changes.table(slot) else {
            return;
        };
        for (&id, &m) in td.nodes.iter().zip(&td.masks) {
            if m & word_mask != 0
                && store.is_live(id)
                && !store.is_inline(id)
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
            {
                self.resync_children_if_shrink_changed(store, id, epoch);
            }
        }
        for &id in &td.detached {
            if store.is_live(id)
                && !store.is_inline(id)
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
            {
                self.resync_children_if_shrink_changed(store, id, epoch);
            }
        }
    }

    fn resync_children_if_shrink_changed(&mut self, store: &NodeStore, parent: NodeId, epoch: u32) {
        for &cid in store.children(parent) {
            if store.is_inline(cid) {
                continue;
            }
            let Some(entry) = self.nodes.get(&cid) else {
                continue;
            };
            if epoch != 0 && entry.synced_epoch == epoch {
                continue;
            }
            if preserve_scroll_child_intrinsic_size(store, &self.top_layer, cid)
                != entry.shrink_preserved
            {
                self.sync_node_props(store, cid, epoch);
            }
        }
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
        // Committed `StyleRules` edits on a node in an active pseudo-state re-resolve its display.
        if let (Some(interaction), Some(td)) = (interaction, changes.table(Responsive::slot())) {
            for &id in td.nodes.iter().chain(&td.detached) {
                let _ = self.refresh_state_display(store, id, interaction);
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
                entry.detach_and_free_node();
                self.layout_dirty = true;
            }
            self.computed_rects.remove(&id);
        }

        for i in 0..self.paragraphs.box_to_inline_transitions().len() {
            let id = self.paragraphs.box_to_inline_transitions()[i];
            if let Some(entry) = self.nodes.remove(&id) {
                entry.detach_and_free_node();
                self.layout_dirty = true;
            }
            self.computed_rects.remove(&id);
        }

        for &id in &changes.created {
            if store.is_live(id)
                && !store.is_inline(id)
                && node_depth_within_limit(store, id).is_some()
            {
                let _ = self.ensure_node(store, id, epoch);
            }
        }
        for i in 0..self.paragraphs.inline_to_box_transitions().len() {
            let id = self.paragraphs.inline_to_box_transitions()[i];
            if store.is_live(id)
                && !store.is_inline(id)
                && node_depth_within_limit(store, id).is_some()
            {
                let _ = self.ensure_node(store, id, epoch);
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
                self.sync_children_of(store, id, epoch);
            }
            if let Some(parent) = store.parent(id)
                && store.is_live(parent)
                && !store.is_inline(parent)
                && !store.is_inline_context_root(parent)
                && node_depth_within_limit(store, parent).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                let _ = self.ensure_node(store, parent, epoch);
                self.sync_children_of(store, parent, epoch);
            }
        }
        for &id in &changes.created {
            if store.is_live(id)
                && !store.is_inline(id)
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
                && node_depth_within_limit(store, id).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                self.sync_children_of(store, id, epoch);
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
            let _ = self.ensure_node(store, id, epoch);
            if status_flip
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
                && node_depth_within_limit(store, id).is_some_and(|d| d < MAX_TREE_DEPTH)
            {
                self.sync_children_of(store, id, epoch);
            }
        }

        if let Some(td) = changes.table(Scroll::slot()) {
            for &id in &td.detached {
                if store.is_live(id)
                    && !store.is_inline(id)
                    && node_depth_within_limit(store, id).is_some()
                {
                    let _ = self.ensure_node(store, id, epoch);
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
                    let next_cb = super::static_node_forms_containing_block(store, id);
                    if self.nodes.get(&id).is_some_and(|e| e.forms_cb != next_cb) {
                        self.sync_node_props(store, id, epoch);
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
            1u32 << Layout::FLEX_DIRECTION.word(),
            epoch,
        );
        self.resync_table_delta_children(
            store,
            changes,
            Visual::slot(),
            (1u32 << Visual::OVERFLOW_X.word()) | (1u32 << Visual::OVERFLOW_Y.word()),
            epoch,
        );

        for &parent in &changes.children {
            if !store.is_live(parent) || store.is_inline(parent) {
                continue;
            }
            let Some(depth) = node_depth_within_limit(store, parent) else {
                continue;
            };
            let _ = self.ensure_node(store, parent, epoch);
            if depth < MAX_TREE_DEPTH && !store.is_inline_context_root(parent) {
                if !store.children(parent).is_empty() {
                    self.resync_children_if_shrink_changed(store, parent, epoch);
                }
                self.sync_children_of(store, parent, epoch);
            }
        }
    }
}
