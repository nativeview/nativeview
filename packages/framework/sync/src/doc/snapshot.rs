//! Slot-level snapshot/restore (supporting lazy per-slot client rollback on `SyncReject`)
//! and atomic batch out-of-order gap budget validation for [`SyncDoc`].

use std::collections::{BTreeMap, BTreeSet};

use nve_interop::crdt::{
    CrdtValue, GCounter, HlcTimestamp, LwwRegister, OpId, OrSet, PeerId, PnCounter, RgaList,
    VersionVector,
};

use super::{
    SyncDoc, SyncSlotData, SyncSlotKind, SyncSlotMeta, SyncSlotPayload, SLOT_FLAG_HAS_VALUE,
    SLOT_FLAG_IN_DIRTY_QUEUE,
};
use crate::error::SyncError;
use crate::handles::StateKey;

/// Cloned snapshot of a single [`SyncDoc`] slot (metadata + cold payload) used by
/// [`crate::SyncClient`] to roll back rejected optimistic mutations cleanly.
#[derive(Clone)]
pub(crate) struct SlotSnapshot {
    pub(crate) meta: SyncSlotMeta,
    pub(crate) payload: SyncSlotPayload,
}

impl SyncDoc {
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

    /// Inserts or overwrites a slot directly from `snapshot` (used when mirroring remote records
    /// into a temporary single-slot backup doc).
    pub(crate) fn insert_snapshot(&mut self, snapshot: SlotSnapshot) {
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

    /// Resets all slot state and `version_vector` while preserving `local_peer`, `hlc`,
    /// `next_seq`, `room_epoch`, and configured resource caps (fallback path for untracked
    /// `SyncReject` recovery).
    pub(crate) fn reset_all_slots_keep_clock(&mut self) {
        self.meta.clear();
        self.payloads.clear();
        self.key_index.clear();
        self.dirty_slots.clear();
        self.dirty_bitset.clear();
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

    /// Atomically verifies that observing every op in `ops` (authored by `peer`) will not cause
    /// `out_of_order_seqs[peer]` to exceed `max_out_of_order_gaps_per_peer`.
    pub(crate) fn validate_batch_gap_budget(
        &self,
        peer: PeerId,
        ops: &[OpId],
    ) -> Result<(), SyncError> {
        let cur = self.version_vector.get(peer);
        let existing = self.out_of_order_seqs.get(&peer);
        let mut candidate: BTreeSet<u64> = existing.cloned().unwrap_or_default();
        let mut any_future = false;
        for &op in ops {
            if op.peer != peer || op.seq <= cur {
                continue;
            }
            candidate.insert(op.seq);
            any_future = true;
        }
        if !any_future {
            return Ok(());
        }
        let mut frontier = cur;
        while candidate.remove(&frontier.saturating_add(1)) {
            frontier = frontier.saturating_add(1);
        }
        if !candidate.is_empty()
            && existing.is_none()
            && self.out_of_order_seqs.len() >= super::MAX_TRACKED_OUT_OF_ORDER_PEERS
        {
            return Err(SyncError::OutOfOrderGapLimitExceeded {
                peer,
                max_gaps: self.max_out_of_order_gaps_per_peer,
            });
        }
        if candidate.len() > self.max_out_of_order_gaps_per_peer {
            return Err(SyncError::OutOfOrderGapLimitExceeded {
                peer,
                max_gaps: self.max_out_of_order_gaps_per_peer,
            });
        }
        Ok(())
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
