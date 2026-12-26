//! Yoga node property/child synchronization, subtree seeding, and box-tree typography propagation
//! for [`YogaLayoutEngine`].

mod delta;

use nativeview_engine::InteractionTracker;
use nativeview_layout::{MAX_TREE_DEPTH, ResolvedTextStyle, resolve_inherited_text};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::list_marker::{is_list_marker, resolve_inherited_list_style};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Direction, Display, Layout, ListStylePosition, Scroll, Transform,
    Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::ffi::{
    encode_display, NvYogaLayoutExt, NvYogaLayoutProps, nv_yg_node_apply_layout,
    nv_yg_node_apply_layout_ext, nv_yg_node_mark_dirty, nv_yg_node_new_with_config,
    nv_yg_node_set_children,
};
use crate::measure::{YogaNodeEntry, preserve_scroll_child_intrinsic_size};
use crate::overlay_sync::has_yoga_box_children;
use crate::real::YogaLayoutEngine;

/// Returns `true` when a `Position::Static` box establishes a containing block for
/// `Position::Absolute` descendants under CSS (matching `TaffyStoreLayout`'s
/// `StyleView::is_containing_block`: `AriaRole::ListItem` for outside `::marker`s, or any
/// non-identity `Transform`).
#[inline]
pub(super) fn static_node_forms_containing_block(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Accessibility>(id)
        .is_some_and(|a| a.role() == Some(AriaRole::ListItem))
        || store
            .try_row::<Transform>(id)
            .is_some_and(|t| Transform2D::from_ref(t).establishes_containing_block())
}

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
        let (layout, visual, scroll) = (
            store.try_row::<Layout>(id),
            store.try_row::<Visual>(id),
            store.try_row::<Scroll>(id),
        );
        let mut props = layout.as_ref().map_or(
            NvYogaLayoutProps {
                flex_shrink: 1.0,
                ..Default::default()
            },
            NvYogaLayoutProps::from_store_layout,
        );
        let preserve =
            !hoisted_overlay && preserve_scroll_child_intrinsic_size(store, &self.top_layer, id);
        entry.shrink_preserved = preserve;
        if props.flex_shrink > 0.0 && preserve {
            props.flex_shrink = 0.0;
        }
        let mut ext = NvYogaLayoutExt::from_store(layout.as_ref(), visual.as_ref(), scroll.as_ref());
        if let Some(ref l) = layout {
            props.apply_padding_insets(
                &mut ext,
                l.padding_inline_logical(),
                self.resolved_rtl.get(id.index()).copied().unwrap_or(false),
                l.padding_phys_left(),
                l.padding_phys_right(),
            );
        }
        let forms_cb = static_node_forms_containing_block(store, id);
        entry.forms_cb = forms_cb;
        ext.display = encode_display(eff_display);
        if !hidden_node && !is_contents {
            if hoisted_overlay {
                ext.position_mode = 1;
            } else if ext.position_mode == 0 && forms_cb {
                ext.position_mode = 4;
            }
        }
        if !hidden_node
            && is_list_marker(store, id)
            && resolve_inherited_list_style(store, id).position == ListStylePosition::Outside
        {
            // An outside `::marker` hangs before its item's inline-start edge, on the first line
            // (the same box `StyleCascade::effective_box` and the Taffy engine give it).
            ext.position_mode = 1;
            (ext.top_tag, ext.top_val, ext.bottom_tag) = (1, 0.0, 0);
            let rtl = self.resolved_rtl.get(id.index()).copied().unwrap_or(false);
            let (hang, free) = ((2, 100.0), (0, 0.0));
            ((ext.left_tag, ext.left_val), (ext.right_tag, ext.right_val)) =
                if rtl { (hang, free) } else { (free, hang) };
        }
        // SAFETY: `entry.yg_node` is a valid Yoga node owned by `self.nodes`.
        unsafe {
            nv_yg_node_apply_layout(entry.yg_node, &props);
            nv_yg_node_apply_layout_ext(entry.yg_node, &ext);
        }

        let is_para = store.is_inline_context_root(id);
        let has_box_children = has_yoga_box_children(
            store,
            &self.top_layer,
            self.dry_run,
            self.active_root,
            &self.hoisted_overlays,
            id,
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
            if depth > MAX_TREE_DEPTH || !store.is_live(id) {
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
            if store.is_inline(id) {
                // An inline run has no box, but out-of-flow roots nested in it (open overlay
                // cards) do and inherit through it.
                let text = resolve_inherited_text(store, id, parent_text);
                self.resolved_rtl[idx] = rtl;
                self.resolved_text[idx] = text;
                for &child in store.children(id).iter().rev() {
                    self.typo_stack.push((child, rtl, text, depth + 1));
                }
                continue;
            }
            let prev_rtl = self.resolved_rtl[idx];
            self.resolved_rtl[idx] = rtl;
            self.resolved_text[idx] = resolve_inherited_text(store, id, parent_text);
            if prev_rtl != rtl
                && store
                    .try_row::<Layout>(id)
                    .is_some_and(|l| l.padding_phys_left() > 0.0 || l.padding_phys_right() > 0.0)
            {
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
                // A paragraph measures its runs itself; the out-of-flow roots nested in them
                // (open overlay cards) still need Yoga nodes, attached hoisted to the root.
                if depth < MAX_TREE_DEPTH {
                    let stack = &mut self.sync_stack;
                    store.for_each_box_child_rev(id, |c| stack.push((c, depth + 1, false)));
                }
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
            nativeview_layout::DisplayEnv::with_interaction(Some(interaction)).display(store, id)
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
}
