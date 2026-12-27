//! Slot-level snapshot/restore for [`SyncDoc`] (supporting lazy per-slot client rollback on
//! `SyncReject`).

use std::collections::BTreeMap;

use nativeview_crdt::says::Effects;
use nativeview_crdt::{CrdtRecord, CrdtValue, PeerId, RgaList, VersionVector};

use super::delta::record_slot_spec;
use super::ops::apply_record_to_slot_inner;
use super::{
    SLOT_FLAG_HAS_VALUE, SLOT_FLAG_IN_DIRTY_QUEUE, SyncDoc, SyncSlotData, SyncSlotKind,
    SyncSlotMeta, SyncSlotPayload,
};
use crate::error::SyncError;
use crate::handles::{MaybeSend, MaybeSync, Shared, SharedAny, StateKey, SyncSlotId};
use crate::value::SyncValue;

/// Cloned snapshot of a single [`SyncDoc`] slot (metadata + cold payload) used by
/// [`crate::SyncClient`] to roll back rejected optimistic mutations cleanly.
#[derive(Clone)]
pub(crate) struct SlotSnapshot {
    pub(crate) meta: SyncSlotMeta,
    pub(crate) payload: SyncSlotPayload,
}

impl SlotSnapshot {
    /// Applies `rec` directly onto a single-slot backup in place without constructing a
    /// temporary `SyncDoc` or `HashMap`. Initializes the snapshot when `backup` is `None`.
    pub(crate) fn apply_record_in_place(
        backup: &mut Option<Self>,
        rec: &CrdtRecord,
        room_epoch: u32,
    ) {
        let Some((key, kind, ns, wire_entity_id, field_id)) = record_slot_spec(rec) else {
            return;
        };
        if backup.is_none() {
            let mut meta = SyncSlotMeta::new(key, kind, ns, field_id, room_epoch);
            let mut payload = SyncSlotPayload::empty(kind, wire_entity_id);
            if apply_record_to_slot_inner(&mut meta, &mut payload, rec, Effects::default()).is_ok()
                && (meta.flags & SLOT_FLAG_HAS_VALUE) != 0
            {
                *backup = Some(Self { meta, payload });
            }
            return;
        }
        if let Some(snap) = backup.as_mut() {
            let _ = apply_record_to_slot_inner(
                &mut snap.meta,
                &mut snap.payload,
                rec,
                Effects::default(),
            );
        }
    }
}

impl SyncDoc {
    /// Ensures a dense [`SyncSlotId`] exists for `key` with expected `kind` (without marking a
    /// value committed), enabling reactive bridges to pre-bind stable slot signals before the
    /// first local write or remote delta arrives.
    #[inline]
    pub fn ensure_slot_for_key(
        &mut self,
        key: StateKey,
        kind: SyncSlotKind,
    ) -> Result<SyncSlotId, SyncError> {
        self.ensure_slot(key, kind, 0, key.raw(), 0)
    }

    /// Reads and caches a typed `Shared<T>` directly by dense [`SyncSlotId`] (O(1) slice index,
    /// zero HashMap lookup, zero decode/alloc on warm cache hit).
    pub fn read_lww_typed_slot<T>(
        &mut self,
        slot: SyncSlotId,
    ) -> Result<Option<Shared<T>>, SyncError>
    where
        T: SyncValue + MaybeSend + MaybeSync + 'static,
    {
        let idx = slot.index();
        let Some(meta) = self.meta.get(idx) else {
            return Ok(None);
        };
        if (meta.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return Ok(None);
        }
        let key = meta.state_key;
        let actual = meta.kind;
        let SyncSlotData::Lww { register, cached } = &mut self.payloads[idx].data else {
            return Err(SyncError::SlotKindMismatch {
                key,
                expected: SyncSlotKind::Lww,
                actual,
            });
        };
        if let Some(any) = cached.as_ref()
            && let Some(hit) = any.downcast::<T>()
        {
            return Ok(Some(hit));
        }
        let decoded = T::from_crdt_value(register.value())?;
        let shared = Shared::new(decoded);
        *cached = Some(SharedAny::from_shared(Shared::clone(&shared)));
        Ok(Some(shared))
    }

    /// O(1) slice-indexed read of an RGA list slot (zero HashMap lookup).
    #[inline]
    pub fn read_rga_slot(&self, slot: SyncSlotId) -> Option<&RgaList<CrdtValue>> {
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::RgaList { list } => Some(list),
            _ => None,
        }
    }

    /// O(1) slice-indexed read of a `PnCounter` slot (zero HashMap lookup).
    #[inline]
    pub fn read_pn_counter_slot(&self, slot: SyncSlotId) -> Option<i64> {
        let meta = self.meta.get(slot.index())?;
        if (meta.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return None;
        }
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::PnCounter { counter, .. } => Some(counter.value()),
            _ => None,
        }
    }

    /// Captures a clone of `key`'s current slot state, or `None` if the slot does not exist
    /// or currently holds no value (`!SLOT_FLAG_HAS_VALUE`).
    pub(crate) fn snapshot_slot(&self, key: StateKey) -> Option<SlotSnapshot> {
        let slot = self.slot_for_key(key)?;
        let idx = slot.index();
        let meta = self.meta[idx];
        if (meta.flags & SLOT_FLAG_HAS_VALUE) == 0 {
            return None;
        }
        Some(SlotSnapshot {
            meta,
            payload: self.payloads[idx].clone(),
        })
    }

    /// Inserts or overwrites a slot directly from `snapshot` during rollback restore.
    fn insert_snapshot(&mut self, snapshot: SlotSnapshot) {
        let key = snapshot.meta.state_key;
        if let Ok(slot) = self.ensure_slot(
            key,
            snapshot.meta.kind,
            snapshot.meta.namespace,
            snapshot.payload.wire_entity_id,
            snapshot.meta.field_id,
        ) {
            let idx = slot.index();
            let mut m = snapshot.meta;
            m.flags &= !SLOT_FLAG_IN_DIRTY_QUEUE;
            self.meta[idx] = m;
            self.payloads[idx] = snapshot.payload;
        }
    }

    /// Restores `key` to `snapshot`, or clears the slot back to an empty state if `snapshot` is
    /// `None` (keeping dense `SyncSlotId` indices stable and marking the slot dirty for observers).
    pub(crate) fn restore_slot(&mut self, key: StateKey, snapshot: Option<SlotSnapshot>) {
        let Some(slot) = self.slot_for_key(key) else {
            if let Some(snap) = snapshot {
                self.insert_snapshot(snap);
                if let Some(new_slot) = self.slot_for_key(key) {
                    self.mark_slot_dirty(new_slot);
                }
            }
            return;
        };
        let idx = slot.index();
        let preserved_subs = self.meta[idx].subscriber_count;
        let preserved_ver = self.meta[idx].data_version;
        let preserved_dirty = self.meta[idx].flags & SLOT_FLAG_IN_DIRTY_QUEUE;

        match snapshot {
            Some(snap) => {
                let mut m = snap.meta;
                m.subscriber_count = preserved_subs;
                m.data_version = preserved_ver;
                m.flags = (m.flags & !SLOT_FLAG_IN_DIRTY_QUEUE) | preserved_dirty;
                self.meta[idx] = m;
                self.payloads[idx] = snap.payload;
            }
            None => {
                let kind = self.meta[idx].kind;
                let ns = self.meta[idx].namespace;
                let field_id = self.meta[idx].field_id;
                let mut fresh = SyncSlotMeta::new(key, kind, ns, field_id, self.room_epoch);
                fresh.subscriber_count = preserved_subs;
                fresh.data_version = preserved_ver;
                fresh.flags |= preserved_dirty;
                let wire_entity_id = self.payloads[idx].wire_entity_id;
                self.meta[idx] = fresh;
                self.payloads[idx] = SyncSlotPayload::empty(kind, wire_entity_id);
            }
        }
        self.mark_slot_dirty(slot);
    }

    /// Resets all slot values and `version_vector` in place while preserving dense [`SyncSlotId`]
    /// bindings, `subscriber_count`, `local_peer`, `hlc`, `next_seq`, `room_epoch`, and caps,
    /// marking every existing slot dirty so reactive UI hooks wake cleanly.
    pub(crate) fn reset_all_slots_keep_clock(&mut self) {
        self.note_doc_reset();
        let len = self.meta.len();
        for idx in 0..len {
            let old = self.meta[idx];
            let wire_entity_id = self.payloads[idx].wire_entity_id;
            let mut fresh = SyncSlotMeta::new(
                old.state_key,
                old.kind,
                old.namespace,
                old.field_id,
                self.room_epoch,
            );
            fresh.subscriber_count = old.subscriber_count;
            fresh.data_version = old.data_version;
            fresh.flags |= old.flags & SLOT_FLAG_IN_DIRTY_QUEUE;
            self.meta[idx] = fresh;
            match &mut self.payloads[idx].data {
                // Observers of a text hold a revision of this slot; they must notice the reset.
                SyncSlotData::Text(text) => text.reset(),
                data => *data = SyncSlotPayload::empty(old.kind, wire_entity_id).data,
            }
            self.mark_slot_dirty(SyncSlotId::new(idx as u32));
        }
        self.version_vector = VersionVector::new();
        self.out_of_order_seqs.clear();
        self.units.clear();
        self.says.clear();
    }

    /// Lossless exact clone of this document (preserving `instance_id`, `hlc`, `dirty_slots`,
    /// `dirty_bitset`, `recent_edits`, `returned_text`, `edit_rev`, and causal state) for atomic
    /// rollback in [`crate::Room`].
    pub(crate) fn clone_exact(&self) -> Self {
        Self {
            instance_id: self.instance_id,
            local_peer: self.local_peer,
            hlc: self.hlc,
            next_seq: self.next_seq,
            version_vector: self.version_vector.clone(),
            out_of_order_seqs: self.out_of_order_seqs.clone(),
            max_slots: self.max_slots,
            max_out_of_order_gaps_per_peer: self.max_out_of_order_gaps_per_peer,
            room_epoch: self.room_epoch,
            meta: self.meta.clone(),
            payloads: self.payloads.clone(),
            key_index: self.key_index.clone(),
            dirty_slots: self.dirty_slots.clone(),
            dirty_bitset: self.dirty_bitset.clone(),
            returned_text: self.returned_text.clone(),
            units: self.units.clone(),
            says: self.says.clone(),
            edit_rev: self.edit_rev,
            recent_edits: self.recent_edits.clone(),
            compacted_through: self.compacted_through.clone(),
        }
    }

    /// Creates a fast in-memory clone of this document attributed to `peer` (for policy-checked
    /// server-side staging without full wire encode/decode).
    pub fn clone_as_peer(&self, peer: PeerId) -> Self {
        let mut meta = self.meta.clone();
        for m in &mut meta {
            m.flags &= !SLOT_FLAG_IN_DIRTY_QUEUE;
        }
        let mut hlc = nativeview_crdt::HlcClock::new(peer);
        let room_ts = self.hlc.last_timestamp();
        if room_ts.physical_ms.0 > 0 || room_ts.logical > 0 {
            let _ = hlc.receive(room_ts.physical_ms.0, room_ts);
        }
        Self {
            instance_id: super::next_doc_instance_id(),
            local_peer: peer,
            hlc,
            next_seq: self.last_known_seq(peer).saturating_add(1),
            version_vector: self.version_vector.clone(),
            out_of_order_seqs: self.out_of_order_seqs.clone(),
            max_slots: self.max_slots,
            max_out_of_order_gaps_per_peer: self.max_out_of_order_gaps_per_peer,
            room_epoch: self.room_epoch,
            meta,
            payloads: self.payloads.clone(),
            key_index: self.key_index.clone(),
            dirty_slots: Vec::new(),
            dirty_bitset: vec![0u64; self.dirty_bitset.len()],
            returned_text: Vec::new(),
            units: self.units.clone(),
            says: self.says.clone(),
            edit_rev: self.edit_rev,
            recent_edits: std::collections::VecDeque::with_capacity(super::MAX_RECENT_EDITS),
            compacted_through: self.compacted_through.clone(),
        }
    }

    /// Atomically validates slot kind compatibility (against existing slots and intra-delta
    /// duplicates) and cumulative `max_slots` capacity BEFORE any slot allocation or mutation.
    /// Zero heap allocations for single-record deltas.
    pub(crate) fn validate_delta_slots_preflight(
        &self,
        records: &[CrdtRecord],
    ) -> Result<(), SyncError> {
        if records.len() <= 1 {
            if let Some((key, kind, ..)) = records.first().and_then(record_slot_spec) {
                self.validate_slot_access(key, kind)?;
            }
            return Ok(());
        }
        let mut pending_new: BTreeMap<StateKey, SyncSlotKind> = BTreeMap::new();
        for rec in records {
            let Some((key, kind, ..)) = record_slot_spec(rec) else {
                continue;
            };
            if let Some(&slot) = self.key_index.get(&key) {
                let actual = self.meta[slot.index()].kind;
                if actual != kind {
                    return Err(SyncError::SlotKindMismatch {
                        key,
                        expected: kind,
                        actual,
                    });
                }
            } else if let Some(&actual) = pending_new.get(&key) {
                if actual != kind {
                    return Err(SyncError::SlotKindMismatch {
                        key,
                        expected: kind,
                        actual,
                    });
                }
            } else {
                let total = self.meta.len().saturating_add(pending_new.len());
                if total >= self.max_slots || u32::try_from(total).is_err() {
                    return Err(SyncError::SlotLimitExceeded {
                        max_slots: self.max_slots,
                    });
                }
                pending_new.insert(key, kind);
            }
        }
        Ok(())
    }
}
