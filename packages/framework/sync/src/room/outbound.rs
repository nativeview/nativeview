//! What a [`Room`] has to send: queued packets, plus what each peer has not been told yet.

use std::collections::VecDeque;

use nativeview_crdt::PeerId;

use super::{OutboundChannel, OutboundPacket, Room, RoomPolicy};
use crate::handles::SessionId;
use crate::wire::{SyncBody, SyncFrame};

impl<P: RoomPolicy> Room<P> {
    /// Returns `true` if any unjoined rejection or peer outbox has queued outbound work (0 allocs).
    #[inline]
    pub fn has_pending_outbound(&self) -> bool {
        !self.unjoined_outbox.is_empty()
            || self.peers.values().any(|s| {
                s.role_changed
                    || s.people_sent != self.people.revision()
                    || !s.control_outbox.is_empty()
                    || !s.snapshot_outbox.is_empty()
                    || !s.delta_outbox.is_empty()
                    || !s.presence_snapshot_outbox.is_empty()
                    || !s.presence_outbox.is_empty()
                    || s.latest_ack_seq.is_some()
                    || s.needs_digest
            })
    }

    /// Drains all queued outbound packets for `session_id`, appending a catch-up `SyncDigest`
    /// if the peer previously shed deltas under backpressure.
    pub fn drain_peer_outbound(
        &mut self,
        session_id: SessionId,
        out: &mut Vec<OutboundPacket>,
    ) -> usize {
        let before = out.len();

        let mut kept = VecDeque::with_capacity(self.unjoined_outbox.len());
        while let Some((sid, pkt)) = self.unjoined_outbox.pop_front() {
            if sid == session_id {
                out.push(pkt);
            } else {
                kept.push_back((sid, pkt));
            }
        }
        self.unjoined_outbox = kept;

        let room_id = self.config.room_id;
        let people_revision = self.people.revision();
        let reliable = |payload| OutboundPacket {
            channel: OutboundChannel::ReliableSync,
            payload,
        };
        let mut emit_ack: Option<(PeerId, u64)> = None;
        let mut emit_digest = false;
        if let Some(session) = self.peers.get_mut(&session_id) {
            while let Some(pkt) = session.control_outbox.pop_front() {
                out.push(pkt);
            }
            if core::mem::take(&mut session.role_changed) {
                let role = session.principal.role;
                let changed = SyncFrame::new(room_id, SyncBody::AccessChanged { role });
                out.extend(changed.encode_bytes().ok().map(reliable));
            }
            // Authors before what they wrote.
            let since = core::mem::replace(&mut session.people_sent, people_revision);
            if since != people_revision {
                out.extend(self.people_frame(since).ok().map(reliable));
            }
        }
        if let Some(session) = self.peers.get_mut(&session_id) {
            if let Some(acked_seq) = session.latest_ack_seq.take() {
                emit_ack = Some((session.principal.peer_id, acked_seq));
            }
            // Pace chunked snapshot delivery so huge multi-chunk catch-up streams don't saturate
            // one transport burst; `has_pending_outbound()` stays true until every chunk drains.
            const MAX_SNAPSHOT_CHUNKS_PER_DRAIN: usize = 32;
            let mut drained_chunks = 0usize;
            while drained_chunks < MAX_SNAPSHOT_CHUNKS_PER_DRAIN
                && let Some(chunk) = session.snapshot_outbox.pop_front()
            {
                out.push(OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload: chunk,
                });
                drained_chunks += 1;
            }
            // Never let live deltas overtake a pending chunked replacement snapshot: drain
            // `delta_outbox` ONLY once `snapshot_outbox` is empty, and clear
            // `takeover_snapshot_pending` only once the replacement (chunked OR single-frame) has
            // actually drained to the transport.
            if session.snapshot_outbox.is_empty() {
                while let Some(payload) = session.delta_outbox.pop_front() {
                    out.push(OutboundPacket {
                        channel: OutboundChannel::ReliableSync,
                        payload,
                    });
                }
                session.takeover_snapshot_pending = false;
            }
            let mut drained_pres = 0usize;
            while drained_pres < MAX_SNAPSHOT_CHUNKS_PER_DRAIN
                && let Some(payload) = session.presence_snapshot_outbox.pop_front()
            {
                out.push(OutboundPacket {
                    channel: OutboundChannel::ReliablePresence,
                    payload,
                });
                drained_pres += 1;
            }
            while let Some(dgram) = session.presence_outbox.pop_front() {
                out.push(OutboundPacket {
                    channel: OutboundChannel::PresenceDatagram,
                    payload: dgram,
                });
            }
            if session.needs_digest {
                session.needs_digest = false;
                emit_digest = true;
            }
        }

        if let Some((peer_id, acked_seq)) = emit_ack {
            let ack = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncAck { peer_id, acked_seq },
            );
            if let Ok(payload) = ack.encode_bytes() {
                out.push(OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload,
                });
            }
        }

        if emit_digest {
            let digest = SyncFrame::new(
                self.config.room_id,
                SyncBody::SyncDigest {
                    sender: self.doc.local_peer(),
                    room_epoch: self.room_epoch,
                    version_vector: self.doc.version_vector().clone(),
                    people: people_revision,
                },
            );
            if let Ok(payload) = digest.encode_bytes() {
                out.push(OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload,
                });
            }
        }

        out.len() - before
    }

    /// Drains outbound packets for all sessions (including unjoined rejections).
    /// Performs **0 heap allocations** when no outbound packets are pending.
    pub fn drain_all_outbound(&mut self, out: &mut Vec<(SessionId, OutboundPacket)>) -> usize {
        if !self.has_pending_outbound() {
            return 0;
        }
        let before = out.len();
        while let Some(item) = self.unjoined_outbox.pop_front() {
            out.push(item);
        }
        // In a fixed order: the map's order is random, and a replayed run must stay the same.
        let mut session_ids: Vec<SessionId> = self.peers.keys().copied().collect();
        session_ids.sort_unstable();
        let mut tmp = Vec::new();
        for sid in session_ids {
            tmp.clear();
            let _ = self.drain_peer_outbound(sid, &mut tmp);
            for pkt in tmp.drain(..) {
                out.push((sid, pkt));
            }
        }
        out.len() - before
    }
}
