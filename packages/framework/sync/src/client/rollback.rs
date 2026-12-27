//! Lazy per-slot optimistic rollback & rebase for [`SyncClient`] on `SyncReject`.
//!
//! When no local optimistic writes are unacknowledged (steady state), `optimistic_backups`
//! holds zero entries (0 heap bytes). Before mutating any slot locally, the client snapshots
//! ONLY that slot's confirmed pre-optimistic state (or `None` if previously absent), mirrors
//! any concurrent remote records for that slot into its backup, and drops the backup as soon
//! as `SyncAck` / `JoinAck` confirms all unacked ops touching that slot. Texts are the exception:
//! see `text.rs`.

use nativeview_crdt::text::{IdSpan, TextBody, TextOp};
use nativeview_crdt::{CrdtRecord, OpId, SeqRanges, VersionVector};

use super::{RoomStatus, SyncClient};
use crate::doc::{SlotSnapshot, SyncDoc, is_retractable, record_state_key, text_part};
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::value::SyncValue;
use crate::wire::{SYNC_FLAG_TAKEOVER_ADOPTED, SyncBody, SyncFrame, SyncRejectReason};

impl SyncClient {
    /// Returns `true` when at least one local optimistic mutation targeting `key` has not yet been
    /// confirmed by `SyncAck` or `JoinAck`.
    #[inline]
    pub fn is_key_pending_ack(&self, key: StateKey) -> bool {
        self.unacked_records
            .iter()
            .any(|rec| self.doc.touches(rec, key))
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
        self.watched_block_texts.retain(|op, _| op.seq > acked_seq);
        let (confirmed, waiting): (Vec<_>, Vec<_>) = core::mem::take(&mut self.unacked_records)
            .into_iter()
            .partition(|rec| rec.op_ids().last().seq <= acked_seq);
        self.unacked_records = waiting;
        for rec in &confirmed {
            self.doc.settle(rec, acked_seq);
            // Others may still be on their way. If one of them is refused, this one stays.
            self.mirror_to_backup(rec);
        }
        self.settle(&confirmed);
    }

    /// What was typed and deleted before anyone saw it stays with its author.
    pub(super) fn seal_unsent(&mut self) {
        for rec in &self.unacked_records {
            let ids = rec.op_ids();
            let sent = (self.sent_through + 1).saturating_sub(ids.id.seq);
            if sent < u64::from(ids.len) {
                let _ = self.doc.seal_text(&text_part(rec, sent as u32, u32::MAX));
            }
        }
    }

    /// Sends everything of this author the room does not have, after its operation `seen`.
    ///
    /// `unacked_records` becomes what is not safe with the server yet, as the room judges it now.
    /// Overwritten values were never sent and must not come back when the last one is refused.
    pub(crate) fn push_own_since(&mut self, seen: u64) {
        self.pending_records.clear();
        self.seal_unsent();
        let own_after = |doc: &SyncDoc, seq| {
            let mut since = VersionVector::new();
            since.set_max(self.peer_id, seq);
            doc.delta_since_for_peer(self.peer_id, &since)
        };
        let delta = own_after(&self.doc, seen);
        // Everything there is goes along. The own version may lag behind that after a reset.
        self.sent_through = self.doc.last_local_seq();
        // Placeholders of refused text go along for a room that lost its state. They got their
        // verdict long ago, so there is nothing to wait for or to replay.
        let is_open = |rec: &&CrdtRecord| !is_placeholder(rec);
        let open: Vec<CrdtRecord> = if seen > self.judged_through {
            let unsafe_yet = own_after(&self.doc, self.judged_through);
            unsafe_yet.records.iter().filter(is_open).cloned().collect()
        } else {
            delta.records.iter().filter(is_open).cloned().collect()
        };
        let before = core::mem::replace(&mut self.unacked_records, open);
        self.settle(&before);

        if delta.records.is_empty() && self.doc.last_local_seq() <= seen {
            return;
        }
        let mut since = VersionVector::new();
        since.set_max(self.peer_id, seen);
        let body = SyncBody::SyncDelta {
            room_epoch: self.room_epoch,
            delta,
        };
        self.sync_outbox
            .push_back(SyncFrame::new(self.room_id, body).as_catch_up(since));
    }

    /// Updates everything that depends on whether the keys of `records` are still in flight.
    fn settle(&mut self, records: &[CrdtRecord]) {
        if records.is_empty() {
            return;
        }
        let mut keys: Vec<StateKey> = Vec::new();
        for rec in records {
            self.doc.each_key(rec, |key| keys.push(key));
        }
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            if let Some(slot) = self.doc.slot_for_key(key) {
                self.doc.mark_slot_dirty(slot);
            }
        }
        self.prune_unused_backups();
    }

    /// Returns `true` when the refusal of `ids` was handled before: the room repeats its refusals
    /// after a reconnect.
    pub(crate) fn is_retracted(&self, ids: IdSpan) -> bool {
        self.retracted_ops
            .range_at_or_after(ids.id.seq)
            .is_some_and(|(from, to)| from <= ids.id.seq && to > ids.last().seq)
    }

    /// Takes the refused operations `ids` out of `self.doc` without losing concurrent remote
    /// updates or other unacknowledged local writes. Returns the affected keys.
    pub(crate) fn rollback_rejected(&mut self, ids: IdSpan, now_ms: u64) -> Vec<StateKey> {
        if ids.id.peer != self.peer_id || ids.id.seq == 0 {
            return Vec::new();
        }
        // The room may have forgotten that it refused the rest of a unit as well.
        let ids = self.doc.units.widen(ids);
        let (keys, is_complete) = self.take_back(ids, now_ms, false);
        if !is_complete {
            // An acknowledgement overtook the refusal, so some of the records are gone.
            self.resync_from_scratch(now_ms);
        }
        keys
    }

    /// Takes the own operations `ids` out of the document. Returns the affected keys, and whether
    /// there was a record for each of them. If not, nothing happened yet, unless `is_unsent`:
    /// then the rest is gone, because a number can be used up without a record.
    pub(super) fn take_back(
        &mut self,
        ids: IdSpan,
        now_ms: u64,
        is_unsent: bool,
    ) -> (Vec<StateKey>, bool) {
        let (start, end) = (ids.id.seq, ids.last().seq.saturating_add(1));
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
        self.doc.units.remove(ids);
        if !open.is_empty() && !is_unsent {
            return (self.keys_of(&taken), false);
        }
        let keys = self.keys_of(&taken);
        // Later ones first: they may hang below the earlier ones.
        for rec in taken.iter().rev() {
            self.doc.retract(rec);
        }
        let mut others: Vec<StateKey> = taken
            .iter()
            .filter(|rec| !is_retractable(rec))
            .filter_map(record_state_key)
            .collect();
        others.sort_unstable();
        others.dedup();
        for &key in &others {
            self.restore_from_backup(key, now_ms);
        }
        (keys, open.is_empty())
    }

    fn keys_of(&self, records: &[CrdtRecord]) -> Vec<StateKey> {
        let mut keys = Vec::new();
        for rec in records {
            self.doc.each_key(rec, |key| keys.push(key));
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// Drops all document state and asks for it again, for a refusal that can no longer be matched
    /// to a local record. Unacknowledged records stay.
    fn resync_from_scratch(&mut self, now_ms: u64) {
        let units = self.doc.units.among(&self.unacked_records);
        self.doc.reset_all_slots_keep_clock();
        self.optimistic_backups.clear();
        for rec in core::mem::take(&mut self.unacked_records) {
            if let Some(key) = record_state_key(&rec)
                && !is_retractable(&rec)
            {
                self.snapshot_confirmed_slot_if_needed(key);
            }
            let _ = self.doc.apply_record(&rec, now_ms);
            self.unacked_records.push(rec);
        }
        for unit in units {
            self.doc.units.insert(unit);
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
                version_vector: match &self.behind {
                    // The whole state is needed, and it may have got lost.
                    Some(behind) if behind.is_settled => VersionVector::new(),
                    _ => self.doc.reported_version(),
                },
                people: self.people.revision(),
            },
        ));
    }

    /// Emits an explicit takeover-adoption `SyncDigest` carrying `adopted_vv` so idle or read-only
    /// peers can confirm a replacement snapshot without authoring a new mutation.
    pub(crate) fn enqueue_takeover_adopted_digest(&mut self, adopted_vv: VersionVector) {
        self.sync_outbox.push_back(
            SyncFrame::new(
                self.room_id,
                SyncBody::SyncDigest {
                    sender: self.peer_id,
                    room_epoch: self.room_epoch,
                    version_vector: adopted_vv,
                    people: self.people.revision(),
                },
            )
            .with_flags(SYNC_FLAG_TAKEOVER_ADOPTED),
        );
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

pub(super) fn is_placeholder(rec: &CrdtRecord) -> bool {
    matches!(
        rec,
        CrdtRecord::RgaRefused { .. }
            | CrdtRecord::Text {
                op: TextOp::Insert {
                    body: TextBody::Refused(_),
                    ..
                },
                ..
            }
    )
}
