//! Live `wasm32` anchor-target ownership reconciliation (tracking `Overlay::anchor_id` and
//! `Responsive::anchor_target` against `DebugId::id` and re-syncing affected target nodes on
//! attach, detach, remove, or retarget).

use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{DebugId, Overlay, Responsive};

use crate::WebBackend;

#[inline]
fn anchor_ref_of<'a>(store: &'a NodeStore, id: NodeId) -> Option<&'a str> {
    if !store.is_connected(id) {
        return None;
    }
    if let Some(ov) = store.try_row::<Overlay>(id) {
        let aid = ov.anchor_id();
        if !aid.is_empty() {
            return Some(aid);
        }
    }
    store
        .try_row::<Responsive>(id)
        .map(|r| r.anchor_target())
        .filter(|s| !s.is_empty())
}

impl WebBackend {
    pub(crate) fn reconcile_overlay_anchor_targets(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) {
        let tcs = [changes.table(Overlay::slot()), changes.table(Responsive::slot())];
        let storages = [store.table_storage(Overlay::slot()), store.table_storage(Responsive::slot())];
        let any_rows = storages.iter().flatten().any(|s| s.row_count > 0);
        let tree_refresh = !changes.children.is_empty()
            && (!self.overlay_anchor_targets.is_empty()
                || storages.iter().flatten().any(|s| s.owners.iter().take(s.row_count).any(|&id| anchor_ref_of(store, id).is_some())));
        let full_scan = changes.table(DebugId::slot()).is_some() || tree_refresh;
        if tcs.iter().all(Option::is_none)
            && !(full_scan && any_rows)
            && (self.overlay_anchor_targets.is_empty() || changes.removed.is_empty())
        {
            return;
        }
        let mut to_resync: Vec<NodeId> = changes
            .removed
            .iter()
            .filter_map(|id| self.overlay_anchor_targets.remove(id))
            .collect();
        for tc in tcs.into_iter().flatten() {
            for &id in &tc.detached {
                if anchor_ref_of(store, id).is_none()
                    && let Some(prev) = self.overlay_anchor_targets.remove(&id)
                {
                    to_resync.push(prev);
                }
            }
        }
        let need_lookup = any_rows
            && (full_scan
                || tcs.iter().flatten().any(|tc| {
                    tc.nodes.iter().any(|&nid| anchor_ref_of(store, nid).is_some() || self.overlay_anchor_targets.contains_key(&nid))
                }));
        if need_lookup {
            let mut by_id: nativeview_abi::hash::HashMap<&str, NodeId> = Default::default();
            if let Some(TableStorage { owners, row_count, .. }) = store.table_storage(DebugId::slot()) {
                for &did in owners.iter().take(row_count) {
                    if !did.is_null() && store.is_connected(did) && let Some(d) = store.try_row::<DebugId>(did) && !d.id().is_empty() {
                        by_id.entry(d.id()).or_insert(did);
                    }
                }
            }
            let mut sync_user = |oid: NodeId| {
                let new_a = anchor_ref_of(store, oid).and_then(|aid| by_id.get(aid).copied());
                let prev_a = self.overlay_anchor_targets.get(&oid).copied();
                if prev_a != new_a {
                    if let Some(pa) = prev_a { to_resync.push(pa); }
                    if let Some(na) = new_a {
                        self.overlay_anchor_targets.insert(oid, na);
                        if !self.created_scratch.contains(&na) { to_resync.push(na); }
                    } else {
                        self.overlay_anchor_targets.remove(&oid);
                    }
                }
            };
            if full_scan {
                for s in storages.into_iter().flatten() {
                    for &oid in s.owners.iter().take(s.row_count) {
                        if !oid.is_null() && store.is_live(oid) { sync_user(oid); }
                    }
                }
            } else {
                for tc in tcs.into_iter().flatten() {
                    for &oid in &tc.nodes {
                        if store.is_live(oid) { sync_user(oid); }
                    }
                }
            }
        }
        if !to_resync.is_empty() {
            to_resync.sort_unstable();
            to_resync.dedup();
            for aid in to_resync {
                if store.is_connected(aid) && let Some(ael) = self.live_elements.get(&aid).cloned() {
                    let (tag, _) = self.renderer.registry().resolve_tag(store, aid);
                    self.sync_full_element(store, aid, &ael, tag, false);
                }
            }
        }
    }
}
