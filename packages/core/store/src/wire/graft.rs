//! Incremental `NV02` subtree mirror (`devtools` feature).
//!
//! Decodes `NV02` wire frames from an isolated source [`NodeStore`] (such as a DevTools plugin's
//! [`ReactiveSurface`]) into an internal replica and mirrors its created, mutated, reparented,
//! and removed nodes directly beneath an arbitrary `anchor: NodeId` inside a host [`NodeStore`],
//! preserving bidirectional `remote <-> local` [`NodeId`] mapping for event forwarding.

use rustc_hash::FxHashMap;

use crate::changes::ChangeSet;
use crate::id::{NodeId, ResourceId};
use crate::span_pool::StrSpan;
use crate::store::NodeStore;
use crate::table::TableMeta;
use crate::tx::{writer_at, TxCore};

use super::{WireDecoder, WireError};

/// Stateful mirror grafting an `NV02` stream beneath a host `anchor` [`NodeId`].
pub struct SubtreeMirror {
    replica: NodeStore,
    decoder: WireDecoder,
    changes: ChangeSet,
    remote_to_local: FxHashMap<NodeId, NodeId>,
    local_to_remote: FxHashMap<NodeId, NodeId>,
    res_map: FxHashMap<ResourceId, ResourceId>,
    kids_scratch: Vec<NodeId>,
}

impl Default for SubtreeMirror {
    fn default() -> Self {
        Self::new()
    }
}

impl SubtreeMirror {
    /// Creates an empty subtree mirror ready to receive an `NV02` stream starting at Frame 0.
    ///
    /// Callers decoding core `nativeview-tables` schemas should call
    /// `nativeview_tables::tables::register_core_tables()` once up front so core tables bind to
    /// their static slots.
    pub fn new() -> Self {
        Self {
            replica: NodeStore::replica(),
            decoder: WireDecoder::default(),
            changes: ChangeSet::default(),
            remote_to_local: FxHashMap::default(),
            local_to_remote: FxHashMap::default(),
            res_map: FxHashMap::default(),
            kids_scratch: Vec::new(),
        }
    }

    /// Maps a local host [`NodeId`] inside the mirrored subtree back to its remote plugin [`NodeId`].
    #[inline]
    pub fn local_to_remote(&self, local: NodeId) -> Option<NodeId> {
        self.local_to_remote.get(&local).copied()
    }

    /// Maps a remote plugin [`NodeId`] to its mirrored local host [`NodeId`].
    #[inline]
    pub fn remote_to_local(&self, remote: NodeId) -> Option<NodeId> {
        self.remote_to_local.get(&remote).copied()
    }

    /// Borrows the decoded internal replica [`NodeStore`].
    #[inline]
    pub fn replica(&self) -> &NodeStore {
        &self.replica
    }

    /// Clears all mirrored child nodes under `anchor` and resets the `NV02` decoder state.
    pub fn reset(&mut self, host_tx: &mut TxCore<'_>, anchor: NodeId) {
        if host_tx.store.is_live(anchor) {
            let existing: Vec<NodeId> = host_tx.store.children(anchor).to_vec();
            host_tx.set_children(anchor, &[]);
            for child in existing {
                if self.local_to_remote.contains_key(&child) {
                    host_tx.remove(child);
                }
            }
        }
        self.replica = NodeStore::replica();
        self.decoder.reset();
        self.changes = ChangeSet::default();
        self.remote_to_local.clear();
        self.local_to_remote.clear();
        self.res_map.clear();
        self.kids_scratch.clear();
    }

    /// Decodes one `NV02` frame and applies its incremental diff beneath `anchor` inside `host_tx`.
    ///
    /// Returns `Ok(true)` when any node, table, or child list changed in the host store.
    pub fn apply_nv02(
        &mut self,
        wire_bytes: &[u8],
        host_tx: &mut TxCore<'_>,
        anchor: NodeId,
    ) -> Result<bool, WireError> {
        if wire_bytes.is_empty() {
            return Ok(false);
        }
        {
            let mut rtx = self.replica.tx();
            self.decoder.apply(&mut rtx, wire_bytes)?;
            rtx.commit_into(&mut self.changes);
        }

        let mut any_change = false;

        // 1. Allocate mirrored nodes for every newly created remote node (ROOT maps to `anchor`).
        for &remote in &self.changes.created {
            if remote == NodeId::ROOT {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = self.remote_to_local.entry(remote) {
                let local = host_tx.create();
                slot.insert(local);
                self.local_to_remote.insert(local, remote);
                any_change = true;
            }
        }

        // 2. Mirror table row patches and detachments for all changed tables.
        let table_count = self.changes.tables().len();
        for t_idx in 0..table_count {
            let slot = self.changes.tables()[t_idx].slot;
            let Some(meta) = self.replica.table_meta(slot) else {
                continue;
            };
            if let TableMeta::Dynamic(desc) = meta {
                let _ = host_tx.store.install_dynamic_table(slot, desc.clone());
            }
            let str_words = meta.str_words();
            let res_words = meta.resource_words();
            let word_count = meta.words();

            let detached_len = self.changes.tables()[t_idx].detached.len();
            for i in 0..detached_len {
                let remote = self.changes.tables()[t_idx].detached[i];
                if remote == NodeId::ROOT {
                    continue;
                }
                if let Some(&local) = self.remote_to_local.get(&remote) {
                    host_tx.detach_slot(local, slot);
                    any_change = true;
                }
            }

            let nodes_len = self.changes.tables()[t_idx].nodes.len();
            for i in 0..nodes_len {
                let remote = self.changes.tables()[t_idx].nodes[i];
                if remote == NodeId::ROOT {
                    continue;
                }
                let Some(&local) = self.remote_to_local.get(&remote) else {
                    continue;
                };
                if !host_tx.store.is_live(local) {
                    continue;
                }
                let local_idx = crate::id::NodeIndex(local.index() as u32);
                let Some(words) = self.replica.words(remote, slot) else {
                    continue;
                };
                let words_copy: [u32; 32] = {
                    let mut arr = [0u32; 32];
                    let n = word_count.min(words.len()).min(32);
                    arr[..n].copy_from_slice(&words[..n]);
                    arr
                };
                let n = word_count.min(words.len()).min(32);

                // Pre-map resource handles before opening `RowWriter` (borrows `host_tx.store`).
                let mut mapped_res = [ResourceId::NONE; 32];
                for w_idx in 0..n {
                    if (res_words & (1u32 << w_idx)) != 0 {
                        let remote_rid = ResourceId(words_copy[w_idx]);
                        if !remote_rid.is_none() {
                            mapped_res[w_idx] = mirror_resource(
                                &self.replica,
                                remote_rid,
                                &mut self.res_map,
                                host_tx.store,
                            );
                        }
                    }
                }

                let mut w = writer_at(host_tx.store, local_idx, slot);
                let inherited = w.desc.inherited();
                let mut w_idx = 0usize;
                while w_idx < n {
                    let bit = 1u32 << w_idx;
                    if (str_words & bit) != 0 {
                        let span = StrSpan::new(words_copy[w_idx], words_copy[w_idx + 1]);
                        let s = self.replica.text(span);
                        w.put_str(w_idx, s);
                        w_idx += 2;
                        continue;
                    }
                    if (res_words & bit) != 0 {
                        w.put_resource_id_wire(w_idx, mapped_res[w_idx]);
                    } else if w_idx == 0 && inherited {
                        w.put_explicit_word(words_copy[0]);
                    } else {
                        w.put(w_idx, 0, u32::MAX, words_copy[w_idx]);
                    }
                    w_idx += 1;
                }
                any_change = true;
            }
        }

        // 3. Mirror updated child lists (`NodeId::ROOT` maps to `anchor`).
        for &remote_parent in &self.changes.children {
            let local_parent = if remote_parent == NodeId::ROOT {
                anchor
            } else {
                let Some(&local) = self.remote_to_local.get(&remote_parent) else {
                    continue;
                };
                local
            };
            self.kids_scratch.clear();
            for &remote_child in self.replica.children(remote_parent) {
                if let Some(&local_child) = self.remote_to_local.get(&remote_child) {
                    self.kids_scratch.push(local_child);
                }
            }
            host_tx.set_children(local_parent, &self.kids_scratch);
            any_change = true;
        }

        // 4. Remove destroyed remote nodes from host store and maps.
        for &remote in &self.changes.removed {
            if remote == NodeId::ROOT {
                continue;
            }
            if let Some(local) = self.remote_to_local.remove(&remote) {
                self.local_to_remote.remove(&local);
                if host_tx.store.is_live(local) {
                    host_tx.remove(local);
                }
                any_change = true;
            }
        }

        // 5. Evict released resources from cache so recycled remote IDs never alias stale entries.
        for &released in &self.changes.resources_released {
            self.res_map.remove(&released);
        }

        Ok(any_change)
    }
}

fn mirror_resource(
    replica: &NodeStore,
    remote_rid: ResourceId,
    res_map: &mut FxHashMap<ResourceId, ResourceId>,
    host: &mut NodeStore,
) -> ResourceId {
    if remote_rid.is_none() {
        return ResourceId::NONE;
    }
    if let Some(&existing) = res_map.get(&remote_rid)
        && host.resources.is_defined(existing)
    {
        return existing;
    }
    let Some(kind) = replica.resources.kind(remote_rid) else {
        return ResourceId::NONE;
    };
    let Some(bytes) = replica.resources.payload_bytes(remote_rid) else {
        return ResourceId::NONE;
    };
    let ephemeral = replica.resources.is_ephemeral(remote_rid);
    let remote_kids = replica.resources.children_of(remote_rid);
    let mut local_kids = Vec::with_capacity(remote_kids.len());
    for &rk in remote_kids {
        let lk = mirror_resource(replica, rk, res_map, host);
        if !lk.is_none() {
            local_kids.push(lk);
        }
    }
    let Some(local_rid) = host
        .resources
        .alloc_and_define_raw(kind, ephemeral, &local_kids, bytes)
    else {
        return ResourceId::NONE;
    };
    res_map.insert(remote_rid, local_rid);
    local_rid
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::Str;
    use crate::wire::WireEncoder;
    use crate::NvTable;

    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "test.graft_item", storage = "dense")]
    struct GraftItem {
        #[effect(paint)]
        count: u32,
        #[effect(paint)]
        label: Str,
    }

    #[test]
    fn mirrors_create_patch_reparent_and_remove_under_host_anchor() {
        let mut src = NodeStore::new();
        let mut enc = WireEncoder::default();
        let mut src_changes = ChangeSet::default();

        let (n1, n2) = {
            let mut tx = src.tx();
            let a = tx.create();
            let b = tx.create();
            tx.edit::<GraftItem>(a).count(1).label("first");
            tx.edit::<GraftItem>(b).count(2).label("second");
            tx.set_children(NodeId::ROOT, &[a, b]);
            tx.commit_into(&mut src_changes);
            (a, b)
        };
        let mut frame0 = Vec::new();
        enc.encode(&src, &src_changes, &mut frame0);

        let mut host = NodeStore::new();
        let mut host_changes = ChangeSet::default();
        let anchor = {
            let mut tx = host.tx();
            let a = tx.create();
            tx.set_children(NodeId::ROOT, &[a]);
            tx.commit_into(&mut host_changes);
            a
        };

        let mut mirror = SubtreeMirror::new();
        {
            let mut tx = host.tx();
            assert!(mirror.apply_nv02(&frame0, &mut tx, anchor).unwrap());
            tx.commit_into(&mut host_changes);
        }

        let kids = host.children(anchor);
        assert_eq!(kids.len(), 2);
        let l1 = mirror.remote_to_local(n1).unwrap();
        let l2 = mirror.remote_to_local(n2).unwrap();
        assert_eq!(kids, &[l1, l2]);
        assert_eq!(mirror.local_to_remote(l1), Some(n1));
        assert_eq!(host.row::<GraftItem>(l1).count(), 1);
        assert_eq!(host.row::<GraftItem>(l1).label(), "first");
        assert_eq!(host.row::<GraftItem>(l2).label(), "second");

        // Incremental update + removal of `n2`.
        {
            let mut tx = src.tx();
            tx.edit::<GraftItem>(n1).count(99).label("updated");
            tx.set_children(NodeId::ROOT, &[n1]);
            tx.remove(n2);
            tx.commit_into(&mut src_changes);
        }
        let mut frame1 = Vec::new();
        enc.encode(&src, &src_changes, &mut frame1);
        {
            let mut tx = host.tx();
            assert!(mirror.apply_nv02(&frame1, &mut tx, anchor).unwrap());
            tx.commit_into(&mut host_changes);
        }

        assert_eq!(host.children(anchor), &[l1]);
        assert!(!host.is_live(l2));
        assert_eq!(mirror.remote_to_local(n2), None);
        assert_eq!(host.row::<GraftItem>(l1).count(), 99);
        assert_eq!(host.row::<GraftItem>(l1).label(), "updated");
    }
}
