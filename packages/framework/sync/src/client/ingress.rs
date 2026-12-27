//! Incoming `SyncFrame` and `PresenceFrame` handlers for [`SyncClient`].

use nativeview_crdt::OpId;
use nativeview_crdt::text::{IdSpan, TextError};

use crate::error::SyncError;
use crate::wire::{
    PresenceFrameView, PresenceOp, SnapshotReassembler, SyncBody, SyncFrame, SyncRejectReason,
};

use super::{OrphanedText, RejectedOp, RoomStatus, SyncClient};

impl SyncClient {
    /// The room does not take this client, or not any more. What it wrote and the room has not
    /// confirmed stays, for a later join.
    fn refuse_join(&mut self, reason: SyncRejectReason, detail: String, now_ms: u64) {
        self.status = RoomStatus::Refused;
        self.behind = None;
        self.pending_snapshot = None;
        self.presence.clear();
        self.pending_records.clear();
        self.sync_outbox.clear();
        self.plan_retry(reason, now_ms);
        let refusal = RejectedOp {
            ops: IdSpan::new(OpId::new(self.peer_id, 0), 1),
            reason,
            detail,
        };
        self.rejections.push(refusal.clone());
        self.join_refusal = Some(refusal);
    }

    /// Handles an incoming frame as bytes of at most `max_delta_bytes`.
    ///
    /// A room that speaks another version cannot be joined; that ends in [`RoomStatus::Refused`]
    /// as well, so that nobody waits for an answer that will never be understood.
    pub fn handle_sync_bytes(
        &mut self,
        bytes: &[u8],
        max_delta_bytes: usize,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        match SyncFrame::decode(bytes, max_delta_bytes) {
            Ok(frame) => self.handle_sync_frame(frame, now_ms),
            Err(error) => {
                if let SyncError::UnsupportedVersion(_) = error
                    && self.status == RoomStatus::Connecting
                {
                    let reason = SyncRejectReason::UnsupportedVersion;
                    self.refuse_join(reason, error.to_string(), now_ms);
                }
                Err(error)
            }
        }
    }

    /// Handles an incoming [`SyncFrame`] from the room.
    pub fn handle_sync_frame(&mut self, frame: SyncFrame, now_ms: u64) -> Result<(), SyncError> {
        if frame.room_id != self.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.room_id,
                actual: frame.room_id,
            });
        }
        let is_catchup = frame.completes(self.doc.version_vector());
        let is_whole = is_catchup && frame.since.is_empty();
        match frame.body {
            SyncBody::JoinAck {
                role,
                authority_mode,
                presence_hz,
                max_presence_bytes,
                room_epoch,
                seen,
                acked,
                behind,
                takes_over,
            } => {
                self.role = role;
                self.authority_mode = authority_mode;
                self.presence_hz = presence_hz.max(1);
                self.room_epoch = room_epoch;
                self.doc.set_room_epoch(room_epoch);
                self.presence.clear();
                self.throttler
                    .set_interval_ms((1_000u64 / u64::from(self.presence_hz)).max(1));
                self.throttler.set_max_meta_bytes(max_presence_bytes);
                self.throttler.reset_for_join();
                self.join_refusal = None;
                self.retry = None;
                self.pending_snapshot = None;
                self.confirm_ops_through(acked);
                if behind.is_empty() && !takes_over {
                    self.behind = None;
                    self.state_epoch = room_epoch;
                    self.status = RoomStatus::Connected;
                    self.push_own_since(seen);
                } else {
                    self.status = RoomStatus::Syncing;
                    self.begin_rewind(behind, seen, takes_over, now_ms);
                }
                if core::mem::take(&mut self.missed_delta) {
                    self.enqueue_digest_frame();
                }
            }
            // Only the acknowledgement tells which of its own operations the room already knows, so
            // nothing can be merged before it.
            SyncBody::SyncDelta { .. } | SyncBody::SyncDigest { .. }
                if matches!(self.status, RoomStatus::Connecting | RoomStatus::Refused) =>
            {
                self.missed_delta = true;
            }
            SyncBody::SyncDigest {
                room_epoch,
                version_vector: remote_vv,
                people,
                ..
            } => {
                if self.room_epoch != 0 && room_epoch != self.room_epoch {
                    return Err(SyncError::EpochMismatch {
                        expected: self.room_epoch,
                        actual: room_epoch,
                    });
                }
                let seen = remote_vv.get(self.peer_id);
                if self.behind.is_none() && self.doc.last_local_seq() > seen {
                    self.push_own_since(seen);
                }
                if !self.doc.reported_version().dominates(&remote_vv)
                    || self.people.revision() < people
                {
                    self.enqueue_digest_frame();
                }
            }
            SyncBody::SyncDelta { room_epoch, delta } => {
                if self.room_epoch != 0 && room_epoch != self.room_epoch {
                    return Err(SyncError::EpochMismatch {
                        expected: self.room_epoch,
                        actual: room_epoch,
                    });
                }
                for proof in frame.proofs {
                    self.op_proofs.insert(proof.ops, proof);
                }
                if !self.op_proofs.is_empty() {
                    for rec in &delta.records {
                        let ops = rec.op_ids();
                        if let Some(&proof) = self.op_proofs.get(&ops) {
                            self.signed_records
                                .insert((ops.id.peer.0, ops.id.seq, ops.len), (rec.clone(), proof));
                        }
                    }
                }
                if is_whole && self.behind.as_ref().is_some_and(|b| b.is_settled) {
                    return self.adopt_room_state(&delta, now_ms);
                }
                match self
                    .doc
                    .apply_delta_with_frontier(&delta, now_ms, is_catchup)
                {
                    // The room sent all it has, and that includes every own operation it judged.
                    // Others that do not wait for a verdict were overwritten before anyone saw
                    // them; after a reset nobody else could fill that gap.
                    Ok(_)
                        if is_catchup
                            && delta.version_vector.get(self.peer_id) >= self.judged_through =>
                    {
                        self.doc.close_own_gaps();
                    }
                    Ok(_) => {}
                    // Too much is missing to keep more: ask for a complete catch-up instead of
                    // failing the connection.
                    Err(
                        SyncError::OutOfOrderGapLimitExceeded { .. }
                        | SyncError::Text(TextError::TooManyWaiting),
                    ) => {
                        self.enqueue_digest_frame();
                        return Ok(());
                    }
                    Err(err) => return Err(err),
                }
                if !self.optimistic_backups.is_empty() {
                    for rec in &delta.records {
                        self.mirror_to_backup(rec);
                    }
                }
            }
            SyncBody::SnapshotChunk {
                room_epoch,
                transfer_id,
                chunk_index,
                total_chunks,
                total_bytes,
                payload,
            } => {
                if self.room_epoch != 0 && room_epoch != self.room_epoch {
                    return Err(SyncError::EpochMismatch {
                        expected: self.room_epoch,
                        actual: room_epoch,
                    });
                }
                if let Some(combined) = SnapshotReassembler::push_chunk(
                    &mut self.pending_snapshot,
                    room_epoch,
                    transfer_id,
                    chunk_index,
                    total_chunks,
                    total_bytes,
                    payload,
                    self.max_snapshot_bytes,
                )? {
                    let inner = SyncFrame::decode_snapshot(&combined, self.max_snapshot_bytes)?;
                    return self.handle_sync_frame(inner, now_ms);
                }
            }
            SyncBody::SyncAck { peer_id, acked_seq } => {
                if peer_id == self.peer_id {
                    self.confirm_ops_through(acked_seq);
                    self.watched_block_texts
                        .retain(|op, _| op.seq > acked_seq);
                }
            }
            SyncBody::SyncReject {
                rejected,
                reason,
                detail,
            } => {
                // Sequence number 0 stands for no operation: this is about the client itself.
                if rejected.id.seq == 0
                    && (self.status == RoomStatus::Connecting || reason.ends_membership())
                {
                    if reason == SyncRejectReason::NotJoined && self.status != RoomStatus::Refused {
                        self.on_reconnect();
                    } else {
                        self.refuse_join(reason, detail, now_ms);
                    }
                    return Ok(());
                }
                // An offer in the name of someone else: nothing here has to be taken back.
                if rejected.id.seq != 0 && rejected.id.peer != self.peer_id {
                    self.rejections.push(RejectedOp {
                        ops: rejected,
                        reason,
                        detail,
                    });
                    return Ok(());
                }
                if self.is_retracted(rejected) {
                    return Ok(());
                }
                // Capture recoverable text of any watched optimistic block BEFORE rollback
                // retracts the unit's text/block records.
                let widened = self.doc.units.widen(rejected);
                let pre_rollback_orphans: Vec<(OpId, crate::handles::StateKey, String)> = self
                    .watched_block_texts
                    .iter()
                    .filter(|(op, _)| widened.contains(**op))
                    .map(|(&op, &key)| {
                        let text = self
                            .doc
                            .read_text(key)
                            .map_or_else(String::new, |t| t.as_str().to_owned());
                        (op, key, text)
                    })
                    .collect();
                for key in self.rollback_rejected(rejected, now_ms) {
                    self.key_rejections.insert(key, reason);
                    if let Some(slot) = self.doc.slot_for_key(key) {
                        self.doc.mark_slot_dirty(slot);
                    }
                }
                for (block_op, text_key, text) in pre_rollback_orphans {
                    self.watched_block_texts.remove(&block_op);
                    self.rejected_block_texts.insert(text_key, (block_op, reason));
                    self.orphaned_texts.push(OrphanedText {
                        block_op,
                        text_key,
                        text,
                        reason,
                    });
                }
                self.rejections.push(RejectedOp {
                    ops: rejected,
                    reason,
                    detail,
                });
            }
            SyncBody::People(update) => {
                if !self.people.follow(&update) {
                    self.enqueue_digest_frame();
                }
            }
            SyncBody::AccessChanged { role } => self.role = role,
            SyncBody::JoinRoom { .. } | SyncBody::LeaveRoom { .. } | SyncBody::Offer(_) => {}
        }
        Ok(())
    }

    /// Handles an incoming `PresenceFrame` payload (`Update`, `BatchSnapshot`, or `PeerLeft`).
    pub fn handle_presence_bytes(&mut self, bytes: &[u8], now_ms: u64) -> Result<usize, SyncError> {
        let view = PresenceFrameView::decode(bytes)?;
        if view.header.room_id != self.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.room_id,
                actual: view.header.room_id,
            });
        }
        let mut applied = 0usize;
        for entry in view.entries() {
            if entry.header.peer_id == self.peer_id {
                continue;
            }
            match view.header.op {
                PresenceOp::PeerLeft => {
                    if self.presence.remove_peer_at(entry.header.peer_id, now_ms) {
                        applied += 1;
                    }
                }
                PresenceOp::BatchSnapshot => {
                    let _ = self.presence.ingest_snapshot_entry(entry, now_ms)?;
                    applied += 1;
                }
                PresenceOp::Update => {
                    let _ = self.presence.ingest_update(None, entry, now_ms)?;
                    applied += 1;
                }
            }
        }
        Ok(applied)
    }
}
