//! Remote peer-node (room broker) ingestion helpers for [`Room`].
//!
//! Applies already-validated CRDT deltas, anti-entropy state snapshots, presence updates, and
//! peer-leave notifications received from a sibling server node without attributing them to a
//! local transport session and without re-broadcasting back upstream.

use bytes::Bytes;
use nativeview_crdt::NvCrdtDelta;

use super::{OutboundChannel, Room, RoomPolicy};
use crate::error::SyncError;
use crate::presence::{PresenceIngestOutcome, seq_is_newer};
use crate::wire::{
    PresenceFrameView, PresenceOp, SYNC_FLAG_AUTHORITATIVE_OVERRIDE, SYNC_FLAG_HAS_PROOFS,
    SYNC_FLAG_PEER_RETIRED, SnapshotReassembler, SyncBody, SyncFrame,
};

/// Maximum concurrent in-flight broker chunked snapshot transfers tracked per room.
const MAX_CONCURRENT_BROKER_SNAPSHOTS: usize = 16;

/// Borrowed or owned wire payload so reassembled broker snapshots restamp epoch in place.
enum FrameBytes<'a> {
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
}

impl FrameBytes<'_> {
    fn into_restamped(self, room_epoch: u32) -> Bytes {
        let mut buf = match self {
            Self::Borrowed(slice) => slice.to_vec(),
            Self::Owned(vec) => vec,
        };
        SyncFrame::restamp_epoch(&mut buf, room_epoch);
        Bytes::from(buf)
    }
}

impl<P: RoomPolicy> Room<P> {
    /// Merges a CRDT `SyncDelta` or `StateSnapshot` [`SyncFrame`] received from a peer server node
    /// into `self.doc` idempotently and passes it on to all locally connected wire peers iff at least
    /// one CRDT record changed logical state. `encoded` is the same frame as bytes.
    ///
    /// Returns the frame for sessions this node hosts itself, or `None` when nothing in it was new.
    pub fn apply_remote_sync_frame(
        &mut self,
        frame: SyncFrame,
        encoded: &[u8],
        now_ms: u64,
    ) -> Result<Option<Bytes>, SyncError> {
        self.apply_remote_sync_frame_inner(frame, FrameBytes::Borrowed(encoded), now_ms)
    }

    fn apply_remote_sync_frame_inner(
        &mut self,
        frame: SyncFrame,
        encoded: FrameBytes<'_>,
        now_ms: u64,
    ) -> Result<Option<Bytes>, SyncError> {
        if frame.room_id != self.config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.config.room_id,
                actual: frame.room_id,
            });
        }
        let flags = frame.flags;
        let is_catchup = frame.completes(self.doc.version_vector());
        let since = frame.since.clone();
        let delta = match frame.body {
            SyncBody::SyncDelta { delta, .. } => delta,
            SyncBody::SnapshotChunk {
                room_epoch,
                transfer_id,
                chunk_index,
                total_chunks,
                total_bytes,
                payload,
            } => {
                let key = (room_epoch, transfer_id);
                if !self.remote_pending_snapshots.contains_key(&key)
                    && self.remote_pending_snapshots.len() >= MAX_CONCURRENT_BROKER_SNAPSHOTS
                    && let Some(&evict) = self.remote_pending_snapshots.keys().next()
                {
                    self.remote_pending_snapshots.remove(&evict);
                }
                let mut slot = self.remote_pending_snapshots.remove(&key);
                let result = SnapshotReassembler::push_chunk(
                    &mut slot,
                    room_epoch,
                    transfer_id,
                    chunk_index,
                    total_chunks,
                    total_bytes,
                    payload,
                    self.config.max_snapshot_bytes,
                );
                if let Some(pending) = slot {
                    self.remote_pending_snapshots.insert(key, pending);
                }
                let Some(combined) = result? else {
                    return Ok(None);
                };
                let inner = SyncFrame::decode_snapshot(&combined, self.config.max_snapshot_bytes)?;
                return self.apply_remote_sync_frame_inner(inner, FrameBytes::Owned(combined), now_ms);
            }
            _ => return Ok(None),
        };
        self.announce_new(delta.records.iter().map(|rec| rec.op_ids().id.peer));
        let vv_before = (flags & SYNC_FLAG_PEER_RETIRED != 0)
            .then(|| self.doc.version_vector_digest());
        // The origin node names operations it did not pass on (`CrdtRecord::Skipped`), so a gap here
        // means that a packet between the nodes got lost, which the next resync has to repair.
        let applied = self
            .doc
            .apply_delta_with_frontier(&delta, now_ms, is_catchup)?;
        let mut retired_changed = false;
        if (flags & SYNC_FLAG_PEER_RETIRED) != 0 {
            let lost: Vec<nativeview_crdt::text::IdSpan> = delta
                .records
                .iter()
                .filter_map(|rec| match rec {
                    nativeview_crdt::CrdtRecord::Skipped { ids }
                        if ids.id.peer != self.config.server_peer_id
                            && ids.id.peer != nativeview_crdt::PeerId::SEED
                            && ids.id.peer.as_u64() < super::RESERVED_SERVER_NODE_PEER_MIN =>
                    {
                        Some(*ids)
                    }
                    _ => None,
                })
                .collect();
            for span in &lost {
                if self.retired_peers.insert(span.id.peer) {
                    retired_changed = true;
                }
            }
            if self.doc.close_lost_peer_gaps(&lost) > 0 {
                retired_changed = true;
            }
            if vv_before.is_some_and(|before| before != self.doc.version_vector_digest()) {
                retired_changed = true;
            }
            if retired_changed {
                self.state_epoch_bump = self.state_epoch_bump.wrapping_add(1);
            }
        }
        if applied == 0 && !retired_changed {
            return Ok(None);
        }
        // Every node has an epoch of its own, and everyone here goes by this one's.
        let own = encoded.into_restamped(self.room_epoch);
        // Between servers, deleted text travels along. Participants get it when it returns.
        let mut bytes = own.clone();
        let returned = self.doc.take_returned_text();
        let rewritten = self.outgoing(&delta.records, returned);
        let needs_proofs = self.config.signing_key.is_some()
            && (flags & SYNC_FLAG_HAS_PROOFS) == 0
            && !delta.records.is_empty();
        if rewritten.is_some() || needs_proofs {
            let records = rewritten.unwrap_or(delta.records);
            let (out_flags, proofs) = if let Some(key) = self.config.signing_key {
                let mut signed = Vec::with_capacity(records.len());
                for rec in &records {
                    signed.push(super::auth::sign_record(&key, self.config.room_id, rec)?);
                }
                let f = if signed.is_empty() {
                    flags & !SYNC_FLAG_HAS_PROOFS
                } else {
                    flags | SYNC_FLAG_HAS_PROOFS
                };
                (f, signed)
            } else {
                (flags & !SYNC_FLAG_HAS_PROOFS, Vec::new())
            };
            let outgoing = SyncFrame {
                flags: out_flags,
                room_id: self.config.room_id,
                since,
                proofs,
                body: SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: NvCrdtDelta { records, ..delta },
                },
            };
            bytes = Bytes::from(outgoing.encode_snapshot(self.config.max_snapshot_bytes)?);
        }
        let max_payload = nativeview_crdt::MAX_WIRE_BYTES
            .saturating_sub(crate::wire::frame::SNAPSHOT_CHUNK_HEADER_OVERHEAD);
        let chunk_limit = self
            .config
            .snapshot_chunk_bytes
            .min(self.config.max_delta_bytes)
            .min(max_payload)
            .max(256);
        let is_override = (flags & SYNC_FLAG_AUTHORITATIVE_OVERRIDE) != 0;
        let cap = self.config.per_peer_outbox_cap;
        if bytes.len() > chunk_limit {
            let transfer_id = self.next_transfer_id;
            self.next_transfer_id = self.next_transfer_id.wrapping_add(1).max(1);
            let chunks = SyncFrame::chunk_snapshot_bytes(
                self.config.room_id,
                self.room_epoch,
                transfer_id,
                &bytes,
                chunk_limit,
                self.config.max_snapshot_bytes,
            )?;
            let max_snap = self.config.max_snapshot_bytes;
            for session in self.peers.values_mut() {
                session.enqueue_snapshot_chunks(chunks.clone(), max_snap);
            }
        } else {
            for session in self.peers.values_mut() {
                if is_override {
                    session.push_reliable_control(OutboundChannel::ReliableSync, bytes.clone());
                } else {
                    session.push_reliable_delta(bytes.clone(), cap);
                }
            }
        }
        Ok(Some(own))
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
