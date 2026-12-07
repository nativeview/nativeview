//! Incoming `SyncFrame` and `PresenceFrame` handlers for [`SyncClient`].

use crate::doc::record_state_key;
use crate::error::SyncError;
use crate::wire::{
    PresenceFrameView, PresenceOp, SyncBody, SyncFrame, SYNC_FLAG_FULL_SNAPSHOT,
};

use super::{RejectedOp, RoomStatus, SyncClient};

impl SyncClient {
    /// Handles an incoming [`SyncFrame`] from the room.
    pub fn handle_sync_frame(&mut self, frame: SyncFrame, now_ms: u64) -> Result<(), SyncError> {
        if frame.room_id != self.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.room_id,
                actual: frame.room_id,
            });
        }
        let flags = frame.flags;
        match frame.body {
            SyncBody::JoinAck {
                assigned_peer_id,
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

                let server_seen_local = server_vv.get(self.peer_id);
                if server_seen_local > 0 {
                    self.confirm_ops_through(server_seen_local);
                }

                // Push any local offline edits missing from the server's version vector.
                self.pending_records.clear();
                let offline_delta = self.doc.delta_since_for_peer(self.peer_id, &server_vv);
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
                        .with_flags(SYNC_FLAG_FULL_SNAPSHOT),
                    );
                }
            }
            SyncBody::SyncDigest {
                room_epoch,
                version_vector: remote_vv,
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
                let catchup = self.doc.delta_since_for_peer(self.peer_id, &remote_vv);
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
                        .with_flags(SYNC_FLAG_FULL_SNAPSHOT),
                    );
                }
                if !self.doc.version_vector().dominates(&remote_vv) {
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
                let is_catchup = (flags & SYNC_FLAG_FULL_SNAPSHOT) != 0;
                let _ = self
                    .doc
                    .apply_delta_with_frontier(&delta, now_ms, is_catchup)?;
                if !self.optimistic_backups.is_empty() {
                    for rec in &delta.records {
                        let key = record_state_key(rec);
                        if self.optimistic_backups.contains_key(&key) {
                            self.mirror_remote_record_to_backup(rec);
                        }
                    }
                }
            }
            SyncBody::SyncAck { peer_id, acked_seq } => {
                if peer_id == self.peer_id {
                    self.confirm_ops_through(acked_seq);
                }
            }
            SyncBody::SyncReject {
                rejected_op,
                reason,
                detail,
            } => {
                if let Some(key) = self.rollback_rejected_op(rejected_op, now_ms) {
                    self.key_rejections.insert(key, reason);
                    if let Some(slot) = self.doc.slot_for_key(key) {
                        self.doc.mark_slot_dirty(slot);
                    }
                }
                self.rejections.push(RejectedOp {
                    op_id: rejected_op,
                    reason,
                    detail,
                });
            }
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
