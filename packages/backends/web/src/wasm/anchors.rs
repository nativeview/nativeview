//! Live `wasm32` overlay anchor-target ownership reconciliation (tracking `Overlay::anchor_id`
//! against `DebugId::id` and re-syncing affected target nodes on attach, detach, remove, or
//! retarget).

use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{DebugId, Overlay};

use crate::WebBackend;

impl WebBackend {
    pub(crate) fn reconcile_overlay_anchor_targets(
        &mut self,
        doc: &web_sys::Document,
        store: &NodeStore,
        changes: &ChangeSet,
    ) {
        let ov_tc = changes.table(Overlay::slot());
        let ov_storage = store.table_storage(Overlay::slot());
        let has_overlays = ov_storage.is_some_and(|s| s.row_count > 0);
        let tree_refresh = !changes.children.is_empty()
            && (!self.overlay_anchor_targets.is_empty()
                || ov_storage.is_some_and(|s| {
                    s.owners.iter().take(s.row_count).any(|&oid| {
                        store.is_connected(oid)
                            && store.try_row::<Overlay>(oid).is_some_and(|ov| !ov.anchor_id().is_empty())
                    })
                }));
        let full_scan = changes.table(DebugId::slot()).is_some() || tree_refresh;
        if ov_tc.is_none()
            && !(full_scan && has_overlays)
            && (self.overlay_anchor_targets.is_empty() || changes.removed.is_empty())
        {
            return;
        }
        let mut to_resync: Vec<NodeId> = Vec::new();
        for &id in &changes.removed {
            if let Some(prev) = self.overlay_anchor_targets.remove(&id) { to_resync.push(prev); }
        }
        if let Some(tc) = ov_tc {
            for &id in &tc.detached {
                if let Some(prev) = self.overlay_anchor_targets.remove(&id) { to_resync.push(prev); }
            }
        }

        let need_lookup = has_overlays
            && (full_scan
                || ov_tc.is_some_and(|tc| {
                    tc.nodes.iter().any(|&oid| {
                        store.try_row::<Overlay>(oid).is_some_and(|ov| !ov.anchor_id().is_empty())
                            || self.overlay_anchor_targets.contains_key(&oid)
                    })
                }));
        if need_lookup {
            let mut by_id: nativeview_abi::hash::HashMap<&str, NodeId> = Default::default();
            if let Some(TableStorage { owners, row_count, .. }) = store.table_storage(DebugId::slot()) {
                for &did in owners.iter().take(row_count) {
                    if !did.is_null() && store.is_connected(did)
                        && let Some(d) = store.try_row::<DebugId>(did) && !d.id().is_empty()
                    {
                        by_id.entry(d.id()).or_insert(did);
                    }
                }
            }
            let mut sync_overlay = |oid: NodeId| {
                let new_anchor = store
                    .is_connected(oid)
                    .then(|| store.try_row::<Overlay>(oid))
                    .flatten()
                    .map(|ov| ov.anchor_id())
                    .filter(|s| !s.is_empty())
                    .and_then(|aid| by_id.get(aid).copied());
                let prev_anchor = self.overlay_anchor_targets.get(&oid).copied();
                if prev_anchor != new_anchor {
                    if let Some(pa) = prev_anchor { to_resync.push(pa); }
                    if let Some(na) = new_anchor {
                        self.overlay_anchor_targets.insert(oid, na);
                        if !self.created_scratch.contains(&na) { to_resync.push(na); }
                    } else {
                        self.overlay_anchor_targets.remove(&oid);
                    }
                }
            };
            if full_scan {
                if let Some(TableStorage { owners, row_count, .. }) = ov_storage {
                    for &oid in owners.iter().take(row_count) {
                        if !oid.is_null() && store.is_live(oid) { sync_overlay(oid); }
                    }
                }
            } else if let Some(tc) = ov_tc {
                for &oid in &tc.nodes {
                    if store.is_live(oid) { sync_overlay(oid); }
                }
            }
        }

        if !to_resync.is_empty() {
            to_resync.sort_unstable();
            to_resync.dedup();
            for aid in to_resync {
                if store.is_connected(aid)
                    && let Some(ael) = self.live_elements.get(&aid).cloned()
                {
                    let (tag, _) = if aid == NodeId::ROOT {
                        ("div", None)
                    } else {
                        self.renderer.registry().resolve_tag(store, aid)
                    };
                    self.sync_full_element(doc, store, aid, &ael, tag, false);
                }
            }
        }
    }
}
