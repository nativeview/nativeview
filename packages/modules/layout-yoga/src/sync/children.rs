//! Zero-alloc Yoga child synchronization with CSS `display: contents` flattening and Flexbox/Grid
//! `order` sorting for [`YogaLayoutEngine`].

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::Display;

use crate::ffi::{nv_yg_node_mark_dirty, nv_yg_node_set_children};
use crate::real::YogaLayoutEngine;
use crate::responsive::display_env_of;

impl YogaLayoutEngine {
    pub(crate) fn sync_children_of(
        &mut self,
        store: &NodeStore,
        parent: NodeId,
        epoch: u32,
        interaction: Option<&InteractionTracker>,
    ) {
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
        let prev_flattened = self.nodes.get(&parent).is_some_and(|e| e.had_flattened_contents);
        let mut now_flattened = false;
        let restore_start = self.ph_scratch.contents_restore.len();
        if !is_para {
            let env = display_env_of(&self.resp, interaction);
            let parent_ordered = self
                .nodes
                .get(&parent)
                .and_then(|e| e.state_display)
                .unwrap_or_else(|| env.display(store, parent));
            let is_flex = matches!(
                parent_ordered,
                Display::Flex | Display::InlineFlex | Display::Grid
            );
            for &cid in store.children(parent) {
                if !store.is_inline(cid)
                    && !self.exclude_overlay_from_dom_parent(cid)
                    && self.nodes.contains_key(&cid)
                {
                    attached_ids.push(cid);
                }
            }
            if (is_flex || prev_flattened) && !attached_ids.is_empty() {
                let has_contents = attached_ids.iter().any(|&cid| {
                    !store.is_inline_context_root(cid)
                        && self.nodes.get(&cid).is_some_and(|e| e.is_display_contents)
                });
                if has_contents {
                    let mut wrappers = core::mem::take(&mut self.ph_scratch.contents_wrappers);
                    let mut flattened = core::mem::take(&mut self.ph_scratch.flattened_ids);
                    let mut cstack = core::mem::take(&mut self.ph_scratch.contents_stack);
                    wrappers.clear();
                    flattened.clear();
                    cstack.clear();
                    cstack.extend(attached_ids.iter().rev().copied());
                    while let Some(cid) = cstack.pop() {
                        if !store.is_inline_context_root(cid)
                            && self.nodes.get(&cid).is_some_and(|e| e.is_display_contents)
                        {
                            wrappers.push(cid);
                            for &gc in store.children(cid).iter().rev() {
                                if !store.is_inline(gc)
                                    && !self.exclude_overlay_from_dom_parent(gc)
                                    && self.nodes.contains_key(&gc)
                                {
                                    cstack.push(gc);
                                }
                            }
                        } else {
                            flattened.push(cid);
                        }
                    }
                    if is_flex && flattened.iter().any(|&cid| env.effective_order(store, cid) != 0) {
                        for &cw in &wrappers {
                            if let Some(ce) = self.nodes.get(&cw) {
                                // SAFETY: `ce.yg_node` is a live owned Yoga node.
                                unsafe { nv_yg_node_set_children(ce.yg_node, std::ptr::null(), 0) };
                            }
                        }
                        core::mem::swap(&mut attached_ids, &mut flattened);
                        now_flattened = true;
                    } else {
                        self.ph_scratch.contents_restore.extend(wrappers.iter().copied());
                    }
                    self.ph_scratch.contents_wrappers = wrappers;
                    self.ph_scratch.flattened_ids = flattened;
                    self.ph_scratch.contents_stack = cstack;
                }
                if is_flex
                    && attached_ids.len() > 1
                    && attached_ids.iter().any(|&cid| env.effective_order(store, cid) != 0)
                {
                    // CSS Flexbox §5.4 / Grid §6.5: zero-alloc stable sort by `(order, src_idx)`.
                    let sort = &mut self.ph_scratch.sort_scratch;
                    sort.clear();
                    for (idx, &cid) in attached_ids.iter().enumerate() {
                        sort.push((env.effective_order(store, cid), idx as u32, cid));
                    }
                    sort.sort_unstable_by_key(|&(ord, idx, _)| (ord, idx));
                    attached_ids.clear();
                    attached_ids.extend(sort.iter().map(|&(_, _, cid)| cid));
                }
            }
            for &cid in &attached_ids {
                if let Some(child_entry) = self.nodes.get(&cid) {
                    self.child_scratch.push(child_entry.yg_node);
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
        if let Some(entry) = self.nodes.get_mut(&parent) {
            entry.had_flattened_contents = now_flattened;
        }
        // Restore previously-flattened `display: contents` wrappers when orders return to `0`
        // or the container stops being Flex/Grid.
        while self.ph_scratch.contents_restore.len() > restore_start {
            if let Some(cw) = self.ph_scratch.contents_restore.pop() {
                self.sync_children_of(store, cw, 0, interaction);
            }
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
}
