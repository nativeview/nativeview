//! Admission of a joining peer: authorization, one session per peer id, and catch-up.

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, OpId, PeerId, VersionVector};

use super::{
    OutboundChannel, PeerPrincipal, PeerSession, Room, RoomPolicy, is_reserved_server_peer,
};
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
            room_epoch,
            accept_less,
        } = join
        else {
            return Ok(());
        };
        let session_id = from.session_id;
        let (role, replaced) = match self.admit(&from, peer_id, requested, last_seq) {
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
        // Prepare & validate the initial catch-up snapshot BEFORE mutating any existing session,
        // `peer_id_to_session`, presence, or people binding so an oversized snapshot fails cleanly.
        let behind: Vec<(PeerId, u64)> = client_vv
            .iter()
            .filter(|&(peer, _)| peer != peer_id)
            .filter_map(|(peer, seq)| {
                let known = self.doc.version_vector().get(peer);
                (known < seq).then_some((peer, known))
            })
            .collect();
        let behind_compaction = !client_vv.is_empty()
            && !client_vv.dominates(self.doc.compacted_through());
        let refusal_overflowed = self.refusals.has_overflowed(peer_id);
        let is_from_before = room_epoch != 0 && room_epoch != self.room_epoch;
        let takes_over = if behind_compaction || refusal_overflowed {
            true
        } else if behind.is_empty() {
            is_from_before && !self.has_siblings
        } else {
            accept_less || !self.has_siblings
        };
        let orig_dominates_doc = client_vv.dominates(self.doc.version_vector());
        if takes_over {
            client_vv = VersionVector::new();
        }
        let mut catchup = self.doc.delta_since(&client_vv);
        if takes_over {
            // Propagate every above-gap observed range for `peer_id` as `Skipped` on any takeover
            // (including post-restart restores) so refused above-gap ops never survive takeover.
            for (start, end) in self.doc.ahead_of_gaps_for(peer_id) {
                let mut at = start;
                while at < end {
                    let len = u32::try_from(end - at).unwrap_or(u32::MAX);
                    catchup.records.push(CrdtRecord::Skipped {
                        ids: IdSpan::new(OpId::new(peer_id, at), len),
                    });
                    at += u64::from(len);
                }
            }
        }
        let catchup_frames = if takes_over
            || !catchup.records.is_empty()
            || !client_vv.dominates(self.doc.version_vector())
        {
            match self.encode_catchup_frames(catchup, client_vv.clone()) {
                Ok(frames) => Some(frames),
                Err(err @ SyncError::SnapshotTooLarge { .. }) => {
                    self.enqueue_unjoined_reject(
                        session_id,
                        IdSpan::new(OpId::new(peer_id, 0), 1),
                        SyncRejectReason::RateLimited,
                        "room snapshot exceeds max_snapshot_bytes",
                    )?;
                    return Err(err);
                }
                Err(err) => return Err(err),
            }
        } else {
            None
        };

        if !takes_over && !behind.is_empty() {
            self.wants_siblings = true;
        }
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

        self.peer_frontiers.insert(peer_id, client_vv);
        let ack = SyncFrame::new(
            self.config.room_id,
            SyncBody::JoinAck {
                role,
                authority_mode: self.config.authority_mode,
                presence_hz: self.config.presence_hz,
                max_presence_bytes: self.config.max_presence_bytes,
                room_epoch: self.room_epoch,
                seen: self.doc.version_vector().get(peer_id),
                acked: self.safe_seq(peer_id),
                behind,
                takes_over,
            },
        );
        // Refusals go first: the acknowledgement would tell the author that everything the room
        // has seen was accepted. When `takes_over` is forced by refusal-history overflow, bind
        // confirmation to the replacement snapshot's `(overflow_gen, peer_seq, vv)` watermark so
        // pre-adoption traffic cannot clear it and newer refusals `> watermark` are never wiped.
        if takes_over && refusal_overflowed {
            let (peer_overflow_gen, global_overflow_gen) = self.refusals.overflow_gens(peer_id);
            let refusal_gen = self.refusals.current_refusal_gen();
            let watermark_seq = self.doc.last_known_seq(peer_id);
            session.awaiting_takeover = Some(super::config::TakeoverMarker {
                peer_overflow_gen,
                global_overflow_gen,
                refusal_gen,
                watermark_seq,
                orig_dominated_doc: orig_dominates_doc,
                snapshot_vv: self.doc.version_vector().clone(),
            });
            session.takeover_snapshot_pending = catchup_frames.is_some();
        } else {
            for frame in self.repeated_refusals(peer_id)? {
                session.push_reliable_control(OutboundChannel::ReliableSync, frame);
            }
        }
        session.push_reliable_control(OutboundChannel::ReliableSync, ack.encode_bytes()?);

        if let Some((frames, is_chunked)) = catchup_frames {
            if is_chunked {
                session.replace_snapshot_chunks(frames);
            } else {
                for bytes in frames {
                    session.push_reliable_delta(bytes, cap);
                }
            }
        }

        if self.presence.active_count() > 0 {
            let mut snap_scratch = PresenceTickScratch::with_capacity(self.presence.active_count());
            let count = self.presence.encode_snapshot_frames_into(
                self.config.room_id,
                now_ms as u32,
                &mut snap_scratch,
            )?;
            let mut pres_frames = Vec::with_capacity(count);
            for i in 0..count {
                if let Some(slice) = snap_scratch.frame_slice(i) {
                    pres_frames.push(Bytes::copy_from_slice(slice));
                }
            }
            // Deliver initial presence snapshots reliably and paced without touching `control_outbox`.
            session.replace_presence_snapshots(pres_frames);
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
        last_seq: u64,
    ) -> Result<(PeerRole, Option<SessionId>), (SyncRejectReason, &'static str)> {
        if peer_id == self.config.server_peer_id
            || peer_id == PeerId::SEED
            || is_reserved_server_peer(peer_id)
        {
            return Err((SyncRejectReason::Unauthorized, "reserved peer_id rejected"));
        }
        if self.retired_peers.contains(&peer_id) {
            return Err((
                SyncRejectReason::Unauthorized,
                "peer has been permanently retired",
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
        if self.doc.last_known_seq(peer_id) > last_seq {
            return Err((
                SyncRejectReason::PeerIdTaken,
                "peer_id was used by another local state",
            ));
        }
        let owner = self.peer_id_to_session.get(&peer_id).copied();
        let replaced = owner.filter(|&sid| sid != from.session_id);
        // A connection that broke off can linger here for a while; its person gets back in at once.
        // Nobody can tell whether two anonymous connections are the same person.
        if replaced.is_some() && from.person.is_anonymous() {
            return Err((
                SyncRejectReason::PeerIdBusy,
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
