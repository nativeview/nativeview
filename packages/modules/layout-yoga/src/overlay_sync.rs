//! Top-layer overlay hoisting for [`YogaLayoutEngine`]: open overlays leave their DOM parent's
//! Yoga child list and are re-attached under the active root (viewport containing block).

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore};

use crate::real::YogaLayoutEngine;

/// Single source of truth for whether `id` has at least one Yoga box child: excludes inline nodes
/// and hoisted top-layer overlays from their DOM parent, and counts hoisted overlays attached
/// directly to `active_root` when not in `dry_run`.
#[inline]
pub(crate) fn has_yoga_box_children(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    dry_run: bool,
    active_root: NodeId,
    hoisted_overlays: &[NodeId],
    id: NodeId,
) -> bool {
    if !dry_run && id == active_root && !hoisted_overlays.is_empty() {
        return true;
    }
    store
        .children(id)
        .iter()
        .any(|&cid| !store.is_inline(cid) && !top_layer.is_hoisted(cid))
}

impl YogaLayoutEngine {
    /// Whether `cid` is a top-layer root that leaves its DOM parent's Yoga child list.
    #[inline]
    pub(crate) fn exclude_overlay_from_dom_parent(&self, cid: NodeId) -> bool {
        self.top_layer.is_hoisted(cid)
    }

    /// Re-attaches [`nativeview_layout::TopLayerIndex::hoisted`] onto `root`, detaching transitioning
    /// overlays from their old Yoga parent before re-attaching them to satisfy Yoga's
    /// `getOwner() == nullptr` rule. Runs only when the hoisted set changed (`overlays_dirty`).
    pub(crate) fn reconcile_hoisted_overlays(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        if self.dry_run || !self.overlays_dirty {
            return;
        }
        self.overlays_dirty = false;
        self.hoist_reconciles = self.hoist_reconciles.wrapping_add(1);
        let mut next_hoisted = core::mem::take(&mut self.overlay_hoist_scratch);
        next_hoisted.clear();
        next_hoisted.extend_from_slice(self.top_layer.hoisted());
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
                    self.sync_node_props_with_interaction(store, ov, 0, interaction);
                    self.resync_children_if_shrink_changed(store, ov, 0, interaction);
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
            self.sync_node_props_with_interaction(store, ov, 0, interaction);
            if !prev_hoisted.contains(&ov) || props_stale {
                self.resync_children_if_shrink_changed(store, ov, 0, interaction);
            }
        }
        // Step 2: Resync old non-root DOM parents first (removes newly-hoisted overlays from them).
        for &p in &parents_to_resync {
            if p != root && store.is_live(p) {
                self.sync_children_of(store, p, 0, interaction);
            }
        }
        self.overlay_resync_scratch = parents_to_resync;
        // Step 3: Commit `next_hoisted` and resync `root` last so hoisted overlays attach cleanly;
        // the previous list becomes next frame's scratch buffer.
        self.hoisted_overlays = next_hoisted;
        self.overlay_hoist_scratch = prev_hoisted;
        if store.is_live(root) {
            self.sync_children_of(store, root, 0, interaction);
        }
        self.layout_dirty = true;
    }
}
