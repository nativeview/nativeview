//! Incremental `ChangeSet` synchronization, Yoga node sync, and box-tree typography propagation
//! for [`YogaLayoutEngine`].

use nve_engine::InteractionTracker;
use nve_layout::{MAX_TREE_DEPTH, ResolvedTextStyle, resolve_inherited_text};
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable, TableSlot};
use nve_tables::tables::{
    Direction, Layout, Overlay, Scroll, TextInput, Typography, Visual, is_display_contents,
    is_node_display_none, is_open_overlay, is_overlay_effectively_open,
};

use crate::ffi::{
    NveYogaLayoutExt, NveYogaLayoutProps, nve_yg_node_apply_layout, nve_yg_node_apply_layout_ext,
    nve_yg_node_mark_dirty, nve_yg_node_new_with_config, nve_yg_node_set_children,
};
use crate::measure::{
    YogaNodeEntry, node_depth_within_limit, preserve_scroll_child_intrinsic_size,
};
use crate::real::YogaLayoutEngine;

impl YogaLayoutEngine {
    pub(crate) fn ensure_inherit_capacity(&mut self, cap: usize) {
        if self.resolved_text.len() < cap {
            self.resolved_text.resize(cap, ResolvedTextStyle::default());
            self.resolved_rtl.resize(cap, false);
        }
    }

    pub(crate) fn next_sync_epoch(&mut self) -> u32 {
        self.sync_epoch = self.sync_epoch.wrapping_add(1);
        if self.sync_epoch == 0 {
            for entry in self.nodes.values_mut() {
                entry.synced_epoch = 0;
                entry.children_synced_epoch = 0;
            }
            self.sync_epoch = 1;
        }
        self.sync_epoch
    }

    pub(crate) fn ensure_node(&mut self, store: &NodeStore, id: NodeId, epoch: u32) -> bool {
        if store.is_inline(id) {
            return false;
        }
        if let Some(entry) = self.nodes.get(&id) {
            if epoch != 0 && entry.synced_epoch == epoch {
                return true;
            }
        } else {
            // SAFETY: `self.config` is a live `YGConfigRef` owned by `self`.
            let yg_node = unsafe { nve_yg_node_new_with_config(self.config) };
            if yg_node.is_null() {
                self.layout_dirty = true;
                return false;
            }
            self.nodes.insert(id, YogaNodeEntry::new(yg_node));
        }
        self.sync_node_props(store, id, epoch);
        true
    }

    pub(crate) fn sync_node_props(&mut self, store: &NodeStore, id: NodeId, epoch: u32) {
        if store.is_inline(id) {
            return;
        }
        let Some(entry) = self.nodes.get_mut(&id) else {
            return;
        };
        let hidden_node = nve_tables::tables::is_hidden_text_input(store, id)
            || nve_tables::tables::is_closed_overlay(store, id);
        let hoisted_overlay = !self.dry_run
            && id != self.active_root
            && is_overlay_effectively_open(store, id)
            && !is_display_contents(store, id);
        entry.is_hoisted_overlay = hoisted_overlay;
        let layout = store.try_row::<Layout>(id);
        let visual = store.try_row::<Visual>(id);
        let mut props = if let Some(ref l) = layout {
            NveYogaLayoutProps::from_store_layout(l)
        } else {
            NveYogaLayoutProps {
                flex_shrink: 1.0,
                ..Default::default()
            }
        };
        let preserve = !hoisted_overlay && preserve_scroll_child_intrinsic_size(store, id);
        entry.shrink_preserved = preserve;
        if props.flex_shrink > 0.0 && preserve {
            props.flex_shrink = 0.0;
        }
        let mut ext = NveYogaLayoutExt::from_store(layout.as_ref(), visual.as_ref());
        if hidden_node {
            ext.display = 1;
        } else if hoisted_overlay {
            ext.position_mode = 1;
        }
        // SAFETY: `entry.yg_node` is a valid Yoga node owned by `self.nodes`.
        unsafe {
            nve_yg_node_apply_layout(entry.yg_node, &props);
            nve_yg_node_apply_layout_ext(entry.yg_node, &ext);
        }

        let is_para = store.is_inline_context_root(id);
        if is_para {
            if !entry.is_paragraph {
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nve_yg_node_set_children(entry.yg_node, std::ptr::null(), 0) };
                entry.is_paragraph = true;
            }
            if !entry.measure_attached {
                entry.attach_measure_hook(id);
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nve_yg_node_mark_dirty(entry.yg_node) };
            }
        } else if entry.is_paragraph || entry.measure_hook.is_some() {
            entry.is_paragraph = false;
            entry.detach_and_free_measure_state();
        }
        if epoch != 0 {
            entry.synced_epoch = epoch;
        }
    }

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
            if preserve_scroll_child_intrinsic_size(store, cid) != entry.shrink_preserved {
                self.sync_node_props(store, cid, epoch);
            }
        }
    }

    /// Propagates inherited `Typography` + `Direction` from `root` down the box tree (stopping at
    /// paragraph roots) into [`ParagraphStore`].
    pub(crate) fn propagate_typography(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        if !self.typo_dirty {
            return;
        }
        self.typo_dirty = false;
        self.ensure_inherit_capacity(store.capacity());
        self.typo_stack.clear();
        self.typo_stack
            .push((root, false, ResolvedTextStyle::default(), 0));

        while let Some((id, parent_rtl, parent_text, depth)) = self.typo_stack.pop() {
            if depth > MAX_TREE_DEPTH || !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let rtl = if let Some(l) = store.try_row::<Layout>(id) {
                match l.direction() {
                    Direction::Inherit => parent_rtl,
                    Direction::Ltr => false,
                    Direction::Rtl => true,
                }
            } else {
                parent_rtl
            };
            let text = resolve_inherited_text(store, id, parent_text);
            self.resolved_rtl[idx] = rtl;
            self.resolved_text[idx] = text;

            if store.is_inline_context_root(id) {
                let (layout_changed, _) = self.paragraphs.sync_inherited_paragraph(
                    store,
                    id,
                    parent_text,
                    parent_rtl,
                    interaction,
                );
                if layout_changed {
                    self.mark_paragraph_dirty(id);
                }
                continue;
            }
            if depth < MAX_TREE_DEPTH {
                for &child in store.children(id).iter().rev() {
                    self.typo_stack.push((child, rtl, text, depth + 1));
                }
            }
        }
    }

    #[inline]
    fn exclude_overlay_from_dom_parent(&self, store: &NodeStore, cid: NodeId) -> bool {
        cid != self.active_root
            && is_overlay_effectively_open(store, cid)
            && !is_display_contents(store, cid)
    }

    pub(crate) fn sync_children_of(&mut self, store: &NodeStore, parent: NodeId, epoch: u32) {
        if store.is_inline(parent) {
            return;
        }
        let Some((parent_yg, already_synced)) = self
            .nodes
            .get(&parent)
            .map(|e| (e.yg_node, epoch != 0 && e.children_synced_epoch == epoch))
        else {
            return;
        };
        if already_synced {
            return;
        }
        self.child_scratch.clear();
        let mut attached_ids: Vec<NodeId> = Vec::new();
        let is_para = store.is_inline_context_root(parent);
        if !is_para {
            for &cid in store.children(parent) {
                if !store.is_inline(cid)
                    && !self.exclude_overlay_from_dom_parent(store, cid)
                    && let Some(child_entry) = self.nodes.get(&cid)
                {
                    self.child_scratch.push(child_entry.yg_node);
                    attached_ids.push(cid);
                }
            }
            if !self.dry_run && parent == self.active_root && !self.hoisted_overlays.is_empty() {
                for &ov in &self.hoisted_overlays {
                    if let Some(child_entry) = self.nodes.get(&ov) {
                        self.child_scratch.push(child_entry.yg_node);
                        attached_ids.push(ov);
                    }
                }
            }
        }
        for &cid in &attached_ids {
            if let Some(ce) = self.nodes.get_mut(&cid) {
                ce.yoga_parent = Some(parent);
            }
        }
        let has_children = !self.child_scratch.is_empty();
        // SAFETY: `parent_yg` and every handle in `self.child_scratch` are live owned Yoga nodes.
        unsafe {
            nve_yg_node_set_children(
                parent_yg,
                self.child_scratch.as_ptr(),
                self.child_scratch.len(),
            );
        }
        if let Some(entry) = self.nodes.get_mut(&parent) {
            if epoch != 0 {
                entry.children_synced_epoch = epoch;
            }
            if has_children {
                entry.measure_attached = false;
            } else if is_para && !entry.measure_attached {
                entry.is_paragraph = true;
                entry.attach_measure_hook(parent);
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nve_yg_node_mark_dirty(entry.yg_node) };
                self.typo_dirty = true;
            }
        }
    }

    /// Reconciles hoisted open overlays onto `root`, detaching transitioning overlays from their
    /// old Yoga parent before re-attaching them to satisfy Yoga's `getOwner() == nullptr` rule.
    pub(crate) fn reconcile_hoisted_overlays(&mut self, store: &NodeStore, root: NodeId) {
        if self.dry_run {
            return;
        }
        let has_overlays = store
            .table_storage(Overlay::slot())
            .is_some_and(|s| s.row_count > 0);
        if !has_overlays && self.hoisted_overlays.is_empty() {
            return;
        }
        let mut next_hoisted: Vec<NodeId> = Vec::new();
        if has_overlays && store.is_live(root) && !is_node_display_none(store, root) {
            let mut stack: Vec<(NodeId, usize)> = vec![(root, 0)];
            while let Some((id, depth)) = stack.pop() {
                if depth > MAX_TREE_DEPTH
                    || !store.is_live(id)
                    || store.is_inline(id)
                    || is_node_display_none(store, id)
                {
                    continue;
                }
                if id != root && !is_display_contents(store, id) && is_open_overlay(store, id) {
                    next_hoisted.push(id);
                }
                if depth < MAX_TREE_DEPTH && !store.is_inline_context_root(id) {
                    for &c in store.children(id).iter().rev() {
                        if !store.is_inline(c) {
                            stack.push((c, depth + 1));
                        }
                    }
                }
            }
        }
        let props_stale = next_hoisted.iter().any(|id| {
            self.nodes
                .get(id)
                .is_none_or(|e| !e.is_hoisted_overlay || e.yoga_parent != Some(root))
        });
        if next_hoisted == self.hoisted_overlays && !props_stale {
            return;
        }
        let prev_hoisted = std::mem::take(&mut self.hoisted_overlays);
        // Step 1: Detach transitioning overlays from their old Yoga parent before re-parenting.
        let mut parents_to_resync: Vec<NodeId> = Vec::new();
        let push_unique = |list: &mut Vec<NodeId>, p: NodeId| {
            if !list.contains(&p) {
                list.push(p);
            }
        };
        for &ov in &prev_hoisted {
            if !next_hoisted.contains(&ov) {
                if let Some(old_p) = self.nodes.get(&ov).and_then(|e| e.yoga_parent) {
                    push_unique(&mut parents_to_resync, old_p);
                }
                if let Some(e) = self.nodes.get_mut(&ov) {
                    e.yoga_parent = None;
                }
                if store.is_live(ov) {
                    self.sync_node_props(store, ov, 0);
                    if let Some(dp) = store.parent(ov) {
                        push_unique(&mut parents_to_resync, dp);
                    }
                }
            }
        }
        for &ov in &next_hoisted {
            let _ = self.ensure_node(store, ov, 0);
            if let Some(old_p) = self.nodes.get(&ov).and_then(|e| e.yoga_parent)
                && old_p != root
            {
                push_unique(&mut parents_to_resync, old_p);
            }
            if let Some(dp) = store.parent(ov)
                && dp != root
            {
                push_unique(&mut parents_to_resync, dp);
            }
            self.sync_node_props(store, ov, 0);
        }
        // Step 2: Resync old non-root DOM parents first (removes newly-hoisted overlays from them).
        for &p in &parents_to_resync {
            if p != root && store.is_live(p) {
                self.sync_children_of(store, p, 0);
            }
        }
        // Step 3: Commit `next_hoisted` and resync `root` last so hoisted overlays attach cleanly.
        self.hoisted_overlays = next_hoisted;
        if store.is_live(root) {
            self.sync_children_of(store, root, 0);
        }
        self.layout_dirty = true;
    }

    /// Iteratively seeds `root` and all live box descendants up to [`MAX_TREE_DEPTH`].
    pub(crate) fn sync_subtree_if_unseen(&mut self, store: &NodeStore, root: NodeId) {
        let epoch = self.next_sync_epoch();
        self.sync_stack.clear();
        self.sync_stack.push((root, 0, false));
        while let Some((id, depth, children_pushed)) = self.sync_stack.pop() {
            if depth > MAX_TREE_DEPTH || !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            if children_pushed {
                self.sync_children_of(store, id, epoch);
                continue;
            }
            if !self.ensure_node(store, id, epoch) {
                continue;
            }
            if store.is_inline_context_root(id) {
                continue;
            }
            let children = store.children(id);
            if !children.is_empty() && depth < MAX_TREE_DEPTH {
                self.sync_stack.push((id, depth, true));
                for &child in children.iter().rev() {
                    if !store.is_inline(child) {
                        self.sync_stack.push((child, depth + 1, false));
                    }
                }
            } else {
                self.sync_children_of(store, id, epoch);
            }
        }
    }

    pub(crate) fn mark_paragraph_dirty(&mut self, pid: NodeId) {
        if let Some(entry) = self.nodes.get(&pid)
            && entry.measure_attached
        {
            self.layout_dirty = true;
            // SAFETY: `entry.yg_node` is a live owned Yoga node.
            unsafe { nve_yg_node_mark_dirty(entry.yg_node) };
        }
    }

    pub(crate) fn sync_changes_impl(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        self.ensure_inherit_capacity(store.capacity());
        let layout_effect = nve_store::effect::LAYOUT | nve_store::effect::MEASURE;
        let box_typo_changed = changes.table(Typography::slot()).is_some_and(|td| {
            td.nodes
                .iter()
                .chain(&td.detached)
                .any(|&id| !store.is_inline(id))
        });
        let dir_mask = 1u32 << Layout::DIRECTION.word();
        let box_dir_changed = changes.table(Layout::slot()).is_some_and(|td| {
            td.detached.iter().any(|&id| !store.is_inline(id))
                || td
                    .nodes
                    .iter()
                    .zip(&td.masks)
                    .any(|(&id, &m)| (m & dir_mask != 0) && !store.is_inline(id))
        });
        let scroll_axes_mask = 1u32 << Scroll::AXES.word();
        let scroll_axes_changed = changes.table(Scroll::slot()).is_some_and(|td| {
            !td.detached.is_empty() || td.masks.iter().any(|&m| m & scroll_axes_mask != 0)
        });
        let has_overlays = !self.hoisted_overlays.is_empty()
            || store
                .table_storage(Overlay::slot())
                .is_some_and(|s| s.row_count > 0);
        let overlay_changed = changes.table(Overlay::slot()).is_some()
            || (has_overlays
                && (changes.table(Layout::slot()).is_some_and(|td| {
                    let display_mask = 1u32 << Layout::DISPLAY.word();
                    !td.detached.is_empty() || td.masks.iter().any(|&m| m & display_mask != 0)
                }) || changes.table(TextInput::slot()).is_some_and(|td| {
                    let kind_mask = 1u32 << TextInput::INPUT_KIND.word();
                    !td.detached.is_empty() || td.masks.iter().any(|&m| m & kind_mask != 0)
                })));
        let box_topology_changed = changes.created.iter().any(|&id| !store.is_inline(id))
            || changes
                .removed
                .iter()
                .any(|&id| self.paragraphs.owner_paragraph(id).is_none())
            || changes
                .children
                .iter()
                .any(|&id| !store.is_inline(id) && !store.is_inline_context_root(id));
        if box_topology_changed || box_typo_changed || box_dir_changed {
            self.typo_dirty = true;
        }

        self.paragraphs.sync_changes(
            store,
            changes,
            &self.resolved_text,
            &self.resolved_rtl,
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
                        && (fx & nve_store::effect::LAYOUT != 0
                            || (fx & nve_store::effect::MEASURE != 0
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

        if changes.removed.is_empty()
            && !box_topology_changed
            && !any_box_layout_touch
            && !para_layout_dirty
            && !para_status_changed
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
