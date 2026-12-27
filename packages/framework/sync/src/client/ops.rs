//! Optimistic local CRDT mutations, outbound delta batching, and presence helpers for
//! [`SyncClient`].

use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, VersionVector};

use super::{RoomStatus, SyncClient};
use crate::doc::SyncDoc;
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::value::SyncValue;
use crate::wire::{SyncBody, SyncFrame};

impl SyncClient {
    pub(crate) fn mutate_optimistic<R>(
        &mut self,
        key: StateKey,
        f: impl FnOnce(&mut SyncDoc) -> Result<R, SyncError>,
    ) -> Result<R, SyncError> {
        let had_backup = self.optimistic_backups.contains_key(&key);
        self.snapshot_confirmed_slot_if_needed(key);
        match f(&mut self.doc) {
            Ok(out) => Ok(out),
            Err(e) => {
                if !had_backup {
                    self.optimistic_backups.remove(&key);
                }
                Err(e)
            }
        }
    }

    fn mutate_optimistic_many(
        &mut self,
        key: StateKey,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
    ) -> Result<(), SyncError> {
        let had_backup = self.optimistic_backups.contains_key(&key);
        let recs = self.mutate_optimistic(key, f)?;
        if recs.is_empty() && !had_backup {
            self.optimistic_backups.remove(&key);
        }
        for rec in recs {
            self.queue_local_record(rec);
        }
        Ok(())
    }

    /// Optimistic local LWW write (0 ms local latency; automatically queued for sync).
    pub fn set_lww<T: SyncValue>(
        &mut self,
        key: StateKey,
        value: &T,
        now_ms: u64,
    ) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.set_lww(key, value, now_ms))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local RGA list append.
    pub fn rga_push<T: SyncValue>(&mut self, key: StateKey, value: &T) -> Result<OpId, SyncError> {
        let (op, rec) = self.mutate_optimistic(key, |d| d.rga_push(key, value))?;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local RGA insert after `after_id`.
    pub fn rga_insert_after<T: SyncValue>(
        &mut self,
        key: StateKey,
        after_id: Option<OpId>,
        value: &T,
    ) -> Result<OpId, SyncError> {
        let (op, rec) =
            self.mutate_optimistic(key, |d| d.rga_insert_after(key, after_id, value))?;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local RGA delete.
    pub fn rga_delete(&mut self, key: StateKey, target_id: OpId) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.rga_delete(key, target_id))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `PnCounter` increment.
    pub fn pn_increment(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.pn_increment(key, delta))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `PnCounter` decrement.
    pub fn pn_decrement(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.pn_decrement(key, delta))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `GCounter` increment.
    pub fn gcounter_increment(&mut self, key: StateKey, delta: u64) -> Result<OpId, SyncError> {
        let rec = self.mutate_optimistic(key, |d| d.gcounter_increment(key, delta))?;
        let op = rec.op_ids().id;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `OrSet<u64>` add.
    pub fn orset_add_u64(&mut self, namespace: u16, elem: u64) -> Result<OpId, SyncError> {
        let key = StateKey::orset(namespace);
        let (op, rec) = self.mutate_optimistic(key, |d| d.orset_add_u64(namespace, elem))?;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `OrSet<u64>` remove.
    pub fn orset_remove_u64(&mut self, namespace: u16, elem: u64) -> Result<(), SyncError> {
        self.mutate_optimistic_many(StateKey::orset(namespace), |d| {
            d.orset_remove_u64(namespace, elem)
        })
    }

    /// Optimistic local `OrSet<String>` add.
    pub fn orset_add_string(&mut self, namespace: u16, elem: String) -> Result<OpId, SyncError> {
        let key = StateKey::orset(namespace);
        let (op, rec) = self.mutate_optimistic(key, |d| d.orset_add_string(namespace, elem))?;
        self.queue_local_record(rec);
        Ok(op)
    }

    /// Optimistic local `OrSet<String>` remove.
    pub fn orset_remove_string(&mut self, namespace: u16, elem: &str) -> Result<(), SyncError> {
        self.mutate_optimistic_many(StateKey::orset(namespace), |d| {
            d.orset_remove_string(namespace, elem)
        })
    }

    /// Flushes queued local mutations into a single outbound `SyncDelta` frame when connected.
    pub fn flush_local_deltas(&mut self) {
        if self.behind.is_some()
            || self.open_unit.is_some()
            || self.pending_records.is_empty()
            || (self.status != RoomStatus::Connected && self.status != RoomStatus::Syncing)
        {
            return;
        }
        let records = self.seal_pending();
        let mut vv = VersionVector::new();
        for rec in &records {
            vv.observe(rec.op_ids().last());
        }
        self.sent_through = self.sent_through.max(vv.get(self.peer_id));
        let units = self.doc.units.among(&records);
        let delta = NvCrdtDelta::new(self.peer_id, vv, records).with_units(units);
        self.sync_outbox.push_back(SyncFrame::new(
            self.room_id,
            SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta,
            },
        ));
    }

    /// Pops the next outbound [`SyncFrame`] to transmit to the room.
    #[inline]
    pub fn pop_sync_outbound(&mut self) -> Option<SyncFrame> {
        self.flush_local_deltas();
        self.sync_outbox.pop_front()
    }

    /// Re-queues an unsent [`SyncFrame`] at the front of the outbound queue after a transient send
    /// failure (preserving `JoinRoom` / `SyncDelta` ordering).
    #[inline]
    pub fn requeue_sync_outbound_front(&mut self, frame: SyncFrame) {
        self.sync_outbox.push_front(frame);
    }

    /// Updates local cursor coordinates (zero allocs; coalesced at `presence_hz`).
    #[inline]
    pub fn set_cursor(&mut self, x: f32, y: f32) {
        self.throttler.set_cursor(x, y);
    }

    /// Clears local cursor coordinates and triggers immediate flush.
    #[inline]
    pub fn clear_cursor(&mut self) {
        self.throttler.clear_cursor();
    }

    /// Updates local custom presence metadata (`<= negotiated max_presence_bytes`, zero allocs).
    ///
    /// Others get it unchecked, as something this client says about itself. Who it is, they learn
    /// from [`Self::people`].
    #[inline]
    pub fn set_presence_meta(&mut self, meta: &[u8]) -> Result<(), SyncError> {
        self.throttler.set_meta(meta)
    }

    /// Polls the client-side coalescer and writes a `PresenceFrame` into `dst` (0 heap allocs).
    #[inline]
    pub fn poll_presence_into(
        &mut self,
        now_ms: u64,
        dst: &mut [u8],
    ) -> Result<Option<usize>, SyncError> {
        if self.status == RoomStatus::Refused {
            return Ok(None);
        }
        self.throttler
            .poll_flush_into(self.room_id, self.peer_id, now_ms, dst)
    }

    /// Queues a local record for the room. Text that continues the last unsent record joins it, so
    /// a paragraph typed offline is one record instead of one per keystroke.
    pub(crate) fn queue_local_record(&mut self, rec: CrdtRecord) {
        if !self.key_rejections.is_empty() {
            let rejections = &mut self.key_rejections;
            self.doc.each_key(&rec, |key| {
                rejections.remove(&key);
            });
        }
        let online = self.status == RoomStatus::Connected || self.status == RoomStatus::Syncing;
        let open = !online || !self.pending_records.is_empty();
        let last = self.unacked_records.last().map(|last| last.op_ids().last());
        let joined = open
            && last.is_some_and(|last| self.can_join(last, rec.op_ids().id))
            && self
                .unacked_records
                .last_mut()
                .is_some_and(|last| join_text(last, &rec));
        if joined {
            if let Some(last) = self.pending_records.last_mut() {
                join_text(last, &rec);
            }
            return;
        }
        if online {
            self.pending_records.push(rec.clone());
        }
        self.unacked_records.push(rec);
    }
}

/// Appends the text operation `next` to `last` when both are one run of typing or deleting.
fn join_text(last: &mut CrdtRecord, next: &CrdtRecord) -> bool {
    match (last, next) {
        (
            CrdtRecord::Text {
                namespace,
                text_id,
                op,
            },
            CrdtRecord::Text {
                namespace: next_namespace,
                text_id: next_id,
                op: next,
            },
        ) => namespace == next_namespace && text_id == next_id && op.try_append(next),
        _ => false,
    }
}
