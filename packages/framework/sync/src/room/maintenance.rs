//! Room maintenance: departed-peer retirement, observed-frontier compaction with undo barrier,
//! and signed / chunked catch-up snapshot framing.

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, PeerId, VersionVector};

use super::{Room, RoomPolicy};
use crate::doc::DocCompactionStats;
use crate::error::SyncError;
use crate::wire::frame::SNAPSHOT_CHUNK_HEADER_OVERHEAD;
use crate::wire::{SYNC_FLAG_PEER_RETIRED, SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    /// Returns `true` if `peer` has been permanently retired via [`Self::retire_peer`].
    #[inline]
    pub fn is_peer_retired(&self, peer: PeerId) -> bool {
        self.retired_peers.contains(&peer)
    }

    /// Permanently retires a departed peer, closing any unbridged sequence gaps in the room's
    /// document, bumping the room save revision, and broadcasting `CrdtRecord::Skipped` records
    /// to all connected peers so no replica stalls waiting forever for lost frames from `peer`.
    pub fn retire_peer(&mut self, peer: PeerId, now_ms: u64) -> Result<Vec<IdSpan>, SyncError> {
        Ok(self.retire_peer_with_frame(peer, now_ms)?.0)
    }

    /// Same as [`Self::retire_peer`], also returning the encoded `CrdtRecord::Skipped` `SyncDelta`
    /// frame (if any gaps were closed) for forwarding to hosted UI sessions and horizontal brokers.
    pub fn retire_peer_with_frame(
        &mut self,
        peer: PeerId,
        now_ms: u64,
    ) -> Result<(Vec<IdSpan>, Option<Bytes>), SyncError> {
        if peer == self.config.server_peer_id || peer == PeerId::SEED {
            return Err(SyncError::InvalidValue("cannot retire reserved server peer"));
        }
        let newly_retired = self.retired_peers.insert(peer);
        self.peer_frontiers.remove(&peer);
        if let Some(sid) = self.peer_id_to_session.get(&peer).copied() {
            self.remove(
                sid,
                SyncRejectReason::AccessRevoked,
                "peer permanently retired",
                now_ms,
            );
        }
        let lost = self.doc.retire_peer(peer);
        if newly_retired || !lost.is_empty() {
            self.state_epoch_bump = self.state_epoch_bump.wrapping_add(1);
        }
        let mut broadcast_frame = None;
        if !lost.is_empty() {
            let records: Vec<CrdtRecord> = lost
                .iter()
                .copied()
                .map(|ids| CrdtRecord::Skipped { ids })
                .collect();
            let mut vv = VersionVector::new();
            if let Some(last) = lost.last() {
                vv.set_max(peer, last.last().seq);
            }
            let frame = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: NvCrdtDelta::new(self.config.server_peer_id, vv, records),
                },
            )
            .with_flags(SYNC_FLAG_PEER_RETIRED)
            .encode_bytes()?;
            let cap = self.config.per_peer_outbox_cap;
            for session in self.peers.values_mut() {
                session.push_reliable_delta(frame.clone(), cap);
            }
            broadcast_frame = Some(frame);
        }
        Ok((lost, broadcast_frame))
    }

    /// Returns the highest causal frontier known to have been observed by every currently
    /// connected peer (intersected with the room's own frontier).
    pub fn observed_frontier(&self) -> VersionVector {
        let mut min_vv = self.doc.version_vector().clone();
        for session in self.peers.values() {
            let peer = session.principal.peer_id;
            let Some(reported) = self.peer_frontiers.get(&peer) else {
                return VersionVector::new();
            };
            let mut next = VersionVector::new();
            for (p, seq) in min_vv.iter() {
                let both = seq.min(reported.get(p));
                if both > 0 {
                    next.set_max(p, both);
                }
            }
            min_vv = next;
        }
        min_vv
    }

    /// Compacts causally stable tombstones and delete logs across the room's document up to
    /// `undo_safe_frontier` intersected with [`Self::observed_frontier`], ensuring compaction
    /// never crosses either an active undo barrier or an unobserved peer frontier.
    pub fn compact(&mut self, undo_safe_frontier: &VersionVector) -> DocCompactionStats {
        let observed = self.observed_frontier();
        let mut safe = VersionVector::new();
        for (peer, seq) in undo_safe_frontier.iter() {
            let bound = seq.min(observed.get(peer));
            if bound > 0 {
                safe.set_max(peer, bound);
            }
        }
        let stats = self.doc.compact(&safe);
        if stats.text.removed_runs > 0
            || stats.text.removed_deletes > 0
            || stats.removed_rga_tombstones > 0
        {
            self.state_epoch_bump = self.state_epoch_bump.wrapping_add(1);
        }
        stats
    }

    /// Encodes a catch-up `SyncDelta` (including server HMAC provenance proofs when
    /// `signing_key` is configured) into either a single frame or a sequence of framed
    /// [`SyncBody::SnapshotChunk`] packets when the encoded delta exceeds `snapshot_chunk_bytes`.
    pub(crate) fn encode_catchup_frames(
        &mut self,
        catchup: NvCrdtDelta,
        since: VersionVector,
    ) -> Result<(Vec<Bytes>, bool), SyncError> {
        let proofs = if let Some(key) = self.config.signing_key {
            let mut signed = Vec::with_capacity(catchup.records.len());
            for rec in &catchup.records {
                signed.push(super::auth::sign_record(&key, self.config.room_id, rec)?);
            }
            signed
        } else {
            Vec::new()
        };
        let frame = SyncFrame::new(
            self.config.room_id,
            SyncBody::SyncDelta {
                room_epoch: self.room_epoch,
                delta: catchup,
            },
        )
        .as_catch_up(since)
        .with_proofs(proofs);
        let encoded = frame.encode_snapshot(self.config.max_snapshot_bytes)?;
        let max_payload = nativeview_crdt::MAX_WIRE_BYTES
            .saturating_sub(SNAPSHOT_CHUNK_HEADER_OVERHEAD);
        let chunk_limit = self
            .config
            .snapshot_chunk_bytes
            .min(self.config.max_delta_bytes)
            .min(max_payload)
            .max(256);
        if encoded.len() <= chunk_limit {
            return Ok((vec![Bytes::from(encoded)], false));
        }
        let chunk_count = encoded.len().div_ceil(chunk_limit);
        if chunk_count > super::config::MAX_PER_PEER_SNAPSHOT_CHUNKS {
            return Err(SyncError::SnapshotTooLarge {
                bytes: encoded.len(),
                max_bytes: super::config::MAX_PER_PEER_SNAPSHOT_CHUNKS.saturating_mul(chunk_limit),
            });
        }
        let transfer_id = self.next_transfer_id;
        self.next_transfer_id = self.next_transfer_id.wrapping_add(1).max(1);
        let chunks = SyncFrame::chunk_snapshot_bytes(
            self.config.room_id,
            self.room_epoch,
            transfer_id,
            &encoded,
            chunk_limit,
            self.config.max_snapshot_bytes,
        )?;
        Ok((chunks, true))
    }
}
