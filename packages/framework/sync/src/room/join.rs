//! Admission of a joining peer: authorization, one session per peer id, and catch-up.

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{OpId, PeerId};

use super::{OutboundChannel, PeerPrincipal, PeerSession, Room, RoomPolicy, is_reserved_server_peer};
use crate::error::SyncError;
use crate::handles::SessionId;
use crate::presence::PresenceTickScratch;
use crate::wire::{SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    /// Handles a [`SyncBody::JoinRoom`].
    pub(crate) fn handle_join(
        &mut self,
        session_id: SessionId,
        join: SyncBody,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        let SyncBody::JoinRoom {
            peer_id,
            role,
            token,
            version_vector: mut client_vv,
            last_seq,
        } = join
        else {
            return Ok(());
        };
        if peer_id == self.config.server_peer_id
            || peer_id == PeerId::SEED
            || is_reserved_server_peer(peer_id)
        {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(peer_id, 0), 1),
                SyncRejectReason::Unauthorized,
                "reserved peer_id rejected",
            )?;
            return Err(SyncError::Unauthorized(SyncRejectReason::Unauthorized));
        }

        if !self.peers.contains_key(&session_id) && self.peers.len() >= self.config.max_peers {
            self.enqueue_unjoined_reject(
                session_id,
                IdSpan::new(OpId::new(peer_id, 0), 1),
                SyncRejectReason::RoomFull,
                "room capacity reached",
            )?;
            return Err(SyncError::RoomFull {
                max_peers: self.config.max_peers,
            });
        }

        if let Some(&owner) = self.peer_id_to_session.get(&peer_id)
            && owner != session_id
        {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(peer_id, 0), 1),
                SyncRejectReason::Unauthorized,
                "peer_id already bound to another session",
            )?;
            return Err(SyncError::Unauthorized(SyncRejectReason::Unauthorized));
        }

        if let Err(reason) =
            self.policy
                .authorize_join(self.config.room_id, peer_id, role, &token)
        {
            self.enqueue_reject_to_session(
                session_id,
                IdSpan::new(OpId::new(peer_id, 0), 1),
                reason,
                "join rejected by room policy",
            )?;
            return Err(SyncError::Unauthorized(reason));
        }

        // If this session is re-joining under a different `peer_id`, cleanly evict the old
        // `peer_id_to_session` and presence binding so zero stale mappings leak.
        if let Some(old_session) = self.peers.remove(&session_id) {
            let old_peer = old_session.principal.peer_id;
            if old_peer != peer_id {
                if self.peer_id_to_session.get(&old_peer) == Some(&session_id) {
                    self.peer_id_to_session.remove(&old_peer);
                }
                let evicted_presence = self.presence.remove_by_session(session_id).is_some()
                    || self.presence.remove_peer_at(old_peer, now_ms);
                if evicted_presence {
                    self.broadcast_peer_left(old_peer, Some(session_id), now_ms);
                }
            }
        }

        // A connection that was here before kept its state; a new one may not have.
        if self.peer_id_to_session.get(&peer_id) != Some(&session_id)
            && self.doc.last_known_seq(peer_id) > last_seq
        {
            self.abandon_lost_operations(peer_id, now_ms)?;
            client_vv.forget(peer_id);
        }

        // Clear any stale post-`PeerLeft` tombstone for this authenticated peer so a quick reload
        // with a fresh `SyncClient` (`seq = 1`) propagates immediately without a 15s stall.
        self.presence.clear_recently_left(peer_id);

        let principal = PeerPrincipal {
            session_id,
            peer_id,
            role,
            token,
        };
        let cap = self.config.per_peer_outbox_cap;
        let mut session = PeerSession::new(principal, cap);

        let ack = SyncFrame::new(
            self.config.room_id,
            SyncBody::JoinAck {
                assigned_peer_id: peer_id,
                authority_mode: self.config.authority_mode,
                presence_hz: self.config.presence_hz,
                max_presence_bytes: self.config.max_presence_bytes,
                room_epoch: self.room_epoch,
                version_vector: self.doc.version_vector().clone(),
            },
        );
        // Refusals go first: the acknowledgement would tell the author that everything the room
        // has seen was accepted.
        for frame in self.repeated_refusals(peer_id, client_vv.get(peer_id))? {
            session.push_reliable_control(OutboundChannel::ReliableSync, frame);
        }
        session.push_reliable_control(OutboundChannel::ReliableSync, ack.encode_bytes()?);

        let catchup = self.doc.delta_since(&client_vv);
        if !catchup.records.is_empty() || !client_vv.dominates(self.doc.version_vector()) {
            let delta_frame = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDelta {
                    room_epoch: self.room_epoch,
                    delta: catchup,
                },
            )
            .as_catch_up(client_vv.clone());
            session.push_reliable_delta(delta_frame.encode_bytes()?, cap);
        }

        if self.presence.active_count() > 0 {
            let mut snap_scratch = PresenceTickScratch::with_capacity(self.presence.active_count());
            let count = self.presence.encode_snapshot_frames_into(
                self.config.room_id,
                now_ms as u32,
                &mut snap_scratch,
            )?;
            for i in 0..count {
                if let Some(slice) = snap_scratch.frame_slice(i) {
                    session.push_reliable_control(
                        OutboundChannel::ReliablePresence,
                        Bytes::copy_from_slice(slice),
                    );
                }
            }
        }

        self.peer_id_to_session.insert(peer_id, session_id);
        self.peers.insert(session_id, session);
        Ok(())
    }
}
