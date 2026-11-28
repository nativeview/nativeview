//! Local CRDT mutation builders and idempotent remote record/delta application for [`SyncDoc`].

use nve_interop::crdt::{
    CrdtRecord, CrdtValue, HlcTimestamp, LwwRegister, NveCrdtDelta, OpId, PeerId,
};

use super::{SyncDoc, SyncSlotData, SyncSlotKind, SLOT_FLAG_HAS_VALUE};
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::value::SyncValue;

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

    /// Adds a `u64` element to the `OrSet` at `namespace`.
    pub fn orset_add_u64(
        &mut self,
        namespace: u16,
        elem: u64,
    ) -> Result<(OpId, CrdtRecord), SyncError> {
        let op_id = self.next_op_id();
        let record = CrdtRecord::OrSetAddU64 {
            namespace,
            key: elem,
            op_id,
        };
        let _ = self.apply_record(&record, 0)?;
        Ok((op_id, record))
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
        let op_id = self.next_op_id();
        let record = CrdtRecord::OrSetAddString {
            namespace,
            key: elem,
            op_id,
        };
        let _ = self.apply_record(&record, 0)?;
        Ok((op_id, record))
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

    /// Applies one [`CrdtRecord`] idempotently, updating `version_vector`, HLC, hot metadata,
    /// and dirty queue. Returns `Ok(true)` if logical state changed.
    pub fn apply_record(&mut self, record: &CrdtRecord, now_ms: u64) -> Result<bool, SyncError> {
        match record {
            CrdtRecord::LwwSet {
                namespace,
                entity_id,
                field_id,
                op_id,
                timestamp,
                value,
            } => {
                self.observe_op(*op_id);
                if timestamp.peer_id != self.local_peer.as_u64() {
                    let _ = self.hlc.receive(now_ms, *timestamp);
                }
                let key = StateKey::scoped(*namespace, *entity_id, *field_id);
                let slot =
                    self.ensure_slot(key, SyncSlotKind::Lww, *namespace, *entity_id, *field_id)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::Lww { register, cached } => {
                        let first = (self.meta[idx].flags & SLOT_FLAG_HAS_VALUE) == 0;
                        let updated = if first && *timestamp == HlcTimestamp::ZERO {
                            *register = LwwRegister::new(value.clone(), *timestamp);
                            true
                        } else {
                            register.set(value.clone(), *timestamp)
                        };
                        if updated {
                            *cached = None;
                        }
                        updated
                    }
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::Lww,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    let m = &mut self.meta[idx];
                    m.hlc_ms = timestamp.physical_ms;
                    m.hlc_logical = timestamp.logical;
                    m.hlc_peer = PeerId::new(timestamp.peer_id);
                    m.op_seq = op_id.seq;
                    m.op_peer = op_id.peer;
                    m.flags |= SLOT_FLAG_HAS_VALUE;
                    self.mark_slot_dirty(slot);
                }
                Ok(changed)
            }
            CrdtRecord::GCounterSet {
                namespace,
                entity_id,
                peer,
                op_id,
                count,
            } => {
                self.observe_op(*op_id);
                let key = StateKey::scoped(*namespace, *entity_id, 0);
                let slot =
                    self.ensure_slot(key, SyncSlotKind::GCounter, *namespace, *entity_id, 0)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::GCounter { counter, peer_ops } => {
                        let raised = counter.set_peer_count(*peer, *count);
                        peer_ops
                            .entry(*peer)
                            .and_modify(|cur| {
                                if *op_id > *cur {
                                    *cur = *op_id;
                                }
                            })
                            .or_insert(*op_id);
                        raised
                    }
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::GCounter,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    self.finish_slot_op(slot, *op_id);
                }
                Ok(changed)
            }
            CrdtRecord::PnCounterSet {
                namespace,
                entity_id,
                peer,
                op_id,
                pos,
                neg,
            } => {
                self.observe_op(*op_id);
                let key = StateKey::scoped(*namespace, *entity_id, 0);
                let slot =
                    self.ensure_slot(key, SyncSlotKind::PnCounter, *namespace, *entity_id, 0)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::PnCounter { counter, peer_ops } => {
                        let raised = counter.merge_peer(*peer, *pos, *neg);
                        peer_ops
                            .entry(*peer)
                            .and_modify(|cur| {
                                if *op_id > *cur {
                                    *cur = *op_id;
                                }
                            })
                            .or_insert(*op_id);
                        raised
                    }
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::PnCounter,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    self.finish_slot_op(slot, *op_id);
                }
                Ok(changed)
            }
            CrdtRecord::OrSetAddU64 {
                namespace,
                key: elem,
                op_id,
            } => {
                self.observe_op(*op_id);
                let key = StateKey::orset(*namespace);
                let slot = self.ensure_slot(key, SyncSlotKind::OrSet, *namespace, 0, 0)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::OrSet { u64_set, .. } => u64_set.add(*elem, *op_id),
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::OrSet,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    self.finish_slot_op(slot, *op_id);
                }
                Ok(changed)
            }
            CrdtRecord::OrSetAddString {
                namespace,
                key: elem,
                op_id,
            } => {
                self.observe_op(*op_id);
                let key = StateKey::orset(*namespace);
                let slot = self.ensure_slot(key, SyncSlotKind::OrSet, *namespace, 0, 0)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::OrSet { str_set, .. } => str_set.add(elem.clone(), *op_id),
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::OrSet,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    self.finish_slot_op(slot, *op_id);
                }
                Ok(changed)
            }
            CrdtRecord::OrSetRemove {
                namespace,
                removed_tag,
                remove_op,
            } => {
                self.observe_op(*remove_op);
                let key = StateKey::orset(*namespace);
                let slot = self.ensure_slot(key, SyncSlotKind::OrSet, *namespace, 0, 0)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::OrSet { u64_set, str_set } => {
                        let a = u64_set.remove_tag(*removed_tag, *remove_op);
                        let b = str_set.remove_tag(*removed_tag, *remove_op);
                        a || b
                    }
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::OrSet,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    self.finish_slot_op(slot, *remove_op);
                }
                Ok(changed)
            }
            CrdtRecord::RgaInsert {
                namespace,
                list_id,
                id,
                after_id,
                value,
            } => {
                self.observe_op(*id);
                let key = StateKey::scoped(*namespace, *list_id, 0);
                let slot =
                    self.ensure_slot(key, SyncSlotKind::RgaList, *namespace, *list_id, 0)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::RgaList { list, cached } => {
                        let ins = list.insert_after(*after_id, *id, value.clone());
                        if ins {
                            *cached = None;
                        }
                        ins
                    }
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::RgaList,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    self.finish_slot_op(slot, *id);
                }
                Ok(changed)
            }
            CrdtRecord::RgaDelete {
                namespace,
                list_id,
                target_id,
                remove_op,
            } => {
                self.observe_op(*remove_op);
                let key = StateKey::scoped(*namespace, *list_id, 0);
                let slot =
                    self.ensure_slot(key, SyncSlotKind::RgaList, *namespace, *list_id, 0)?;
                let idx = slot.index();
                let changed = match &mut self.payloads[idx].data {
                    SyncSlotData::RgaList { list, cached } => {
                        let del = list.delete_with_op(*target_id, *remove_op);
                        if del {
                            *cached = None;
                        }
                        del
                    }
                    _ => {
                        return Err(SyncError::SlotKindMismatch {
                            key,
                            expected: SyncSlotKind::RgaList,
                            actual: self.meta[idx].kind,
                        });
                    }
                };
                if changed {
                    self.finish_slot_op(slot, *remove_op);
                }
                Ok(changed)
            }
        }
    }

    /// Applies a complete causal [`NveCrdtDelta`] idempotently and merges its version vector.
    /// Returns the number of records that mutated local state.
    pub fn apply_delta(&mut self, delta: &NveCrdtDelta, now_ms: u64) -> Result<usize, SyncError> {
        self.apply_delta_with_frontier(delta, now_ms, true)
    }

    /// Applies an [`NveCrdtDelta`] idempotently. Merges `delta.version_vector` into the local
    /// causal frontier ONLY when `is_causal_catchup` is `true` (`SYNC_FLAG_FULL_SNAPSHOT`);
    /// incremental deltas advance `version_vector` strictly per-record without skipping gaps.
    pub fn apply_delta_with_frontier(
        &mut self,
        delta: &NveCrdtDelta,
        now_ms: u64,
        is_causal_catchup: bool,
    ) -> Result<usize, SyncError> {
        let mut applied = 0usize;
        for rec in &delta.records {
            if self.apply_record(rec, now_ms)? {
                applied += 1;
            }
        }
        if is_causal_catchup {
            self.merge_causal_frontier(&delta.version_vector);
        }
        Ok(applied)
    }

    #[inline]
    fn finish_slot_op(&mut self, slot: crate::handles::SyncSlotId, op_id: OpId) {
        let m = &mut self.meta[slot.index()];
        m.op_seq = op_id.seq;
        m.op_peer = op_id.peer;
        m.flags |= SLOT_FLAG_HAS_VALUE;
        self.mark_slot_dirty(slot);
    }
}
