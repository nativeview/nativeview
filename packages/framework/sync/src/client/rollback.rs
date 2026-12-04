//! Lazy per-slot optimistic rollback & rebase for [`SyncClient`] on `SyncReject`.
//!
//! When no local optimistic writes are unacknowledged (steady state), `optimistic_backups`
//! holds zero entries (0 heap bytes). Before mutating any slot locally, the client snapshots
//! ONLY that slot's confirmed pre-optimistic state (or `None` if previously absent), mirrors
//! any concurrent remote records for that slot into its backup, and drops the backup as soon
//! as `SyncAck` / `JoinAck` confirms all unacked ops touching that slot.

use nativeview_interop::crdt::{CrdtRecord, OpId};

use super::{RoomStatus, SyncClient};
use crate::doc::{record_op_id, record_state_key, SlotSnapshot};
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::value::SyncValue;
use crate::wire::{SyncBody, SyncFrame, SyncRejectReason};

impl SyncClient {
    /// Returns `true` when at least one local optimistic mutation targeting `key` has not yet been
    /// confirmed by `SyncAck` or `JoinAck`.
    #[inline]
    pub fn is_key_pending_ack(&self, key: StateKey) -> bool {
        self.unacked_records
            .iter()
            .any(|(_, rec)| record_state_key(rec) == key)
    }

    /// Returns the most recent server [`SyncRejectReason`] recorded for `key`, cleared on the next
    /// local write or confirmed ack targeting `key`.
    #[inline]
    pub fn last_rejected_for_key(&self, key: StateKey) -> Option<SyncRejectReason> {
        self.key_rejections.get(&key).copied()
    }

    /// Returns `true` when outbound `SyncFrame` messages or pending local records are ready to send.
    #[inline]
    pub fn has_sync_outbound(&self) -> bool {
        !self.sync_outbox.is_empty()
            || (!self.pending_records.is_empty()
                && (self.status == RoomStatus::Connected || self.status == RoomStatus::Syncing))
    }

    /// Optimistic local RGA insert at visible position `index` (clamped).
    pub fn rga_insert_at<T: SyncValue>(
        &mut self,
        key: StateKey,
        index: usize,
        value: &T,
    ) -> Result<OpId, SyncError> {
        let (op, rec) = self.mutate_optimistic(key, |d| d.rga_insert_at(key, index, value))?;
        self.queue_local_record(op, rec);
        Ok(op)
    }

    /// Captures the pre-optimistic confirmed state of `key` if not already backed up.
    pub(crate) fn snapshot_confirmed_slot_if_needed(&mut self, key: StateKey) {
        self.optimistic_backups
            .entry(key)
            .or_insert_with(|| self.doc.snapshot_slot(key));
    }

    /// Mirrors an authoritative remote record directly onto any active confirmed slot backup
    /// in place (zero temporary `SyncDoc`/`HashMap` allocation).
    pub(crate) fn mirror_remote_record_to_backup(&mut self, rec: &CrdtRecord) {
        let key = record_state_key(rec);
        let Some(backup_entry) = self.optimistic_backups.get_mut(&key) else {
            return;
        };
        SlotSnapshot::apply_record_in_place(backup_entry, rec, self.room_epoch);
    }

    /// Drops confirmed `unacked_records` with `op.seq <= acked_seq`, marks affected slots dirty so
    /// reactive `is_pending_ack` observers wake cleanly, and frees backups no longer in flight.
    pub(crate) fn confirm_ops_through(&mut self, acked_seq: u64) {
        self.pending_ops
            .retain(|op| !(op.peer == self.peer_id && op.seq <= acked_seq));
        let mut confirmed_keys: Vec<StateKey> = Vec::new();
        let peer = self.peer_id;
        self.unacked_records.retain(|(op, rec)| {
            let confirmed = op.peer == peer && op.seq <= acked_seq;
            if confirmed {
                let key = record_state_key(rec);
                if !confirmed_keys.contains(&key) {
                    confirmed_keys.push(key);
                }
            }
            !confirmed
        });
        if !confirmed_keys.is_empty() {
            for key in confirmed_keys {
                self.key_rejections.remove(&key);
                if let Some(slot) = self.doc.slot_for_key(key) {
                    self.doc.mark_slot_dirty(slot);
                }
            }
            self.prune_unused_backups();
        }
    }

    /// Rolls back `rejected_op` from `self.doc` cleanly without losing either concurrent remote
    /// updates or other still-valid unacknowledged local writes on the same slot. Returns the
    /// affected [`StateKey`] when `rejected_op` matched an in-flight local mutation.
    pub(crate) fn rollback_rejected_op(&mut self, rejected_op: OpId, now_ms: u64) -> Option<StateKey> {
        self.pending_ops.retain(|&op| op != rejected_op);
        self.pending_records
            .retain(|rec| record_op_id(rec) != rejected_op);

        if rejected_op.peer != self.peer_id || rejected_op.seq == 0 {
            return None;
        }

        let removed_pos = self
            .unacked_records
            .iter()
            .position(|(op, _)| *op == rejected_op);

        let Some(pos) = removed_pos else {
            // Rejected op was not tracked in `unacked_records` (e.g. post-reconnect stale reject):
            // reset slots cleanly, replay any still-unacked local ops, and request authoritative
            // catch-up from the room.
            self.doc.reset_all_slots_keep_clock();
            self.optimistic_backups.clear();
            let remaining = core::mem::take(&mut self.unacked_records);
            for (op, rec) in remaining {
                let key = record_state_key(&rec);
                self.snapshot_confirmed_slot_if_needed(key);
                let _ = self.doc.apply_record(&rec, now_ms);
                self.unacked_records.push((op, rec));
            }
            self.enqueue_digest();
            return None;
        };

        let (_, rejected_rec) = self.unacked_records.remove(pos);
        let key = record_state_key(&rejected_rec);

        let has_more_for_key = self
            .unacked_records
            .iter()
            .any(|(_, rec)| record_state_key(rec) == key);

        let backup: Option<SlotSnapshot> = if has_more_for_key {
            self.optimistic_backups
                .get(&key)
                .and_then(|opt| opt.clone())
        } else {
            self.optimistic_backups.remove(&key).flatten()
        };

        self.doc.restore_slot(key, backup);

        if has_more_for_key {
            let replay: Vec<CrdtRecord> = self
                .unacked_records
                .iter()
                .filter(|(_, rec)| record_state_key(rec) == key)
                .map(|(_, rec)| rec.clone())
                .collect();
            for rec in &replay {
                let _ = self.doc.apply_record(rec, now_ms);
            }
        }
        Some(key)
    }

    /// Rebuilds the fallback digest when rolling back an untracked op while connected.
    pub(crate) fn enqueue_digest_frame(&mut self) {
        self.sync_outbox.push_back(SyncFrame::new(
            self.room_id,
            SyncBody::SyncDigest {
                sender: self.peer_id,
                room_epoch: self.room_epoch,
                version_vector: self.doc.version_vector().clone(),
            },
        ));
    }

    fn prune_unused_backups(&mut self) {
        if self.optimistic_backups.is_empty() {
            return;
        }
        if self.unacked_records.is_empty() {
            self.optimistic_backups.clear();
            return;
        }
        let unacked = &self.unacked_records;
        self.optimistic_backups
            .retain(|&key, _| unacked.iter().any(|(_, rec)| record_state_key(rec) == key));
    }
}

