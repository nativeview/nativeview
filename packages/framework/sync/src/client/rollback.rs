//! Lazy per-slot optimistic rollback & rebase for [`SyncClient`] on `SyncReject`.
//!
//! When no local optimistic writes are unacknowledged (steady state), `optimistic_backups`
//! holds zero entries (0 heap bytes). Before mutating any slot locally, the client snapshots
//! ONLY that slot's confirmed pre-optimistic state (or `None` if previously absent), mirrors
//! any concurrent remote records for that slot into its backup, and drops the backup as soon
//! as `SyncAck` / `JoinAck` confirms all unacked ops touching that slot. Texts are the exception:
//! see `text.rs`.

use nativeview_crdt::text::{IdSpan, TextBody, TextOp};
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, OpIdShift, SeqRanges, VersionVector};

use super::{RoomStatus, SyncClient};
use crate::doc::{SlotSnapshot, record_state_key, text_part};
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
            .any(|rec| record_state_key(rec) == Some(key))
    }

    /// Returns the most recent server [`SyncRejectReason`] recorded for `key`, cleared by the next
    /// local write to `key`.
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
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Captures the pre-optimistic confirmed state of `key` if not already backed up.
    pub(crate) fn snapshot_confirmed_slot_if_needed(&mut self, key: StateKey) {
        self.optimistic_backups
            .entry(key)
            .or_insert_with(|| self.doc.snapshot_slot(key));
    }

    /// Applies a record the room has accepted, somebody else's or an own one, to the confirmed state
    /// of its slot, if there is a backup of it.
    pub(crate) fn mirror_to_backup(&mut self, rec: &CrdtRecord) {
        let Some(backup_entry) =
            record_state_key(rec).and_then(|key| self.optimistic_backups.get_mut(&key))
        else {
            return;
        };
        SlotSnapshot::apply_record_in_place(backup_entry, rec, self.room_epoch);
    }

    /// Drops confirmed `unacked_records` up to `acked_seq`, marks affected slots dirty so reactive
    /// `is_pending_ack` observers wake cleanly, and frees backups no longer in flight.
    pub(crate) fn confirm_ops_through(&mut self, acked_seq: u64) {
        self.judged_through = self.judged_through.max(acked_seq);
        let (confirmed, waiting): (Vec<_>, Vec<_>) = core::mem::take(&mut self.unacked_records)
            .into_iter()
            .partition(|rec| rec.op_ids().last().seq <= acked_seq);
        self.unacked_records = waiting;
        for rec in &confirmed {
            self.doc.settle_text(rec, acked_seq);
            // Others may still be on their way. If one of them is refused, this one stays.
            self.mirror_to_backup(rec);
        }
        self.settle(&confirmed);
    }

    /// Everything of this author the room does not have at `room_vv`.
    ///
    /// The records replace `unacked_records`: they are what the room judges now. Overwritten values
    /// were never sent and must not come back when the last one is refused.
    pub(crate) fn catch_up_for(&mut self, room_vv: &VersionVector) -> NvCrdtDelta {
        self.pending_records.clear();
        // What was typed and deleted before anyone saw it stays with its author.
        for rec in &self.unacked_records {
            let ids = rec.op_ids();
            let sent = (self.sent_through + 1).saturating_sub(ids.id.seq);
            if sent < u64::from(ids.len) {
                let _ = self.doc.seal_text(&text_part(rec, sent as u32, u32::MAX));
            }
        }
        let delta = self.doc.delta_since_for_peer(self.peer_id, room_vv);
        // Everything there is goes along. The own version may lag behind that after a reset.
        self.sent_through = self.doc.last_local_seq();
        // Placeholders of refused text go along for a room that lost its state. They got their
        // verdict long ago, so there is nothing to wait for or to replay.
        let open = delta.records.iter().filter(|rec| !is_placeholder(rec));
        let before = core::mem::replace(&mut self.unacked_records, open.cloned().collect());
        let judged = room_vv.get(self.peer_id);
        for rec in before.iter().filter(|r| r.op_ids().last().seq <= judged) {
            self.mirror_to_backup(rec);
        }
        self.settle(&before);
        delta
    }

    /// Updates everything that depends on whether the keys of `records` are still in flight.
    fn settle(&mut self, records: &[CrdtRecord]) {
        if records.is_empty() {
            return;
        }
        let mut keys: Vec<StateKey> = records.iter().filter_map(record_state_key).collect();
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            if let Some(slot) = self.doc.slot_for_key(key) {
                self.doc.mark_slot_dirty(slot);
            }
        }
        self.prune_unused_backups();
    }

    /// Returns `true` when there is nothing to do about the refusal of `ids`: it was handled before
    /// (the room repeats its refusals after a reconnect), or it is about operations this client
    /// never sent, from before the peer lost its local state.
    pub(crate) fn is_retracted(&self, ids: IdSpan) -> bool {
        if ids.id.peer == self.peer_id && ids.id.seq > self.sent_through {
            return true;
        }
        self.retracted_ops
            .range_at_or_after(ids.id.seq)
            .is_some_and(|(from, to)| from <= ids.id.seq && to > ids.last().seq)
    }

    /// Takes the refused operations `ids` out of `self.doc` without losing concurrent remote
    /// updates or other unacknowledged local writes. Returns the affected keys.
    pub(crate) fn rollback_rejected(&mut self, ids: IdSpan, now_ms: u64) -> Vec<StateKey> {
        let (start, end) = (ids.id.seq, ids.last().seq.saturating_add(1));
        if ids.id.peer != self.peer_id || start == 0 {
            return Vec::new();
        }
        // The room joins consecutive refusals, so a part may have been handled before.
        let mut open = SeqRanges::new();
        open.insert(start, end);
        for (from, to) in self.retracted_ops.iter() {
            open.remove(from, to);
        }
        self.retracted_ops.insert(start, end);
        for (from, to) in open.iter() {
            let first = OpId::new(self.peer_id, from);
            self.refused.push(IdSpan::new(first, (to - from) as u32));
        }

        let refused = |rec: &CrdtRecord| {
            let ids = rec.op_ids();
            ids.id.seq < end && ids.last().seq >= start
        };
        self.pending_records.retain(|rec| !refused(rec));
        let mut taken: Vec<CrdtRecord> = Vec::new();
        let mut kept: Vec<CrdtRecord> = Vec::new();
        for rec in core::mem::take(&mut self.unacked_records) {
            if !refused(&rec) {
                kept.push(rec);
                continue;
            }
            if !matches!(rec, CrdtRecord::Text { .. }) {
                taken.push(rec);
                continue;
            }
            // The room judges only the part of a text record it has not seen before.
            let own = rec.op_ids();
            let lo = start.saturating_sub(own.id.seq) as u32;
            let hi = (end - own.id.seq).min(u64::from(own.len)) as u32;
            if lo > 0 {
                kept.push(text_part(&rec, 0, lo));
            }
            taken.push(text_part(&rec, lo, hi - lo));
            if hi < own.len {
                kept.push(text_part(&rec, hi, own.len - hi));
            }
        }
        self.unacked_records = kept;

        for rec in &taken {
            let ids = rec.op_ids();
            open.remove(ids.id.seq, ids.last().seq + 1);
        }
        if !open.is_empty() {
            // An acknowledgement overtook the refusal, so some of the records are gone.
            self.resync_from_scratch(now_ms);
            return taken.iter().filter_map(record_state_key).collect();
        }
        let mut keys = Vec::with_capacity(taken.len());
        for rec in &taken {
            let Some(key) = record_state_key(rec) else {
                continue;
            };
            if matches!(rec, CrdtRecord::Text { .. }) {
                self.retract_text(rec);
            } else {
                self.restore_from_backup(key, now_ms);
            }
            keys.push(key);
        }
        keys
    }

    /// Gives the operations made before joining numbers behind `used`, the last one the room knows
    /// from this peer.
    ///
    /// The room can only know more than this client ever sent when the peer lost its local state.
    /// Its new operations then carry numbers it has used before, and everyone would take them for
    /// the old ones. Nobody has seen them yet, so they can still change.
    pub(crate) fn renumber_unsent(&mut self, used: u64, now_ms: u64) {
        let from = self.sent_through + 1;
        let shift = OpIdShift {
            peer: self.peer_id,
            from,
            by: used - self.sent_through,
        };
        self.sent_through = used;
        self.judged_through = used;
        // Refusals of the old operations concern a state that is gone.
        self.retracted_ops.insert(from, used + 1);
        self.doc.reserve_local_seq(used);
        if self.unacked_records.is_empty() {
            return;
        }
        self.pending_records.clear();
        let mut last = used;
        for mut rec in core::mem::take(&mut self.unacked_records) {
            rec.renumber(&shift);
            last = last.max(rec.op_ids().last().seq);
            match rec {
                CrdtRecord::GCounterSet { .. } | CrdtRecord::PnCounterSet { .. } => {
                    // A total that starts at zero says nothing about the one from before.
                    self.owed_counts
                        .retain(|owed| record_state_key(owed) != record_state_key(&rec));
                    self.owed_counts.push(rec);
                }
                rec => self.unacked_records.push(rec),
            }
        }
        self.doc.reserve_local_seq(last);
        self.renumbered = Some(shift);
        self.resync_from_scratch(now_ms);
    }

    /// Adds what was counted before joining to what this peer had counted earlier.
    pub(crate) fn settle_owed_counts(&mut self) -> Result<(), SyncError> {
        for rec in core::mem::take(&mut self.owed_counts) {
            let Some(key) = record_state_key(&rec) else {
                continue;
            };
            match rec {
                CrdtRecord::GCounterSet { count, .. } => {
                    self.gcounter_increment(key, count)?;
                }
                CrdtRecord::PnCounterSet { pos, neg, .. } => {
                    self.pn_increment(key, pos)?;
                    if neg > 0 {
                        self.pn_decrement(key, neg)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// How operations made before joining were renumbered, once. Whoever keeps ids of them, for
    /// example an undo history or an anchor, has to follow
    /// ([`nativeview_crdt::text::TextHistory::renumber`], [`OpIdShift::id`]). For a client inside a
    /// room handle, ask [`crate::RoomHandle::take_renumbered`].
    pub fn take_renumbered(&mut self) -> Option<OpIdShift> {
        self.renumbered.take()
    }

    /// Drops all document state and asks for it again, for a refusal that can no longer be matched
    /// to a local record. Unacknowledged records stay.
    fn resync_from_scratch(&mut self, now_ms: u64) {
        self.doc.reset_all_slots_keep_clock();
        self.optimistic_backups.clear();
        for rec in core::mem::take(&mut self.unacked_records) {
            if let Some(key) = record_state_key(&rec)
                && !matches!(rec, CrdtRecord::Text { .. })
            {
                self.snapshot_confirmed_slot_if_needed(key);
            }
            let _ = self.doc.apply_record(&rec, now_ms);
            self.unacked_records.push(rec);
        }
        self.enqueue_digest();
    }

    /// Restores the confirmed state of `key` and replays what is still in flight for it.
    fn restore_from_backup(&mut self, key: StateKey, now_ms: u64) {
        let replay: Vec<CrdtRecord> = self
            .unacked_records
            .iter()
            .filter(|rec| record_state_key(rec) == Some(key))
            .cloned()
            .collect();
        let backup: Option<SlotSnapshot> = if replay.is_empty() {
            self.optimistic_backups.remove(&key).flatten()
        } else {
            self.optimistic_backups.get(&key).cloned().flatten()
        };
        self.doc.restore_slot(key, backup);
        for rec in &replay {
            let _ = self.doc.apply_record(rec, now_ms);
        }
    }

    /// Rebuilds the fallback digest when rolling back untracked ops while connected.
    pub(crate) fn enqueue_digest_frame(&mut self) {
        self.sync_outbox.push_back(SyncFrame::new(
            self.room_id,
            SyncBody::SyncDigest {
                sender: self.peer_id,
                room_epoch: self.room_epoch,
                version_vector: self.doc.reported_version(),
                people: self.people.revision(),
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
            .retain(|&key, _| unacked.iter().any(|rec| record_state_key(rec) == Some(key)));
    }
}

fn is_placeholder(rec: &CrdtRecord) -> bool {
    matches!(
        rec,
        CrdtRecord::Text {
            op: TextOp::Insert {
                body: TextBody::Refused(_),
                ..
            },
            ..
        }
    )
}
