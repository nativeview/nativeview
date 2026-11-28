//! Causal delta extraction (`delta_since`) and canonical convergence digest for [`SyncDoc`].

use std::collections::BTreeSet;

use nve_hash::Xxh64Hasher;
use nve_interop::crdt::{CrdtRecord, CrdtValue, NveCrdtDelta, OpId, PeerId, VersionVector};

use super::{SyncDoc, SyncSlotData, SLOT_FLAG_HAS_VALUE};
use crate::handles::StateKey;

impl SyncDoc {
    /// Extracts a minimal causal [`NveCrdtDelta`] containing all slot state not yet observed
    /// by `remote_vv`.
    pub fn delta_since(&self, remote_vv: &VersionVector) -> NveCrdtDelta {
        let mut records = Vec::new();
        for (idx, meta) in self.meta.iter().enumerate() {
            let payload = &self.payloads[idx];
            match &payload.data {
                SyncSlotData::Lww { register, .. } => {
                    if (meta.flags & SLOT_FLAG_HAS_VALUE) != 0 && !remote_vv.contains(meta.op_id()) {
                        records.push(CrdtRecord::LwwSet {
                            namespace: meta.namespace,
                            entity_id: payload.wire_entity_id,
                            field_id: meta.field_id,
                            op_id: meta.op_id(),
                            timestamp: register.timestamp(),
                            value: register.value().clone(),
                        });
                    }
                }
                SyncSlotData::RgaList { list, .. } => {
                    let d = list.delta_since(remote_vv);
                    for (id, after_id, value) in d.inserts {
                        records.push(CrdtRecord::RgaInsert {
                            namespace: meta.namespace,
                            list_id: payload.wire_entity_id,
                            id,
                            after_id,
                            value,
                        });
                    }
                    for (target_id, remove_op) in d.deletes {
                        records.push(CrdtRecord::RgaDelete {
                            namespace: meta.namespace,
                            list_id: payload.wire_entity_id,
                            target_id,
                            remove_op,
                        });
                    }
                }
                SyncSlotData::OrSet { u64_set, str_set } => {
                    let du = u64_set.delta_since(remote_vv);
                    let ds = str_set.delta_since(remote_vv);
                    for (k, op_id) in du.adds {
                        records.push(CrdtRecord::OrSetAddU64 {
                            namespace: meta.namespace,
                            key: k,
                            op_id,
                        });
                    }
                    for (k, op_id) in ds.adds {
                        records.push(CrdtRecord::OrSetAddString {
                            namespace: meta.namespace,
                            key: k,
                            op_id,
                        });
                    }
                    let mut seen_removes = BTreeSet::new();
                    for (tag, remove_op) in du.removes.into_iter().chain(ds.removes) {
                        if seen_removes.insert(tag) {
                            records.push(CrdtRecord::OrSetRemove {
                                namespace: meta.namespace,
                                removed_tag: tag,
                                remove_op,
                            });
                        }
                    }
                }
                SyncSlotData::PnCounter { counter, peer_ops } => {
                    for (peer, pos, neg) in counter.peer_entries() {
                        let op_id = peer_ops
                            .get(&peer)
                            .copied()
                            .unwrap_or(OpId::new(peer, 1));
                        if !remote_vv.contains(op_id) {
                            records.push(CrdtRecord::PnCounterSet {
                                namespace: meta.namespace,
                                entity_id: payload.wire_entity_id,
                                peer,
                                op_id,
                                pos,
                                neg,
                            });
                        }
                    }
                }
                SyncSlotData::GCounter { counter, peer_ops } => {
                    for (peer, count) in counter.iter() {
                        let op_id = peer_ops
                            .get(&peer)
                            .copied()
                            .unwrap_or(OpId::new(peer, 1));
                        if !remote_vv.contains(op_id) {
                            records.push(CrdtRecord::GCounterSet {
                                namespace: meta.namespace,
                                entity_id: payload.wire_entity_id,
                                peer,
                                op_id,
                                count,
                            });
                        }
                    }
                }
            }
        }
        NveCrdtDelta::new(self.local_peer, self.version_vector.clone(), records)
    }

    /// Extracts a causal catch-up [`NveCrdtDelta`] restricted strictly to records authored by
    /// `author` that are not yet observed by `remote_vv`, with a single-peer `VersionVector`.
    pub fn delta_since_for_peer(&self, author: PeerId, remote_vv: &VersionVector) -> NveCrdtDelta {
        let full = self.delta_since(remote_vv);
        let records = full
            .records
            .into_iter()
            .filter(|rec| is_authored_by(rec, author))
            .collect();
        let mut vv = VersionVector::new();
        let seq = self.version_vector.get(author);
        if seq > 0 {
            vv.set_max(author, seq);
        }
        NveCrdtDelta::new(author, vv, records)
    }

    /// Computes a deterministic canonical `XXH64` digest over all logical CRDT slot values
    /// (independent of local slot insertion order). Useful for convergence assertions.
    pub fn canonical_digest(&self) -> u64 {
        let mut order: Vec<(StateKey, usize)> = self
            .meta
            .iter()
            .enumerate()
            .map(|(i, m)| (m.state_key, i))
            .collect();
        order.sort_unstable_by_key(|&(k, _)| k);

        let mut h = Xxh64Hasher::new(0);
        for (key, idx) in order {
            let meta = &self.meta[idx];
            h.update_u64(key.raw());
            h.update(&[meta.kind as u8]);
            match &self.payloads[idx].data {
                SyncSlotData::Lww { register, .. } => {
                    if (meta.flags & SLOT_FLAG_HAS_VALUE) != 0 {
                        let ts = register.timestamp();
                        h.update_u64(ts.physical_ms);
                        h.update(&ts.logical.to_le_bytes());
                        h.update_u64(ts.peer_id);
                        hash_crdt_value(&mut h, register.value());
                    }
                }
                SyncSlotData::RgaList { list, .. } => {
                    h.update_u64(list.visible_len() as u64);
                    for node in list.iter_visible() {
                        h.update_u64(node.id.peer.as_u64());
                        h.update_u64(node.id.seq);
                        hash_crdt_value(&mut h, &node.value);
                    }
                }
                SyncSlotData::OrSet { u64_set, str_set } => {
                    h.update_u64(u64_set.len() as u64);
                    for &k in u64_set.iter() {
                        h.update_u64(k);
                    }
                    h.update_u64(str_set.len() as u64);
                    for s in str_set.iter() {
                        h.update_u64(s.len() as u64);
                        h.update(s.as_bytes());
                    }
                }
                SyncSlotData::PnCounter { counter, .. } => {
                    h.update_u64(counter.value() as u64);
                    for (peer, pos, neg) in counter.peer_entries() {
                        h.update_u64(peer.as_u64());
                        h.update_u64(pos);
                        h.update_u64(neg);
                    }
                }
                SyncSlotData::GCounter { counter, .. } => {
                    h.update_u64(counter.value());
                    for (peer, count) in counter.iter() {
                        h.update_u64(peer.as_u64());
                        h.update_u64(count);
                    }
                }
            }
        }
        h.digest()
    }
}

#[inline]
fn is_authored_by(rec: &CrdtRecord, author: PeerId) -> bool {
    match rec {
        CrdtRecord::LwwSet {
            op_id, timestamp, ..
        } => op_id.peer == author && timestamp.peer_id == author.as_u64(),
        CrdtRecord::GCounterSet { peer, op_id, .. }
        | CrdtRecord::PnCounterSet { peer, op_id, .. } => *peer == author && op_id.peer == author,
        CrdtRecord::OrSetAddU64 { op_id, .. } | CrdtRecord::OrSetAddString { op_id, .. } => {
            op_id.peer == author
        }
        CrdtRecord::OrSetRemove { remove_op, .. } | CrdtRecord::RgaDelete { remove_op, .. } => {
            remove_op.peer == author
        }
        CrdtRecord::RgaInsert { id, .. } => id.peer == author,
    }
}

fn hash_crdt_value(h: &mut Xxh64Hasher, val: &CrdtValue) {
    match val {
        CrdtValue::Unit => h.update(&[0]),
        CrdtValue::Bool(b) => h.update(&[1, u8::from(*b)]),
        CrdtValue::U32(v) => {
            h.update(&[2]);
            h.update_u32(*v);
        }
        CrdtValue::U64(v) => {
            h.update(&[3]);
            h.update_u64(*v);
        }
        CrdtValue::I64(v) => {
            h.update(&[4]);
            h.update_u64(*v as u64);
        }
        CrdtValue::Utf8(s) => {
            h.update(&[5]);
            h.update_u64(s.len() as u64);
            h.update(s.as_bytes());
        }
        CrdtValue::Bytes(b) => {
            h.update(&[6]);
            h.update_u64(b.len() as u64);
            h.update(b);
        }
    }
}
