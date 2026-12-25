//! Causal delta extraction (`delta_since`) and canonical convergence digest for [`SyncDoc`].

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};

use nativeview_crdt::text::{IdSpan, TextSeq};
use nativeview_crdt::{CrdtRecord, CrdtValue, NvCrdtDelta, OpId, PeerId, VersionVector};
use nativeview_hash::Xxh64Hasher;

use super::{SLOT_FLAG_HAS_VALUE, SyncDoc, SyncSlotData, SyncSlotKind};
use crate::error::SyncError;
use crate::handles::{StateKey, SyncSlotId};

/// Slot a record belongs to: `(state_key, slot_kind, namespace, wire_entity_id, field_id)`.
/// `None` for a statement, which can be about several ([`SyncDoc::each_key`]), and for
/// [`CrdtRecord::Skipped`], which touches none.
#[inline]
pub(crate) fn record_slot_spec(
    rec: &CrdtRecord,
) -> Option<(StateKey, SyncSlotKind, u16, u64, u16)> {
    let scoped = |kind, namespace: u16, entity: u64, field: u16| {
        let key = StateKey::scoped(namespace, entity, field);
        Some((key, kind, namespace, entity, field))
    };
    match rec {
        CrdtRecord::LwwSet {
            namespace,
            entity_id,
            field_id,
            ..
        } => scoped(SyncSlotKind::Lww, *namespace, *entity_id, *field_id),
        CrdtRecord::GCounterSet {
            namespace,
            entity_id,
            ..
        } => scoped(SyncSlotKind::GCounter, *namespace, *entity_id, 0),
        CrdtRecord::PnCounterSet {
            namespace,
            entity_id,
            ..
        } => scoped(SyncSlotKind::PnCounter, *namespace, *entity_id, 0),
        CrdtRecord::OrSetAddU64 { namespace, .. }
        | CrdtRecord::OrSetAddString { namespace, .. }
        | CrdtRecord::OrSetRemove { namespace, .. } => Some((
            StateKey::orset(*namespace),
            SyncSlotKind::OrSet,
            *namespace,
            0,
            0,
        )),
        CrdtRecord::RgaInsert {
            namespace, list_id, ..
        }
        | CrdtRecord::RgaDelete {
            namespace, list_id, ..
        }
        | CrdtRecord::RgaRefused {
            namespace, list_id, ..
        } => scoped(SyncSlotKind::RgaList, *namespace, *list_id, 0),
        CrdtRecord::Text {
            namespace, text_id, ..
        } => scoped(SyncSlotKind::Text, *namespace, *text_id, 0),
        CrdtRecord::Say(_) | CrdtRecord::Unsay(_) | CrdtRecord::Skipped { .. } => None,
    }
}

/// State key of the slot a record belongs to.
#[inline]
pub(crate) fn record_state_key(rec: &CrdtRecord) -> Option<StateKey> {
    record_slot_spec(rec).map(|spec| spec.0)
}

impl SyncDoc {
    /// Extracts a minimal causal [`NvCrdtDelta`] containing all slot state not yet observed
    /// by `remote_vv`, for a participant: deleted text comes without what it said
    /// ([`TextSeq::delta_since`]). To store a document, use [`Self::full_delta_since`].
    pub fn delta_since(&self, remote_vv: &VersionVector) -> NvCrdtDelta {
        self.delta_with(remote_vv, true)
    }

    /// [`Self::delta_since`] with the text of deleted characters, so that they can be brought back:
    /// for a store or another server of the same room, never for participants.
    pub fn full_delta_since(&self, remote_vv: &VersionVector) -> NvCrdtDelta {
        self.delta_with(remote_vv, false)
    }

    fn delta_with(&self, remote_vv: &VersionVector, for_participant: bool) -> NvCrdtDelta {
        let text_delta = if for_participant {
            TextSeq::delta_since
        } else {
            TextSeq::full_delta_since
        };
        let mut records = Vec::new();
        for (idx, meta) in self.meta.iter().enumerate() {
            let payload = &self.payloads[idx];
            match &payload.data {
                SyncSlotData::Lww { register, .. } => {
                    if (meta.flags & SLOT_FLAG_HAS_VALUE) != 0 && !remote_vv.contains(meta.op_id())
                    {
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
                    for (id, after_id, _) in d.refused {
                        records.push(CrdtRecord::RgaRefused {
                            namespace: meta.namespace,
                            list_id: payload.wire_entity_id,
                            id,
                            after_id,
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
                        let op_id = peer_ops.get(&peer).copied().unwrap_or(OpId::new(peer, 1));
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
                        let op_id = peer_ops.get(&peer).copied().unwrap_or(OpId::new(peer, 1));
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
                SyncSlotData::Text(text) => {
                    records.extend(text_delta(&text.seq, remote_vv).into_iter().map(|op| {
                        CrdtRecord::Text {
                            namespace: meta.namespace,
                            text_id: payload.wire_entity_id,
                            op,
                        }
                    }));
                }
            }
        }
        self.says_since(remote_vv, for_participant, &mut records);
        NvCrdtDelta::new(self.local_peer, self.version_vector.clone(), records)
            .with_units(self.units.since(remote_vv))
    }

    /// Extracts a full causal catch-up [`NvCrdtDelta`] restricted strictly to records authored by
    /// `author` that are not yet observed by `remote_vv`, with a single-peer `VersionVector`.
    pub fn delta_since_for_peer(&self, author: PeerId, remote_vv: &VersionVector) -> NvCrdtDelta {
        let full = self.full_delta_since(remote_vv);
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
        let units = full.units.into_iter();
        let units = units.filter(|unit| unit.ids.id.peer == author).collect();
        NvCrdtDelta::new(author, vv, records).with_units(units)
    }

    /// Computes a deterministic zero-allocation `XXH64` digest over this document's causal
    /// [`VersionVector`] (useful for debouncing identical anti-entropy resync snapshots).
    pub fn version_vector_digest(&self) -> u64 {
        let mut h = Xxh64Hasher::new(0x5656_4447_5354_0001);
        h.update_u64(self.version_vector.len() as u64);
        for (peer, seq) in self.version_vector.iter() {
            h.update_u64(peer.as_u64());
            h.update_u64(seq);
        }
        std::hash::Hasher::finish(&h)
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
            let has_val = (meta.flags & SLOT_FLAG_HAS_VALUE) != 0;
            match &self.payloads[idx].data {
                SyncSlotData::Lww { register, .. } => {
                    if !has_val {
                        continue;
                    }
                    h.update_u64(key.raw());
                    h.update(&[meta.kind as u8]);
                    let ts = register.timestamp();
                    h.update_u64(ts.physical_ms.0);
                    h.update(&ts.logical.to_le_bytes());
                    h.update_u64(ts.peer_id.as_u64());
                    hash_crdt_value(&mut h, register.value());
                }
                SyncSlotData::RgaList { list } => {
                    if list.visible_len() == 0 {
                        continue;
                    }
                    h.update_u64(key.raw());
                    h.update(&[meta.kind as u8]);
                    h.update_u64(list.visible_len() as u64);
                    for node in list.iter_visible() {
                        h.update_u64(node.id.peer.as_u64());
                        h.update_u64(node.id.seq);
                        hash_crdt_value(&mut h, &node.value);
                        if !self.stand(key, node.id).is_on() {
                            h.update(&[0xFF]);
                        }
                    }
                }
                SyncSlotData::OrSet { u64_set, str_set } => {
                    if u64_set.is_empty() && str_set.is_empty() {
                        continue;
                    }
                    h.update_u64(key.raw());
                    h.update(&[meta.kind as u8]);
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
                    if !has_val || counter.peer_entries().is_empty() {
                        continue;
                    }
                    h.update_u64(key.raw());
                    h.update(&[meta.kind as u8]);
                    h.update_u64(counter.value() as u64);
                    for (peer, pos, neg) in counter.peer_entries() {
                        h.update_u64(peer.as_u64());
                        h.update_u64(pos);
                        h.update_u64(neg);
                    }
                }
                SyncSlotData::GCounter { counter, .. } => {
                    if !has_val || counter.iter().next().is_none() {
                        continue;
                    }
                    h.update_u64(key.raw());
                    h.update(&[meta.kind as u8]);
                    h.update_u64(counter.value());
                    for (peer, count) in counter.iter() {
                        h.update_u64(peer.as_u64());
                        h.update_u64(count);
                    }
                }
                SyncSlotData::Text(text) => {
                    if text.seq.is_empty() {
                        continue;
                    }
                    h.update_u64(key.raw());
                    h.update(&[meta.kind as u8]);
                    h.update_u64(text.seq.len() as u64);
                    h.update(text.seq.as_str().as_bytes());
                    for span in text.seq.visible_spans() {
                        h.update_u64(span.id.peer.as_u64());
                        h.update_u64(span.id.seq);
                        h.update_u32(span.len);
                    }
                    for mark in text.seq.mark_spans() {
                        h.update_u64(mark.start as u64);
                        h.update_u64(mark.end as u64);
                        h.update(&mark.kind.to_le_bytes());
                        hash_crdt_value(&mut h, &mark.value);
                    }
                }
            }
        }
        h.digest()
    }

    /// Applies a complete causal [`NvCrdtDelta`] idempotently and merges its version vector.
    /// Returns the number of records that mutated local state.
    pub fn apply_delta(&mut self, delta: &NvCrdtDelta, now_ms: u64) -> Result<usize, SyncError> {
        self.apply_delta_with_frontier(delta, now_ms, true)
    }

    /// Applies an [`NvCrdtDelta`] atomically and idempotently:
    /// 1. Preflights every slot kind, cumulative `max_slots` cap, and multi-peer out-of-order gap
    ///    budget (incorporating `delta.version_vector` when `is_causal_catchup` is `true`) BEFORE
    ///    mutating any slot or causal frontier.
    /// 2. Batches multi-record RGA slots into one `RgaList::apply_batch` per slot (`O(N log N)`).
    /// 3. Commits all observed ops + optional causal cover in one pass (handling reverse-ordered
    ///    contiguous batches without transient gap-cap aborts).
    pub fn apply_delta_with_frontier(
        &mut self,
        delta: &NvCrdtDelta,
        now_ms: u64,
        is_causal_catchup: bool,
    ) -> Result<usize, SyncError> {
        self.returned_text.clear();
        let causal_cover = is_causal_catchup.then_some(&delta.version_vector);
        if delta.records.is_empty() {
            for unit in &delta.units {
                self.units.insert(*unit);
            }
            if let Some(cover) = causal_cover {
                self.merge_causal_frontier(cover);
            }
            return Ok(0);
        }

        self.validate_delta_slots_preflight(&delta.records)?;

        if let [rec] = delta.records.as_slice() {
            let op = [rec.op_ids()];
            self.validate_gap_budget(&op, causal_cover)?;
            let changed = self.apply_record_data(rec, now_ms)?;
            for unit in &delta.units {
                self.units.insert(*unit);
            }
            self.observe_ops_batch(&op, causal_cover);
            return Ok(usize::from(changed));
        }

        let ops: Vec<IdSpan> = delta.records.iter().map(CrdtRecord::op_ids).collect();
        self.validate_gap_budget(&ops, causal_cover)?;

        let rga_count = delta
            .records
            .iter()
            .filter(|r| {
                matches!(
                    r,
                    CrdtRecord::RgaInsert { .. } | CrdtRecord::RgaDelete { .. }
                )
            })
            .count();

        let mut applied = 0usize;
        if rga_count <= 1 {
            for rec in &delta.records {
                if self.apply_record_data(rec, now_ms)? {
                    applied += 1;
                }
            }
        } else {
            let mut rga_groups: BTreeMap<SyncSlotId, Vec<usize>> = BTreeMap::new();
            for (rec_idx, rec) in delta.records.iter().enumerate() {
                match rec {
                    CrdtRecord::RgaInsert {
                        namespace, list_id, ..
                    }
                    | CrdtRecord::RgaDelete {
                        namespace, list_id, ..
                    } => {
                        let key = StateKey::scoped(*namespace, *list_id, 0);
                        let slot =
                            self.ensure_slot(key, SyncSlotKind::RgaList, *namespace, *list_id, 0)?;
                        rga_groups.entry(slot).or_default().push(rec_idx);
                    }
                    _ => {
                        if self.apply_record_data(rec, now_ms)? {
                            applied += 1;
                        }
                    }
                }
            }
            for (slot, indices) in rga_groups {
                applied += self.apply_rga_batch_slot_data(slot, &delta.records, &indices, |_| {});
            }
        }

        for unit in &delta.units {
            self.units.insert(*unit);
        }
        self.observe_ops_batch(&ops, causal_cover);
        Ok(applied)
    }

    /// Applies one or more pre-validated RGA records targeting `slot` WITHOUT touching
    /// `version_vector` / `out_of_order_seqs`. Uses the O(1) append fast path for a single record
    /// and a single `RgaList::apply_batch` rebuild (`O(N log N)`) for multi-record bursts.
    pub(crate) fn apply_rga_batch_slot_data<R: Borrow<CrdtRecord>>(
        &mut self,
        slot: SyncSlotId,
        records: &[R],
        indices: &[usize],
        mut on_changed: impl FnMut(usize),
    ) -> usize {
        if indices.is_empty() {
            return 0;
        }
        let idx = slot.index();
        let mut last_changed_op = None;
        let mut applied = 0usize;

        if let SyncSlotData::RgaList { list } = &mut self.payloads[idx].data {
            if let &[rec_idx] = indices {
                match Borrow::<CrdtRecord>::borrow(&records[rec_idx]) {
                    CrdtRecord::RgaInsert {
                        id,
                        after_id,
                        value,
                        ..
                    } if list.insert_after(*after_id, *id, value.clone()) => {
                        applied = 1;
                        last_changed_op = Some(*id);
                        on_changed(rec_idx);
                    }
                    CrdtRecord::RgaDelete {
                        target_id,
                        remove_op,
                        ..
                    } if list.delete_with_op(*target_id, *remove_op) => {
                        applied = 1;
                        last_changed_op = Some(*remove_op);
                        on_changed(rec_idx);
                    }
                    _ => {}
                }
            } else {
                list.apply_batch(|batch| {
                    for &rec_idx in indices {
                        match Borrow::<CrdtRecord>::borrow(&records[rec_idx]) {
                            CrdtRecord::RgaInsert {
                                id,
                                after_id,
                                value,
                                ..
                            } if batch.insert_after(*after_id, *id, value.clone()) => {
                                applied += 1;
                                last_changed_op = Some(*id);
                                on_changed(rec_idx);
                            }
                            CrdtRecord::RgaDelete {
                                target_id,
                                remove_op,
                                ..
                            } if batch.delete_with_op(*target_id, *remove_op) => {
                                applied += 1;
                                last_changed_op = Some(*remove_op);
                                on_changed(rec_idx);
                            }
                            _ => {}
                        }
                    }
                });
            }
        }
        if let Some(op) = last_changed_op {
            self.finish_slot_op(slot, op);
        }
        applied
    }
}

#[inline]
fn is_authored_by(rec: &CrdtRecord, author: PeerId) -> bool {
    match rec {
        CrdtRecord::LwwSet {
            op_id, timestamp, ..
        } => op_id.peer == author && timestamp.peer_id == author,
        CrdtRecord::GCounterSet { peer, op_id, .. }
        | CrdtRecord::PnCounterSet { peer, op_id, .. } => *peer == author && op_id.peer == author,
        _ => rec.op_ids().id.peer == author,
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
