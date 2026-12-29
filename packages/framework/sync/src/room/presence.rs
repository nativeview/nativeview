//! Presence ingestion, zero-alloc tick flushing, and reliable join/leave broadcast on [`Room`].

use bytes::Bytes;
use nativeview_crdt::PeerId;

use super::{Room, RoomPolicy};
use crate::error::SyncError;
use crate::handles::SessionId;
use crate::presence::{PresenceIngestOutcome, PresenceTickScratch};
use crate::wire::{
    PRESENCE_FLAG_LEAVING, PRESENCE_SINGLE_UPDATE_BUF_LEN, PresenceEntryHeader, PresenceEntryRef,
    PresenceFrameView, PresenceOp, encode_single_presence_into,
};

impl<P: RoomPolicy> Room<P> {
    /// Processes raw `PresenceFrame` bytes from `session_id` (enforcing room & peer binding).
    pub fn handle_presence_bytes(
        &mut self,
        session_id: SessionId,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<usize, SyncError> {
        let Some(session) = self.peers.get(&session_id) else {
            return Err(SyncError::SessionNotFound(session_id));
        };
        let session_peer = session.principal.peer_id;
        let view = PresenceFrameView::decode(bytes)?;
        if view.header.room_id != self.config.room_id {
            return Err(SyncError::RoomMismatch {
                expected: self.config.room_id,
                actual: view.header.room_id,
            });
        }
        if view.header.op == PresenceOp::BatchSnapshot {
            return Err(SyncError::InvalidOp(view.header.op as u8));
        }

        // Atomic pre-validation pass before mutating `self.presence`.
        let max_meta = usize::from(self.config.max_presence_bytes);
        for entry in view.entries() {
            if entry.header.peer_id != session_peer {
                return Err(SyncError::PeerSpoofing {
                    session_peer,
                    record_peer: entry.header.peer_id,
                });
            }
            if entry.meta.len() > max_meta {
                return Err(SyncError::PayloadTooLarge {
                    kind: "presence_meta",
                    len: entry.meta.len(),
                    max: max_meta,
                });
            }
        }

        let mut accepted = 0usize;
        let mut leaving_peer = None;
        let mut joined_entry = None;
        for entry in view.entries() {
            if view.header.op == PresenceOp::PeerLeft {
                if self.presence.remove_peer_at(session_peer, now_ms) {
                    accepted += 1;
                    leaving_peer = Some(session_peer);
                    joined_entry = None;
                }
                continue;
            }
            match self
                .presence
                .ingest_update(Some(session_id), entry, now_ms)?
            {
                PresenceIngestOutcome::Joined => {
                    accepted += 1;
                    joined_entry = Some(entry);
                }
                PresenceIngestOutcome::Updated { .. } => {
                    accepted += 1;
                    if joined_entry.is_some() {
                        joined_entry = Some(entry);
                    }
                }
                PresenceIngestOutcome::PeerLeft => {
                    accepted += 1;
                    leaving_peer = Some(session_peer);
                    joined_entry = None;
                }
                PresenceIngestOutcome::StaleIgnored => {}
            }
        }
        if let Some(entry) = joined_entry {
            self.broadcast_peer_joined_snapshot(entry, Some(session_id), now_ms);
        }
        if let Some(peer_id) = leaving_peer {
            self.broadcast_peer_left(peer_id, Some(session_id), now_ms);
        }
        Ok(accepted)
    }

    /// Sweeps expired peers (broadcasting reliable `PeerLeft`) and packs all dirty presence
    /// entries into MTU-bounded (`<= 1,180 B`) frames inside caller-owned `scratch` with
    /// **0 heap allocations** in steady state (when no peers expired and `scratch` is warm).
    pub fn flush_presence_tick_into(
        &mut self,
        now_ms: u64,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        self.presence.sweep_expired_split(
            now_ms,
            &mut scratch.expired_peers,
            &mut scratch.expired_local_peers,
        );
        for &expired_peer in &scratch.expired_peers {
            self.broadcast_peer_left(expired_peer, None, now_ms);
        }
        self.presence
            .flush_dirty_frames_into(self.config.room_id, now_ms as u32, scratch)
    }

    /// Sweeps expired peers (broadcasting reliable `PeerLeft`) and packs all dirty presence
    /// entries into MTU-bounded (`<= 1,180 B`) datagrams pushed to every connected peer.
    pub fn flush_presence_tick(
        &mut self,
        now_ms: u64,
        scratch: &mut PresenceTickScratch,
    ) -> Result<usize, SyncError> {
        let frame_count = self.flush_presence_tick_into(now_ms, scratch)?;
        if frame_count == 0 || self.peers.is_empty() {
            return Ok(frame_count);
        }
        for i in 0..frame_count {
            if let Some(slice) = scratch.frame_slice(i) {
                let shared = Bytes::copy_from_slice(slice);
                for session in self.peers.values_mut() {
                    session.push_presence_datagram(shared.clone());
                }
            }
        }
        Ok(frame_count)
    }

    pub(crate) fn broadcast_peer_left(
        &mut self,
        peer_id: PeerId,
        exclude_session: Option<SessionId>,
        now_ms: u64,
    ) {
        let entry = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id,
                seq: 0,
                cursor_x_bits: nativeview_codec::CANONICAL_F32_NAN_BITS,
                cursor_y_bits: nativeview_codec::CANONICAL_F32_NAN_BITS,
                flags: PRESENCE_FLAG_LEAVING,
                meta_len: 0,
            },
            meta: &[],
        };
        self.broadcast_reliable_presence_entry(
            PresenceOp::PeerLeft,
            entry,
            exclude_session,
            now_ms,
        );
    }

    /// Broadcasts one authoritative `PresenceOp::BatchSnapshot` entry on `ReliablePresence` when
    /// a peer newly acquires a presence slot, clearing any remote `recently_left` tombstone from
    /// an earlier `PeerLeft` so quick reloads (`seq = 1`) propagate immediately.
    pub(crate) fn broadcast_peer_joined_snapshot(
        &mut self,
        entry: PresenceEntryRef<'_>,
        exclude_session: Option<SessionId>,
        now_ms: u64,
    ) {
        self.broadcast_reliable_presence_entry(
            PresenceOp::BatchSnapshot,
            entry,
            exclude_session,
            now_ms,
        );
    }

    fn broadcast_reliable_presence_entry(
        &mut self,
        op: PresenceOp,
        entry: PresenceEntryRef<'_>,
        exclude_session: Option<SessionId>,
        now_ms: u64,
    ) {
        if !self.peers.keys().any(|&sid| Some(sid) != exclude_session) {
            return;
        }
        let mut stack_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let Ok(written) = encode_single_presence_into(
            self.config.room_id,
            op,
            now_ms as u32,
            entry,
            &mut stack_buf,
        ) else {
            return;
        };
        let payload = Bytes::copy_from_slice(&stack_buf[..written]);
        for (&sid, session) in &mut self.peers {
            if Some(sid) != exclude_session {
                session.push_reliable_presence(payload.clone());
            }
        }
    }
}
