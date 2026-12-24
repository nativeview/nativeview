//! Remote peer-node (room broker) ingestion helpers for [`Room`].
//!
//! Applies already-validated CRDT deltas, anti-entropy state snapshots, presence updates, and
//! peer-leave notifications received from a sibling server node without attributing them to a
//! local transport session and without re-broadcasting back upstream.

use bytes::Bytes;
use nativeview_crdt::NvCrdtDelta;

use super::{OutboundChannel, Room, RoomPolicy};
use crate::error::SyncError;
use crate::presence::{seq_is_newer, PresenceIngestOutcome};
use crate::wire::{
    PresenceFrameView, PresenceOp, SyncBody, SyncFrame, SYNC_FLAG_AUTHORITATIVE_OVERRIDE,
};

impl<P: RoomPolicy> Room<P> {
    /// Merges a CRDT `SyncDelta` or `StateSnapshot` [`SyncFrame`] received from a peer server node
    /// into `self.doc` idempotently and fans `raw_bytes` out to all locally connected wire peers
    /// iff at least one CRDT record changed logical state.
    ///
    /// Returns `Ok(true)` when logical document state changed (and local peers were enqueued), or
    /// `Ok(false)` when the incoming delta/snapshot was already fully observed.
    pub fn apply_remote_sync_frame(
        &mut self,
        frame: SyncFrame,
        raw_bytes: Bytes,
        now_ms: u64,
    ) -> Result<bool, SyncError> {
        if frame.room_id != self.config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.config.room_id,
                actual: frame.room_id,
            });
        }
        let flags = frame.flags;
        let is_catchup = frame.completes(self.doc.version_vector());
        let since = frame.since.clone();
        let SyncBody::SyncDelta { room_epoch, delta } = frame.body else {
            return Ok(false);
        };
        if room_epoch != self.room_epoch {
            return Err(SyncError::EpochMismatch {
                expected: self.room_epoch,
                actual: room_epoch,
            });
        }
        self.announce_new(delta.records.iter().map(|rec| rec.op_ids().id.peer));
        // The origin node names operations it did not pass on (`CrdtRecord::Skipped`), so a gap here
        // means that a packet between the nodes got lost, which the next resync has to repair.
        let applied = self
            .doc
            .apply_delta_with_frontier(&delta, now_ms, is_catchup)?;
        if applied == 0 {
            return Ok(false);
        }
        // Between servers, deleted text travels along. Participants get it when it returns.
        let mut bytes = raw_bytes;
        let returned = self.doc.take_returned_text();
        if let Some(records) = self.outgoing(&delta.records, returned) {
            let outgoing = SyncFrame {
                flags,
                room_id: self.config.room_id,
                since,
                body: SyncBody::SyncDelta {
                    room_epoch,
                    delta: NvCrdtDelta { records, ..delta },
                },
            };
            bytes = outgoing.encode_bytes()?;
        }
        let is_override = (flags & SYNC_FLAG_AUTHORITATIVE_OVERRIDE) != 0;
        let cap = self.config.per_peer_outbox_cap;
        for session in self.peers.values_mut() {
            if is_override {
                session.push_reliable_control(OutboundChannel::ReliableSync, bytes.clone());
            } else {
                session.push_reliable_delta(bytes.clone(), cap);
            }
        }
        Ok(true)
    }

    /// Applies a `PresenceFrame` (`Update`, `BatchSnapshot`, or `PeerLeft`) received from a peer
    /// server node into `self.presence` without binding a local [`crate::SessionId`].
    ///
    /// Entries whose `peer_id` is currently owned by a locally connected session on this node are
    /// skipped so a stale remote `PeerLeft` or delayed update after peer migration never clobbers
    /// an active local session.
    pub fn apply_remote_presence_bytes(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<usize, SyncError> {
        let view = PresenceFrameView::decode(bytes)?;
        if view.header.room_id != self.config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.config.room_id,
                actual: view.header.room_id,
            });
        }

        let max_meta = usize::from(self.config.max_presence_bytes);
        for entry in view.entries() {
            if entry.meta.len() > max_meta {
                return Err(SyncError::PayloadTooLarge {
                    kind: "presence_meta",
                    len: entry.meta.len(),
                    max: max_meta,
                });
            }
        }

        let mut accepted = 0usize;
        for entry in view.entries() {
            let peer_id = entry.header.peer_id;
            if self.peer_id_to_session.contains_key(&peer_id) {
                continue;
            }
            if view.header.op != PresenceOp::PeerLeft {
                self.announce_new(core::iter::once(peer_id));
            }
            match view.header.op {
                PresenceOp::PeerLeft => {
                    if self.presence.remove_peer_at(peer_id, now_ms) {
                        accepted += 1;
                        self.broadcast_peer_left(peer_id, None, now_ms);
                    }
                }
                PresenceOp::BatchSnapshot | PresenceOp::Update => {
                    if view.header.op == PresenceOp::BatchSnapshot
                        && let Some((slot, _)) = self.presence.get(peer_id)
                        && !seq_is_newer(entry.header.seq, slot.seq)
                    {
                        continue;
                    }
                    let outcome = if view.header.op == PresenceOp::BatchSnapshot {
                        self.presence.ingest_snapshot_entry(entry, now_ms)?
                    } else {
                        self.presence.ingest_update(None, entry, now_ms)?
                    };
                    match outcome {
                        PresenceIngestOutcome::Joined => {
                            accepted += 1;
                            self.broadcast_peer_joined_snapshot(entry, None, now_ms);
                        }
                        PresenceIngestOutcome::Updated { .. } => {
                            accepted += 1;
                        }
                        PresenceIngestOutcome::PeerLeft => {
                            accepted += 1;
                            self.broadcast_peer_left(peer_id, None, now_ms);
                        }
                        PresenceIngestOutcome::StaleIgnored => {}
                    }
                }
            }
        }
        Ok(accepted)
    }
}
