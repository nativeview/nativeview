//! Incoming `SyncFrame` and `PresenceFrame` handlers for [`SyncClient`].

use nativeview_crdt::OpId;
use nativeview_crdt::text::{IdSpan, TextError};

use crate::error::SyncError;
use crate::wire::{
    PresenceFrameView, PresenceOp, SyncBody, SyncFrame, SyncRejectReason,
};

use super::{RejectedOp, RoomStatus, SyncClient};

impl SyncClient {
    /// The room does not take this client, or not any more. What it wrote and the room has not
    /// confirmed stays, for a later join.
    fn refuse_join(&mut self, reason: SyncRejectReason, detail: String) {
        self.status = RoomStatus::Refused;
        self.presence.clear();
        self.pending_records.clear();
        self.sync_outbox.clear();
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
                    self.refuse_join(SyncRejectReason::UnsupportedVersion, error.to_string());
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
        match frame.body {
            SyncBody::JoinAck {
                assigned_peer_id,
                role,
                authority_mode,
                presence_hz,
                max_presence_bytes,
                room_epoch,
                version_vector: server_vv,
            } => {
                if assigned_peer_id != self.peer_id {
                    if self.doc.version_vector().is_empty() && self.unacked_records.is_empty() {
                        self.peer_id = assigned_peer_id;
                        self.doc.rebind_local_peer(assigned_peer_id);
                    } else {
                        return Err(SyncError::PeerSpoofing {
                            session_peer: self.peer_id,
                            record_peer: assigned_peer_id,
                        });
                    }
                }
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
                self.status = RoomStatus::Connected;
                self.join_refusal = None;

                let server_seen_local = server_vv.get(self.peer_id);
                if server_seen_local > self.sent_through {
                    self.renumber_unsent(server_seen_local, now_ms);
                }
                if server_seen_local > 0 {
                    self.confirm_ops_through(server_seen_local);
                    self.doc.reserve_local_seq(server_seen_local);
                }

                // Push any local offline edits missing from the server's version vector.
                let offline_delta = self.catch_up_for(&server_vv);
                if !offline_delta.records.is_empty()
                    || self.doc.version_vector().get(self.peer_id) > server_seen_local
                {
                    self.sync_outbox.push_back(
                        SyncFrame::new(
                            self.room_id,
                            SyncBody::SyncDelta {
                                room_epoch: self.room_epoch,
                                delta: offline_delta,
                            },
                        )
                        .as_catch_up(server_vv),
                    );
                }
                if core::mem::take(&mut self.missed_delta) {
                    self.enqueue_digest_frame();
                }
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
                let server_seen_local = remote_vv.get(self.peer_id);
                if server_seen_local > 0 {
                    self.confirm_ops_through(server_seen_local);
                }
                let catchup = self.catch_up_for(&remote_vv);
                if !catchup.records.is_empty()
                    || self.doc.version_vector().get(self.peer_id) > server_seen_local
                {
                    self.sync_outbox.push_back(
                        SyncFrame::new(
                            self.room_id,
                            SyncBody::SyncDelta {
                                room_epoch: self.room_epoch,
                                delta: catchup,
                            },
                        )
                        .as_catch_up(remote_vv.clone()),
                    );
                }
                if !self.doc.reported_version().dominates(&remote_vv)
                    || self.people.revision() < people
                {
                    self.enqueue_digest_frame();
                }
            }
            // Only the acknowledgement tells which of its own operations the room already knows, so
            // nothing can be merged before it.
            SyncBody::SyncDelta { .. } if self.status == RoomStatus::Connecting => {
                self.missed_delta = true;
            }
            SyncBody::SyncDelta { room_epoch, delta } => {
                if self.room_epoch != 0 && room_epoch != self.room_epoch {
                    return Err(SyncError::EpochMismatch {
                        expected: self.room_epoch,
                        actual: room_epoch,
                    });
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
                        self.settle_owed_counts()?;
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
            SyncBody::SyncAck { peer_id, acked_seq } => {
                if peer_id == self.peer_id {
                    self.confirm_ops_through(acked_seq);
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
                    self.refuse_join(reason, detail);
                    return Ok(());
                }
                if self.is_retracted(rejected) {
                    return Ok(());
                }
                for key in self.rollback_rejected(rejected, now_ms) {
                    self.key_rejections.insert(key, reason);
                    if let Some(slot) = self.doc.slot_for_key(key) {
                        self.doc.mark_slot_dirty(slot);
                    }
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
            SyncBody::JoinRoom { .. } | SyncBody::LeaveRoom { .. } => {}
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
