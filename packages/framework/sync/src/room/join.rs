//! Admission of a joining peer: authorization, one session per peer id, and catch-up.

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{OpId, PeerId};

use super::{OutboundChannel, PeerPrincipal, PeerSession, Room, RoomPolicy, is_reserved_server_peer};
use crate::error::SyncError;
use crate::handles::SessionId;
use crate::people::Connection;
use crate::presence::PresenceTickScratch;
use crate::wire::{PeerRole, SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    /// Handles a [`SyncBody::JoinRoom`].
    pub(crate) fn handle_join(
        &mut self,
        from: Connection,
        join: SyncBody,
        now_ms: u64,
    ) -> Result<(), SyncError> {
        let SyncBody::JoinRoom {
            peer_id,
            role: requested,
            version_vector: mut client_vv,
            last_seq,
        } = join
        else {
            return Ok(());
        };
        let session_id = from.session_id;
        let (role, replaced) = match self.admit(&from, peer_id, requested) {
            Ok(admitted) => admitted,
            Err((reason, detail)) => {
                // Whoever is refused is out, also when it took part until now.
                let _ = self.on_peer_disconnected(session_id, now_ms);
                self.enqueue_unjoined_reject(
                    session_id,
                    IdSpan::new(OpId::new(peer_id, 0), 1),
                    reason,
                    detail,
                )?;
                return Err(match reason {
                    SyncRejectReason::RoomFull => SyncError::RoomFull {
                        max_peers: self.config.max_peers,
                    },
                    _ => SyncError::Unauthorized(reason),
                });
            }
        };
        if let Some(old) = replaced {
            let detail = "another connection uses this peer id now";
            self.remove(old, SyncRejectReason::PeerIdTaken, detail, now_ms);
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

        self.bind_peer(peer_id, &from.person, from.as_of_ms, now_ms);
        // The room may know a later description than the connection.
        let person = self.people.get(from.person.id()).cloned();
        let principal = PeerPrincipal {
            session_id: Some(session_id),
            peer_id,
            role,
            requested,
            person: person.unwrap_or(from.person),
        };
        let cap = self.config.per_peer_outbox_cap;
        let mut session = PeerSession::new(principal, cap);

        let ack = SyncFrame::new(
            self.config.room_id,
            SyncBody::JoinAck {
                assigned_peer_id: peer_id,
                role,
                authority_mode: self.config.authority_mode,
                presence_hz: self.config.presence_hz,
                max_presence_bytes: self.config.max_presence_bytes,
                room_epoch: self.room_epoch,
                version_vector: self.doc.version_vector().clone(),
            },
        );
        // Refusals go first: the acknowledgement would tell the author that everything the room
        // has seen was accepted.
        for frame in self.repeated_refusals(peer_id)? {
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

    /// Decides about a join: the role it gets, and the session it takes the place of.
    fn admit(
        &self,
        from: &Connection,
        peer_id: PeerId,
        requested: PeerRole,
    ) -> Result<(PeerRole, Option<SessionId>), (SyncRejectReason, &'static str)> {
        if peer_id == self.config.server_peer_id
            || peer_id == PeerId::SEED
            || is_reserved_server_peer(peer_id)
        {
            return Err((
                SyncRejectReason::Unauthorized,
                "reserved peer_id rejected",
            ));
        }
        let role = self
            .policy
            .authorize(self.config.room_id, &from.person, peer_id, requested)
            .map_err(|reason| (reason, "join rejected by room policy"))?;
        if !self.people.may_use(peer_id, from.person.id()) {
            return Err((
                SyncRejectReason::PeerIdTaken,
                "peer_id belongs to another person",
            ));
        }
        let owner = self.peer_id_to_session.get(&peer_id).copied();
        let replaced = owner.filter(|&sid| sid != from.session_id);
        // A connection that broke off can linger here for a while; its person gets back in at once.
        // Nobody can tell whether two anonymous connections are the same person.
        if replaced.is_some() && from.person.is_anonymous() {
            return Err((
                SyncRejectReason::PeerIdTaken,
                "peer_id already bound to another session",
            ));
        }
        let joined = self.peers.contains_key(&from.session_id) || replaced.is_some();
        if !joined && self.peers.len() >= self.config.max_peers {
            return Err((SyncRejectReason::RoomFull, "room capacity reached"));
        }
        Ok((role, replaced))
    }
}
