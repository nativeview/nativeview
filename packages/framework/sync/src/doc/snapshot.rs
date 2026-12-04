//! Slot-level snapshot/restore (supporting lazy per-slot client rollback on `SyncReject`)
//! and atomic batch out-of-order gap budget validation for [`SyncDoc`].

use std::collections::{BTreeMap, BTreeSet};

use nativeview_interop::crdt::{
    CrdtRecord, CrdtValue, GCounter, HlcClock, HlcTimestamp, LwwRegister, OpId, OrSet, PeerId,
    PnCounter,
    RgaList, VersionVector,
};

use super::delta::record_slot_spec;
use super::ops::apply_record_to_slot_inner;
use super::{
    SyncDoc, SyncSlotData, SyncSlotKind, SyncSlotMeta, SyncSlotPayload, SLOT_FLAG_HAS_VALUE,
    SLOT_FLAG_IN_DIRTY_QUEUE,
};
use crate::error::SyncError;
use crate::handles::{downcast_shared, MaybeSend, MaybeSync, Shared, SharedAny, StateKey, SyncSlotId};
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
        let (key, kind, ns, wire_entity_id, field_id, _) = record_slot_spec(rec);
        if backup.is_none() {
            let mut meta = SyncSlotMeta::new(key, kind, ns, field_id, room_epoch);
            let mut payload = SyncSlotPayload::empty(kind, wire_entity_id);
            if apply_record_to_slot_inner(&mut meta, &mut payload, rec).is_ok()
                && (meta.flags & SLOT_FLAG_HAS_VALUE) != 0
            {
                *backup = Some(Self { meta, payload });
            }
            return;
        }
        if let Some(snap) = backup.as_mut() {
            let _ = apply_record_to_slot_inner(&mut snap.meta, &mut snap.payload, rec);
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
    pub fn read_lww_typed_slot<T>(&mut self, slot: SyncSlotId) -> Result<Option<Shared<T>>, SyncError>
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
            && let Some(hit) = downcast_shared::<T>(any)
        {
            return Ok(Some(hit));
        }
        let decoded = T::from_crdt_value(register.value())?;
        let shared = Shared::new(decoded);
        let cloned = Shared::clone(&shared);
        let any: SharedAny = cloned;
        *cached = Some(any);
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

    /// Rebinds `local_peer` and resets the local HLC while keeping any pre-subscribed empty slots
    /// intact (used when `JoinAck` assigns a fresh peer ID prior to any committed operations).
    #[inline]
    pub(crate) fn rebind_local_peer(&mut self, peer: PeerId) {
        self.local_peer = peer;
        self.hlc = HlcClock::new(peer);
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
            self.payloads[idx] = SyncSlotPayload::empty(old.kind, wire_entity_id);
            self.mark_slot_dirty(SyncSlotId::new(idx as u32));
        }
        self.version_vector = VersionVector::new();
        self.out_of_order_seqs.clear();
    }

    /// Checks whether observing `op` fits within `max_out_of_order_gaps_per_peer` without mutating.
    #[inline]
    pub(crate) fn can_observe_op(&self, op: OpId) -> Result<(), SyncError> {
        if op.seq == 0 {
            return Ok(());
        }
        let cur = self.version_vector.get(op.peer);
        if op.seq <= cur.saturating_add(1) {
            return Ok(());
        }
        match self.out_of_order_seqs.get(&op.peer) {
            Some(pending) => {
                if pending.contains(&op.seq) || pending.len() < self.max_out_of_order_gaps_per_peer
                {
                    Ok(())
                } else {
                    Err(SyncError::OutOfOrderGapLimitExceeded {
                        peer: op.peer,
                        max_gaps: self.max_out_of_order_gaps_per_peer,
                    })
                }
            }
            None => {
                if self.out_of_order_seqs.len() < super::MAX_TRACKED_OUT_OF_ORDER_PEERS {
                    Ok(())
                } else {
                    Err(SyncError::OutOfOrderGapLimitExceeded {
                        peer: op.peer,
                        max_gaps: self.max_out_of_order_gaps_per_peer,
                    })
                }
            }
        }
    }

    /// Observes `op` while keeping `version_vector` a strict contiguous causal prefix
    /// (`1..=vv[peer]`) so dropped/reordered ops never skip a sequence gap.
    /// Zero heap allocations on the normal in-order path (`op.seq <= cur + 1`).
    #[inline]
    pub(crate) fn observe_op(&mut self, op: OpId) {
        if op.seq == 0 {
            return;
        }
        let cur = self.version_vector.get(op.peer);
        if op.seq <= cur {
            return;
        }
        if op.seq == cur.saturating_add(1) {
            let mut frontier = op.seq;
            if let Some(pending) = self.out_of_order_seqs.get_mut(&op.peer) {
                while pending.remove(&frontier.saturating_add(1)) {
                    frontier = frontier.saturating_add(1);
                }
                if pending.is_empty() {
                    self.out_of_order_seqs.remove(&op.peer);
                }
            }
            self.version_vector.set_max(op.peer, frontier);
        } else if self.can_observe_op(op).is_ok() {
            self.out_of_order_seqs
                .entry(op.peer)
                .or_default()
                .insert(op.seq);
        }
    }

    /// Advances `peer`'s causal frontier to at least `seq` after applying a complete causal
    /// catch-up delta for `peer`, draining any out-of-order entries now covered.
    pub(crate) fn advance_causal_peer(&mut self, peer: PeerId, seq: u64) {
        let cur = self.version_vector.get(peer);
        if seq <= cur {
            return;
        }
        let mut frontier = seq;
        if let Some(pending) = self.out_of_order_seqs.get_mut(&peer) {
            while let Some(&first) = pending.first() {
                if first <= frontier {
                    let _ = pending.pop_first();
                } else if first == frontier.saturating_add(1) {
                    let _ = pending.pop_first();
                    frontier = first;
                } else {
                    break;
                }
            }
            if pending.is_empty() {
                self.out_of_order_seqs.remove(&peer);
            }
        }
        self.version_vector.set_max(peer, frontier);
    }

    /// Advances the causal frontier across every peer in `remote_vv` (used after applying a
    /// complete `SYNC_FLAG_FULL_SNAPSHOT` causal catch-up delta).
    pub(crate) fn merge_causal_frontier(&mut self, remote_vv: &VersionVector) {
        for (peer, seq) in remote_vv.iter() {
            self.advance_causal_peer(peer, seq);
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
            if let Some(rec) = records.first() {
                let (key, kind, _, _, _, _) = record_slot_spec(rec);
                self.validate_slot_access(key, kind)?;
            }
            return Ok(());
        }
        let mut pending_new: BTreeMap<StateKey, SyncSlotKind> = BTreeMap::new();
        for rec in records {
            let (key, kind, _, _, _, _) = record_slot_spec(rec);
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

    /// Atomically verifies across ALL peers represented in `ops` that committing `causal_cover`
    /// (if present, e.g. `SYNC_FLAG_FULL_SNAPSHOT`) plus every op in `ops` will leave every peer
    /// within `max_out_of_order_gaps_per_peer` and total tracked peers within
    /// `MAX_TRACKED_OUT_OF_ORDER_PEERS`. Zero heap allocations on in-order or fully covered deltas.
    pub(crate) fn validate_batch_gap_budget_multi(
        &self,
        ops: &[OpId],
        causal_cover: Option<&VersionVector>,
    ) -> Result<(), SyncError> {
        if ops.is_empty() {
            return Ok(());
        }
        // Fast path (0 heap allocs): single-peer strictly monotonic batch or fully covered catch-up.
        let mut fast_peer: Option<(PeerId, u64)> = None;
        let mut all_in_order = true;
        for &op in ops {
            if op.seq == 0 {
                continue;
            }
            let cover = causal_cover.map_or(0, |vv| vv.get(op.peer));
            let base = self.version_vector.get(op.peer).max(cover);
            match fast_peer {
                None => {
                    if op.seq <= base {
                        fast_peer = Some((op.peer, base));
                    } else if op.seq == base.saturating_add(1) {
                        fast_peer = Some((op.peer, op.seq));
                    } else {
                        all_in_order = false;
                        break;
                    }
                }
                Some((p, ref mut frontier)) if p == op.peer => {
                    if op.seq <= *frontier {
                        // Covered or duplicate.
                    } else if op.seq == frontier.saturating_add(1) {
                        *frontier = op.seq;
                    } else {
                        all_in_order = false;
                        break;
                    }
                }
                Some(_) => {
                    if op.seq > base {
                        all_in_order = false;
                        break;
                    }
                }
            }
        }
        if all_in_order {
            return Ok(());
        }

        let mut per_peer: BTreeMap<PeerId, BTreeSet<u64>> = BTreeMap::new();
        for &op in ops {
            if op.seq == 0 {
                continue;
            }
            let cover = causal_cover.map_or(0, |vv| vv.get(op.peer));
            let base = self.version_vector.get(op.peer).max(cover);
            if op.seq > base {
                per_peer.entry(op.peer).or_default().insert(op.seq);
            }
        }
        if per_peer.is_empty() {
            return Ok(());
        }

        let mut final_tracked = self.out_of_order_seqs.len();
        if let Some(cover_vv) = causal_cover {
            for (&peer, pending) in &self.out_of_order_seqs {
                if per_peer.contains_key(&peer) {
                    continue;
                }
                let cov = cover_vv.get(peer);
                if cov > self.version_vector.get(peer) {
                    let mut frontier = cov;
                    let mut remaining = pending.len();
                    for &s in pending {
                        if s <= frontier {
                            remaining -= 1;
                        } else if s == frontier.saturating_add(1) {
                            frontier = s;
                            remaining -= 1;
                        } else {
                            break;
                        }
                    }
                    if remaining == 0 {
                        final_tracked = final_tracked.saturating_sub(1);
                    }
                }
            }
        }

        let mut first_new_peer = None;
        for (peer, incoming) in per_peer {
            let cover = causal_cover.map_or(0, |vv| vv.get(peer));
            let mut frontier = self.version_vector.get(peer).max(cover);
            let existing = self.out_of_order_seqs.get(&peer);
            let mut candidate: BTreeSet<u64> = existing
                .into_iter()
                .flat_map(|s| s.iter().copied())
                .filter(|&s| s > frontier)
                .chain(incoming)
                .collect();
            while candidate.remove(&frontier.saturating_add(1)) {
                frontier = frontier.saturating_add(1);
            }
            if candidate.len() > self.max_out_of_order_gaps_per_peer {
                return Err(SyncError::OutOfOrderGapLimitExceeded {
                    peer,
                    max_gaps: self.max_out_of_order_gaps_per_peer,
                });
            }
            if !candidate.is_empty() && existing.is_none() {
                final_tracked += 1;
                if first_new_peer.is_none() {
                    first_new_peer = Some(peer);
                }
            } else if candidate.is_empty() && existing.is_some() {
                final_tracked = final_tracked.saturating_sub(1);
            }
        }

        if final_tracked > super::MAX_TRACKED_OUT_OF_ORDER_PEERS {
            return Err(SyncError::OutOfOrderGapLimitExceeded {
                peer: first_new_peer.unwrap_or(self.local_peer),
                max_gaps: self.max_out_of_order_gaps_per_peer,
            });
        }
        Ok(())
    }

    /// Commits `causal_cover` (if present) and every op in `ops` to `version_vector` /
    /// `out_of_order_seqs` in one unified pass. Handles reverse-ordered contiguous batches
    /// (`[N, N-1, ..., 1]`) without hitting transient intermediate gap caps, and uses 0 heap
    /// allocations on the normal in-order / covered path.
    pub(crate) fn observe_ops_batch(
        &mut self,
        ops: &[OpId],
        causal_cover: Option<&VersionVector>,
    ) {
        if let Some(cover) = causal_cover {
            self.merge_causal_frontier(cover);
        }
        let mut idx = 0usize;
        while idx < ops.len() {
            let op = ops[idx];
            if op.seq == 0 || op.seq <= self.version_vector.get(op.peer).saturating_add(1) {
                self.observe_op(op);
                idx += 1;
            } else {
                break;
            }
        }
        if idx == ops.len() {
            return;
        }
        let mut grouped: BTreeMap<PeerId, BTreeSet<u64>> = BTreeMap::new();
        for &op in &ops[idx..] {
            if op.seq > self.version_vector.get(op.peer) {
                grouped.entry(op.peer).or_default().insert(op.seq);
            }
        }
        // Pass 1: remove and drain every peer in `grouped` first so peers whose gaps close
        // release their `out_of_order_seqs` slots before any remaining/new peer is inserted.
        let mut remaining_gaps: Vec<(PeerId, BTreeSet<u64>)> = Vec::new();
        for (peer, mut incoming) in grouped {
            let mut frontier = self.version_vector.get(peer);
            if let Some(existing) = self.out_of_order_seqs.remove(&peer) {
                incoming.extend(existing);
            }
            while let Some(&first) = incoming.first() {
                if first <= frontier {
                    let _ = incoming.pop_first();
                } else if first == frontier.saturating_add(1) {
                    let _ = incoming.pop_first();
                    frontier = first;
                } else {
                    break;
                }
            }
            self.version_vector.set_max(peer, frontier);
            if !incoming.is_empty() && incoming.len() <= self.max_out_of_order_gaps_per_peer {
                remaining_gaps.push((peer, incoming));
            }
        }
        // Pass 2: insert all leftover gap sets once freed slots are reflected in `.len()`.
        for (peer, incoming) in remaining_gaps {
            if self.out_of_order_seqs.len() < super::MAX_TRACKED_OUT_OF_ORDER_PEERS {
                self.out_of_order_seqs.insert(peer, incoming);
            }
        }
    }
}

impl SyncSlotPayload {
    pub(crate) fn empty(kind: SyncSlotKind, wire_entity_id: u64) -> Self {
        let data = match kind {
            SyncSlotKind::Lww => SyncSlotData::Lww {
                register: LwwRegister::new(CrdtValue::Unit, HlcTimestamp::ZERO),
                cached: None,
            },
            SyncSlotKind::RgaList => SyncSlotData::RgaList {
                list: RgaList::new(),
            },
            SyncSlotKind::OrSet => SyncSlotData::OrSet {
                u64_set: OrSet::new(),
                str_set: OrSet::new(),
            },
            SyncSlotKind::PnCounter => SyncSlotData::PnCounter {
                counter: PnCounter::new(),
                peer_ops: BTreeMap::new(),
            },
            SyncSlotKind::GCounter => SyncSlotData::GCounter {
                counter: GCounter::new(),
                peer_ops: BTreeMap::new(),
            },
        };
        Self {
            wire_entity_id,
            data,
        }
    }
}
