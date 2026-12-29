//! Local CRDT mutation builders and idempotent remote record/delta application for [`SyncDoc`].

use nativeview_crdt::says::{Effects, Slot};
use nativeview_crdt::text::TextOp;
use nativeview_crdt::{CrdtRecord, CrdtValue, HlcTimestamp, LwwRegister, OpId};

use super::delta::record_slot_spec;
use super::text::apply_text_op;
use super::{
    SLOT_FLAG_HAS_VALUE, SyncDoc, SyncSlotData, SyncSlotKind, SyncSlotMeta, SyncSlotPayload,
};
use crate::error::SyncError;
use crate::handles::{StateKey, SyncSlotId};
use crate::value::SyncValue;

#[inline]
fn stamp_slot_op(meta: &mut SyncSlotMeta, op_id: OpId) {
    meta.op_seq = op_id.seq;
    meta.op_peer = op_id.peer;
    meta.flags |= SLOT_FLAG_HAS_VALUE;
}

/// Applies `record` directly into a validated `(meta, payload)` slot pair without touching
/// `version_vector`, `hlc`, or dirty queues. Shared by [`SyncDoc::apply_record_data`] and
/// [`super::SlotSnapshot::apply_record_in_place`].
pub(crate) fn apply_record_to_slot_inner(
    meta: &mut SyncSlotMeta,
    payload: &mut SyncSlotPayload,
    record: &CrdtRecord,
    effects: Effects<'_>,
) -> Result<bool, SyncError> {
    let key = meta.state_key;
    match record {
        CrdtRecord::LwwSet {
            op_id,
            timestamp,
            value,
            ..
        } => {
            let SyncSlotData::Lww { register, cached } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::Lww,
                    actual: meta.kind,
                });
            };
            let first = (meta.flags & SLOT_FLAG_HAS_VALUE) == 0;
            let changed = if first && *timestamp == HlcTimestamp::ZERO {
                *register = LwwRegister::new(value.clone(), *timestamp);
                true
            } else {
                register.set(value.clone(), *timestamp)
            };
            if changed {
                *cached = None;
                meta.hlc_ms = timestamp.physical_ms.0;
                meta.hlc_logical = timestamp.logical;
                meta.hlc_peer = timestamp.peer_id;
                stamp_slot_op(meta, *op_id);
            }
            Ok(changed)
        }
        CrdtRecord::GCounterSet {
            peer, op_id, count, ..
        } => {
            let SyncSlotData::GCounter { counter, peer_ops } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::GCounter,
                    actual: meta.kind,
                });
            };
            let changed = counter.set_peer_count(*peer, *count);
            peer_ops
                .entry(*peer)
                .and_modify(|cur| {
                    if *op_id > *cur {
                        *cur = *op_id;
                    }
                })
                .or_insert(*op_id);
            if changed {
                stamp_slot_op(meta, *op_id);
            }
            Ok(changed)
        }
        CrdtRecord::PnCounterSet {
            peer,
            op_id,
            pos,
            neg,
            ..
        } => {
            let SyncSlotData::PnCounter { counter, peer_ops } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::PnCounter,
                    actual: meta.kind,
                });
            };
            let changed = counter.merge_peer(*peer, *pos, *neg);
            peer_ops
                .entry(*peer)
                .and_modify(|cur| {
                    if *op_id > *cur {
                        *cur = *op_id;
                    }
                })
                .or_insert(*op_id);
            if changed {
                stamp_slot_op(meta, *op_id);
            }
            Ok(changed)
        }
        CrdtRecord::OrSetAddU64 {
            key: elem, op_id, ..
        } => {
            let SyncSlotData::OrSet { u64_set, .. } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::OrSet,
                    actual: meta.kind,
                });
            };
            let changed = u64_set.add(*elem, *op_id);
            if changed {
                stamp_slot_op(meta, *op_id);
            }
            Ok(changed)
        }
        CrdtRecord::OrSetAddString {
            key: elem, op_id, ..
        } => {
            let SyncSlotData::OrSet { str_set, .. } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::OrSet,
                    actual: meta.kind,
                });
            };
            let changed = str_set.add(elem.clone(), *op_id);
            if changed {
                stamp_slot_op(meta, *op_id);
            }
            Ok(changed)
        }
        CrdtRecord::OrSetRemove {
            removed_tag,
            remove_op,
            ..
        } => {
            let SyncSlotData::OrSet { u64_set, str_set } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::OrSet,
                    actual: meta.kind,
                });
            };
            let a = u64_set.remove_tag(*removed_tag, *remove_op);
            let b = str_set.remove_tag(*removed_tag, *remove_op);
            let changed = a || b;
            if changed {
                stamp_slot_op(meta, *remove_op);
            }
            Ok(changed)
        }
        CrdtRecord::RgaInsert {
            id,
            after_id,
            value,
            ..
        } => {
            let SyncSlotData::RgaList { list } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::RgaList,
                    actual: meta.kind,
                });
            };
            let changed = list.insert_after(*after_id, *id, value.clone());
            if changed {
                stamp_slot_op(meta, *id);
            }
            Ok(changed)
        }
        CrdtRecord::RgaDelete {
            target_id,
            remove_op,
            ..
        } => {
            let SyncSlotData::RgaList { list } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::RgaList,
                    actual: meta.kind,
                });
            };
            let changed = list.delete_with_op(*target_id, *remove_op);
            if changed {
                stamp_slot_op(meta, *remove_op);
            }
            Ok(changed)
        }
        CrdtRecord::Text { op, .. } => {
            let SyncSlotData::Text(text) = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::Text,
                    actual: meta.kind,
                });
            };
            let changed = apply_text_op(text, op, effects)?;
            if changed {
                stamp_slot_op(meta, op.op_ids().last());
            }
            Ok(changed)
        }
        CrdtRecord::RgaRefused { id, after_id, .. } => {
            let SyncSlotData::RgaList { list } = &mut payload.data else {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::RgaList,
                    actual: meta.kind,
                });
            };
            Ok(list.insert_refused(*after_id, *id, CrdtValue::Unit))
        }
        CrdtRecord::Say(_) | CrdtRecord::Unsay(_) | CrdtRecord::Skipped { .. } => Ok(false),
    }
}

/// Wall-clock timestamp a record orders itself by, if it has one.
pub(crate) fn record_timestamp(record: &CrdtRecord) -> Option<HlcTimestamp> {
    match record {
        CrdtRecord::LwwSet { timestamp, .. }
        | CrdtRecord::Text {
            op: TextOp::Mark { timestamp, .. },
            ..
        } => Some(*timestamp),
        _ => None,
    }
}

impl SyncDoc {
    /// Local LWW write encoding `value` via [`SyncValue`]; returns the emitted [`CrdtRecord`].
    pub fn set_lww<T: SyncValue>(
        &mut self,
        key: StateKey,
        value: &T,
        now_ms: u64,
    ) -> Result<CrdtRecord, SyncError> {
        let raw = value.to_crdt_value()?;
        self.set_lww_raw(key, raw, now_ms)
    }

    /// Local LWW write with a pre-encoded [`CrdtValue`]; returns the emitted [`CrdtRecord`].
    pub fn set_lww_raw(
        &mut self,
        key: StateKey,
        value: CrdtValue,
        now_ms: u64,
    ) -> Result<CrdtRecord, SyncError> {
        self.validate_slot_access(key, SyncSlotKind::Lww)?;
        let op_id = self.next_op_id();
        let timestamp = self.hlc.tick(now_ms);
        let record = CrdtRecord::LwwSet {
            namespace: 0,
            entity_id: key.raw(),
            field_id: 0,
            op_id,
            timestamp,
            value,
        };
        let _ = self.apply_record(&record, now_ms)?;
        Ok(record)
    }

    /// Appends `value` to the end of an RGA list and returns `(op_id, record)`.
    pub fn rga_push<T: SyncValue>(
        &mut self,
        key: StateKey,
        value: &T,
    ) -> Result<(OpId, CrdtRecord), SyncError> {
        let after_id = self
            .read_rga_visible_ids(key)
            .and_then(|s| s.last().copied());
        self.rga_insert_after(key, after_id, value)
    }

    /// Inserts `value` immediately after `after_id` (`None` = head) in an RGA list.
    pub fn rga_insert_after<T: SyncValue>(
        &mut self,
        key: StateKey,
        after_id: Option<OpId>,
        value: &T,
    ) -> Result<(OpId, CrdtRecord), SyncError> {
        self.validate_slot_access(key, SyncSlotKind::RgaList)?;
        let raw = value.to_crdt_value()?;
        let id = self.next_op_id();
        let record = CrdtRecord::RgaInsert {
            namespace: 0,
            list_id: key.raw(),
            id,
            after_id,
            value: raw,
        };
        let _ = self.apply_record(&record, 0)?;
        Ok((id, record))
    }

    /// Inserts `value` at visible position `index` (clamped) in an RGA list.
    pub fn rga_insert_at<T: SyncValue>(
        &mut self,
        key: StateKey,
        index: usize,
        value: &T,
    ) -> Result<(OpId, CrdtRecord), SyncError> {
        let after_id = if index == 0 {
            None
        } else {
            self.read_rga_visible_ids(key).and_then(|vis| {
                if vis.is_empty() {
                    None
                } else {
                    vis.get((index - 1).min(vis.len() - 1)).copied()
                }
            })
        };
        self.rga_insert_after(key, after_id, value)
    }

    /// Tombstones `target_id` inside an RGA list.
    pub fn rga_delete(&mut self, key: StateKey, target_id: OpId) -> Result<CrdtRecord, SyncError> {
        self.validate_slot_access(key, SyncSlotKind::RgaList)?;
        let remove_op = self.next_op_id();
        let record = CrdtRecord::RgaDelete {
            namespace: 0,
            list_id: key.raw(),
            target_id,
            remove_op,
        };
        let _ = self.apply_record(&record, 0)?;
        Ok(record)
    }

    /// Increments a `PnCounter` slot for `local_peer` by `delta`.
    pub fn pn_increment(&mut self, key: StateKey, delta: u64) -> Result<CrdtRecord, SyncError> {
        self.pn_apply(key, delta, 0)
    }

    /// Decrements a `PnCounter` slot for `local_peer` by `delta`.
    pub fn pn_decrement(&mut self, key: StateKey, delta: u64) -> Result<CrdtRecord, SyncError> {
        self.pn_apply(key, 0, delta)
    }

    fn pn_apply(&mut self, key: StateKey, inc: u64, dec: u64) -> Result<CrdtRecord, SyncError> {
        let slot = self.ensure_slot(key, SyncSlotKind::PnCounter, 0, key.raw(), 0)?;
        let peer = self.local_peer;
        let (pos, neg) = match &self.payloads[slot.index()].data {
            SyncSlotData::PnCounter { counter, .. } => {
                let (p, n) = counter.peer_counts(peer);
                (p.saturating_add(inc), n.saturating_add(dec))
            }
            _ => {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::PnCounter,
                    actual: self.meta[slot.index()].kind,
                });
            }
        };
        let op_id = self.next_op_id();
        let record = CrdtRecord::PnCounterSet {
            namespace: 0,
            entity_id: key.raw(),
            peer,
            op_id,
            pos,
            neg,
        };
        let _ = self.apply_record(&record, 0)?;
        Ok(record)
    }

    /// Increments a `GCounter` slot for `local_peer` by `delta`.
    pub fn gcounter_increment(
        &mut self,
        key: StateKey,
        delta: u64,
    ) -> Result<CrdtRecord, SyncError> {
        let slot = self.ensure_slot(key, SyncSlotKind::GCounter, 0, key.raw(), 0)?;
        let peer = self.local_peer;
        let count = match &self.payloads[slot.index()].data {
            SyncSlotData::GCounter { counter, .. } => {
                counter.peer_count(peer).saturating_add(delta)
            }
            _ => {
                return Err(SyncError::SlotKindMismatch {
                    key,
                    expected: SyncSlotKind::GCounter,
                    actual: self.meta[slot.index()].kind,
                });
            }
        };
        let op_id = self.next_op_id();
        let record = CrdtRecord::GCounterSet {
            namespace: 0,
            entity_id: key.raw(),
            peer,
            op_id,
            count,
        };
        let _ = self.apply_record(&record, 0)?;
        Ok(record)
    }

    fn orset_add(
        &mut self,
        namespace: u16,
        make_record: impl FnOnce(OpId) -> CrdtRecord,
    ) -> Result<(OpId, CrdtRecord), SyncError> {
        self.validate_slot_access(StateKey::orset(namespace), SyncSlotKind::OrSet)?;
        let op_id = self.next_op_id();
        let record = make_record(op_id);
        let _ = self.apply_record(&record, 0)?;
        Ok((op_id, record))
    }

    /// Adds a `u64` element to the `OrSet` at `namespace`.
    pub fn orset_add_u64(
        &mut self,
        namespace: u16,
        elem: u64,
    ) -> Result<(OpId, CrdtRecord), SyncError> {
        self.orset_add(namespace, |op_id| CrdtRecord::OrSetAddU64 {
            namespace,
            key: elem,
            op_id,
        })
    }

    /// Removes all observed tags for `elem` in the `u64` `OrSet` at `namespace`.
    pub fn orset_remove_u64(
        &mut self,
        namespace: u16,
        elem: u64,
    ) -> Result<Vec<CrdtRecord>, SyncError> {
        let tags: Vec<OpId> = self
            .read_orset_u64(namespace)
            .and_then(|s| s.active_tags(&elem))
            .map(|t| t.iter().copied().collect())
            .unwrap_or_default();
        self.emit_orset_removes(namespace, &tags)
    }

    /// Adds a UTF-8 string element to the `OrSet` at `namespace`.
    pub fn orset_add_string(
        &mut self,
        namespace: u16,
        elem: String,
    ) -> Result<(OpId, CrdtRecord), SyncError> {
        self.orset_add(namespace, |op_id| CrdtRecord::OrSetAddString {
            namespace,
            key: elem,
            op_id,
        })
    }

    /// Removes all observed tags for `elem` in the `String` `OrSet` at `namespace`.
    pub fn orset_remove_string(
        &mut self,
        namespace: u16,
        elem: &str,
    ) -> Result<Vec<CrdtRecord>, SyncError> {
        let owned = elem.to_owned();
        let tags: Vec<OpId> = self
            .read_orset_string(namespace)
            .and_then(|s| s.active_tags(&owned))
            .map(|t| t.iter().copied().collect())
            .unwrap_or_default();
        self.emit_orset_removes(namespace, &tags)
    }

    fn emit_orset_removes(
        &mut self,
        namespace: u16,
        tags: &[OpId],
    ) -> Result<Vec<CrdtRecord>, SyncError> {
        if !tags.is_empty() {
            self.validate_slot_access(StateKey::orset(namespace), SyncSlotKind::OrSet)?;
        }
        let mut records = Vec::with_capacity(tags.len());
        for &tag in tags {
            let remove_op = self.next_op_id();
            let rec = CrdtRecord::OrSetRemove {
                namespace,
                removed_tag: tag,
                remove_op,
            };
            let _ = self.apply_record(&rec, 0)?;
            records.push(rec);
        }
        Ok(records)
    }

    /// Applies CRDT slot data and HLC clock update for `record` WITHOUT checking or mutating
    /// `version_vector` / `out_of_order_seqs`. Batch callers must preflight and commit causal
    /// tracking via `validate_gap_budget` and `observe_ops_batch`.
    pub(crate) fn apply_record_data(
        &mut self,
        record: &CrdtRecord,
        now_ms: u64,
    ) -> Result<bool, SyncError> {
        let Some((key, kind, ns, wire_entity_id, field_id)) = record_slot_spec(record) else {
            return self.apply_say(record);
        };
        self.validate_slot_access(key, kind)?;
        if let Some(timestamp) = record_timestamp(record)
            && timestamp.peer_id != self.local_peer
        {
            let _ = self.hlc.receive(now_ms, timestamp);
        }
        let slot = self.ensure_slot(key, kind, ns, wire_entity_id, field_id)?;
        let idx = slot.index();
        let name = Slot {
            namespace: ns,
            entity: wire_entity_id,
        };
        let changed = apply_record_to_slot_inner(
            &mut self.meta[idx],
            &mut self.payloads[idx],
            record,
            Effects::new(&self.says, name),
        )?;
        if changed {
            if let SyncSlotData::Text(text) = &mut self.payloads[idx].data {
                let returned = text.seq.returned().iter();
                self.returned_text.extend(returned.map(|&span| (key, span)));
            }
            self.mark_slot_dirty(slot);
        }
        Ok(changed)
    }

    /// Applies one [`CrdtRecord`] idempotently, validating slot kind, slot capacity, and
    /// out-of-order gap budget atomically BEFORE mutating `version_vector`, HLC, or slab state.
    /// Returns `Ok(true)` if logical state changed.
    pub fn apply_record(&mut self, record: &CrdtRecord, now_ms: u64) -> Result<bool, SyncError> {
        if let Some((key, kind, ..)) = record_slot_spec(record) {
            self.validate_slot_access(key, kind)?;
        }
        self.can_observe_ops(record.op_ids())?;
        let changed = self.apply_record_data(record, now_ms)?;
        self.observe_ops(record.op_ids());
        Ok(changed)
    }

    #[inline]
    pub(crate) fn finish_slot_op(&mut self, slot: SyncSlotId, op_id: OpId) {
        stamp_slot_op(&mut self.meta[slot.index()], op_id);
        self.mark_slot_dirty(slot);
    }
}
