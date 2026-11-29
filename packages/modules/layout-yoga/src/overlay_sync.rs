//! Top-layer overlay hoisting for [`YogaLayoutEngine`]: open overlays leave their DOM parent's
//! Yoga child list and are re-attached under the active root (viewport containing block).

use nve_layout::MAX_TREE_DEPTH;
use nve_store::{NodeId, NodeStore, NveTable};
use nve_tables::tables::{
    Overlay, is_display_contents, is_node_display_none, is_open_overlay,
    is_overlay_effectively_open,
};

use crate::real::YogaLayoutEngine;

impl YogaLayoutEngine {
    #[inline]
    pub(crate) fn exclude_overlay_from_dom_parent(&self, store: &NodeStore, cid: NodeId) -> bool {
        cid != self.active_root
            && is_overlay_effectively_open(store, cid)
            && !is_display_contents(store, cid)
    }

    /// Reconciles hoisted open overlays onto `root`, detaching transitioning overlays from their
    /// old Yoga parent before re-attaching them to satisfy Yoga's `getOwner() == nullptr` rule.
    /// Runs its O(N) scan only when `overlays_dirty` (zero work and zero allocations otherwise).
    pub(crate) fn reconcile_hoisted_overlays(&mut self, store: &NodeStore, root: NodeId) {
        if self.dry_run || !self.overlays_dirty {
            return;
        }
        self.overlays_dirty = false;
        let has_overlays = store
            .table_storage(Overlay::slot())
            .is_some_and(|s| s.row_count > 0);
        if !has_overlays && self.hoisted_overlays.is_empty() {
            return;
        }
        let mut next_hoisted = core::mem::take(&mut self.overlay_hoist_scratch);
        next_hoisted.clear();
        if has_overlays && store.is_live(root) && !is_node_display_none(store, root) {
            let mut stack = core::mem::take(&mut self.overlay_scan_stack);
            stack.clear();
            stack.push((root, 0));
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
            self.overlay_scan_stack = stack;
        }
        let props_stale = next_hoisted.iter().any(|id| {
            self.nodes
                .get(id)
                .is_none_or(|e| !e.is_hoisted_overlay || e.yoga_parent != Some(root))
        });
        if next_hoisted == self.hoisted_overlays && !props_stale {
            self.overlay_hoist_scratch = next_hoisted;
            return;
        }
        let prev_hoisted = std::mem::take(&mut self.hoisted_overlays);
        // Step 1: Detach transitioning overlays from their old Yoga parent before re-parenting.
        let mut parents_to_resync = core::mem::take(&mut self.overlay_resync_scratch);
        parents_to_resync.clear();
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
        self.overlay_resync_scratch = parents_to_resync;
        // Step 3: Commit `next_hoisted` and resync `root` last so hoisted overlays attach cleanly;
        // the previous list becomes next frame's scratch buffer.
        self.hoisted_overlays = next_hoisted;
        self.overlay_hoist_scratch = prev_hoisted;
        if store.is_live(root) {
            self.sync_children_of(store, root, 0);
        }
        self.layout_dirty = true;
    }
}
