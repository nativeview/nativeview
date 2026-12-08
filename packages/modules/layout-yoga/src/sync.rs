//! Incremental `ChangeSet` synchronization, Yoga node sync, and box-tree typography propagation
//! for [`YogaLayoutEngine`].

use nativeview_engine::InteractionTracker;
use nativeview_layout::{InheritedText, MAX_TREE_DEPTH, ResolvedTextStyle, resolve_inherited_text};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{
    DebugId, Direction, Display, Layout, Overlay, Responsive, Scroll, Typography, Visual,
};

use crate::ffi::{
    encode_display, NvYogaLayoutExt, NvYogaLayoutProps, nv_yg_node_apply_layout,
    nv_yg_node_apply_layout_ext, nv_yg_node_mark_dirty, nv_yg_node_new_with_config,
    nv_yg_node_set_children,
};
use crate::measure::{
    YogaNodeEntry, node_depth_within_limit, preserve_scroll_child_intrinsic_size,
};
use crate::overlay_sync::has_yoga_box_children;
use crate::real::YogaLayoutEngine;

impl YogaLayoutEngine {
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
            let yg_node = unsafe { nv_yg_node_new_with_config(self.config) };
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
        let mut eff_display = entry
            .state_display
            .unwrap_or_else(|| nativeview_layout::DisplayEnv::default().display(store, id));
        if id == self.active_root && eff_display == Display::Contents {
            eff_display = Display::Flex;
        }
        let hidden_node = eff_display == Display::None;
        let is_contents = eff_display == Display::Contents;
        let hoisted_overlay = !self.dry_run && self.top_layer.is_hoisted(id);
        entry.is_hoisted_overlay = hoisted_overlay;
        entry.is_display_contents = is_contents;
        let (layout, visual, scroll) = (store.try_row::<Layout>(id), store.try_row::<Visual>(id), store.try_row::<Scroll>(id));
        let mut props = layout
            .as_ref()
            .map_or(NvYogaLayoutProps { flex_shrink: 1.0, ..Default::default() }, NvYogaLayoutProps::from_store_layout);
        let preserve =
            !hoisted_overlay && preserve_scroll_child_intrinsic_size(store, &self.top_layer, id);
        entry.shrink_preserved = preserve;
        if props.flex_shrink > 0.0 && preserve {
            props.flex_shrink = 0.0;
        }
        let mut ext = NvYogaLayoutExt::from_store(layout.as_ref(), visual.as_ref(), scroll.as_ref());
        if let Some(ref l) = layout {
            props.apply_padding_insets(&mut ext, l.padding_inline_logical(), self.resolved_rtl.get(id.index()).copied().unwrap_or(false), l.padding_phys_left(), l.padding_phys_right());
        }
        ext.display = encode_display(eff_display);
        if !hidden_node && !is_contents && hoisted_overlay {
            ext.position_mode = 1;
        }
        // SAFETY: `entry.yg_node` is a valid Yoga node owned by `self.nodes`.
        unsafe {
            nv_yg_node_apply_layout(entry.yg_node, &props);
            nv_yg_node_apply_layout_ext(entry.yg_node, &ext);
        }

        let is_para = store.is_inline_context_root(id);
        let has_box_children = has_yoga_box_children(
            store, &self.top_layer, self.dry_run, self.active_root, &self.hoisted_overlays, id,
        );
        let has_leaf_hook = !is_para
            && !has_box_children
            && !self.measure_hooks.is_empty()
            && (store.node_tables(id).raw() & self.measure_hooks.registered_mask()) != 0;
        if is_para {
            if !entry.is_paragraph {
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_set_children(entry.yg_node, std::ptr::null(), 0) };
                entry.is_paragraph = true;
            }
            if !entry.measure_attached {
                entry.attach_measure_hook(id);
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
            }
        } else if has_leaf_hook {
            entry.is_paragraph = false;
            if !entry.measure_attached {
                entry.attach_measure_hook(id);
            }
            // SAFETY: `entry.yg_node` is a live owned Yoga node whose leaf hook table may have changed.
            unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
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
            if preserve_scroll_child_intrinsic_size(store, &self.top_layer, cid)
                != entry.shrink_preserved
            {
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
            let prev_rtl = self.resolved_rtl[idx];
            self.resolved_rtl[idx] = rtl;
            self.resolved_text[idx] = resolve_inherited_text(store, id, parent_text);
            if prev_rtl != rtl && store.try_row::<Layout>(id).is_some_and(|l| l.padding_phys_left() > 0.0 || l.padding_phys_right() > 0.0) {
                self.sync_node_props(store, id, 0);
                self.layout_dirty = true;
            }

            if store.is_inline_context_root(id) {
                let (layout_changed, _) = self.paragraphs.sync_inherited_paragraph(
                    store,
                    id,
                    parent_text,
                    parent_rtl,
                    interaction,
                    None,
                );
                if layout_changed {
                    self.mark_paragraph_dirty(id);
                }
                continue;
            }
            if depth < MAX_TREE_DEPTH {
                let text = self.resolved_text[idx];
                for &child in store.children(id).iter().rev() {
                    self.typo_stack.push((child, rtl, text, depth + 1));
                }
            }
        }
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
        let mut attached_ids = core::mem::take(&mut self.attach_scratch);
        attached_ids.clear();
        let is_para = store.is_inline_context_root(parent);
        if !is_para {
            for &cid in store.children(parent) {
                if !store.is_inline(cid)
                    && !self.exclude_overlay_from_dom_parent(cid)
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
        self.attach_scratch = attached_ids;
        let has_children = !self.child_scratch.is_empty();
        // SAFETY: `parent_yg` and every handle in `self.child_scratch` are live owned Yoga nodes.
        unsafe {
            nv_yg_node_set_children(
                parent_yg,
                self.child_scratch.as_ptr(),
                self.child_scratch.len(),
            );
        }
        let has_leaf_hook = !is_para
            && !has_children
            && !self.measure_hooks.is_empty()
            && (store.node_tables(parent).raw() & self.measure_hooks.registered_mask()) != 0;
        if let Some(entry) = self.nodes.get_mut(&parent) {
            if epoch != 0 {
                entry.children_synced_epoch = epoch;
            }
            if has_children {
                entry.is_paragraph = false;
                if entry.measure_attached || entry.measure_hook.is_some() {
                    entry.detach_and_free_measure_state();
                }
            } else if is_para && !entry.measure_attached {
                entry.is_paragraph = true;
                entry.attach_measure_hook(parent);
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
                self.typo_dirty = true;
            } else if has_leaf_hook && !entry.measure_attached {
                entry.attach_measure_hook(parent);
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
            }
        }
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

    /// Re-resolves `id`'s pseudo-state `display` when its `StateRules` patch `display` /
    /// `position` (Web parity: `:hover { display: none }` reflows). Returns whether the
    /// effective display changed (props re-applied, layout dirty).
    pub(crate) fn refresh_state_display(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        interaction: &InteractionTracker,
    ) -> bool {
        if !store.is_live(id) || store.is_inline(id) {
            return false;
        }
        let display = nativeview_layout::state_rules_patch_box(store, id).then(|| {
            nativeview_layout::DisplayEnv::with_interaction(Some(interaction))
            .display(store, id)
        });
        let Some(entry) = self.nodes.get_mut(&id) else {
            return false;
        };
        if entry.state_display == display {
            return false;
        }
        entry.state_display = display;
        self.sync_node_props(store, id, 0);
        self.layout_dirty = true;
        true
    }

    pub(crate) fn mark_paragraph_dirty(&mut self, pid: NodeId) {
        if let Some(entry) = self.nodes.get(&pid)
            && entry.measure_attached
        {
            self.layout_dirty = true;
            // SAFETY: `entry.yg_node` is a live owned Yoga node.
            unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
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
                .any(|&nid| store.try_row::<Responsive>(nid).is_some_and(|r| r.has_responsive_rules()))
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
        // Committed `StateRules` edits on a node in an active pseudo-state re-resolve its display.
        if let (Some(interaction), Some(td)) =
            (interaction, changes.table(nativeview_tables::tables::Interaction::slot()))
        {
            for &id in td.nodes.iter().chain(&td.detached) {
                let _ = self.refresh_state_display(store, id, interaction);
            }
        }
        let layout_effect = nativeview_store::effect::LAYOUT | nativeview_store::effect::MEASURE;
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
        let overlay_changed = changes.table(Overlay::slot()).is_some() || top_layer_changed;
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

        if let Some(td) = changes.table(Scroll::slot()) {
            for &id in &td.detached {
                if store.is_live(id) && !store.is_inline(id) && node_depth_within_limit(store, id).is_some() { let _ = self.ensure_node(store, id, epoch); }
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
