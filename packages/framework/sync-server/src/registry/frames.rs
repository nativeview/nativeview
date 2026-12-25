//! Frames of transport sessions on their way into their room.

use bytes::Bytes;
use nativeview_crdt::MAX_WIRE_BYTES;
use nativeview_sync::{
    OutboundChannel, OutboundPacket, PresenceFrameView, PresenceOp, RoomId, RoomPolicy, SessionId,
    SyncBody, SyncError, SyncFrame, SyncRejectReason,
};

use super::RoomRegistry;
use super::encode::{notify_ui_presence_if_interested, notify_ui_sync};
use crate::SyncServerError;
use crate::broker::RoomBrokerKind;

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    /// Processes an incoming `StateSync` `SyncFrame` payload from `session_id`, draining outbound
    /// packets, waking subscribed `UiHostSession`s and publishing accepted deltas/leaves to any
    /// attached [`RoomBroker`], and cleanly evicting prior room membership on room switch.
    pub fn handle_sync_frame_bytes(
        &self,
        session_id: SessionId,
        payload: &[u8],
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<RoomId, SyncServerError> {
        // Whoever cannot join has to hear it, or it waits for an answer for good.
        let refuse = |reason, outbound: &mut Vec<_>| {
            outbound.extend(SyncFrame::refuse_join(payload, reason).map(|refusal| {
                let packet = OutboundPacket {
                    channel: OutboundChannel::ReliableSync,
                    payload: Bytes::from(refusal),
                };
                (session_id, packet)
            }));
        };
        let frame = match SyncFrame::decode(payload, MAX_WIRE_BYTES) {
            Ok(frame) => frame,
            Err(error) => {
                if let SyncError::UnsupportedVersion(_) = error {
                    refuse(SyncRejectReason::UnsupportedVersion, outbound);
                }
                return Err(error.into());
            }
        };
        let room_id = frame.room_id;
        let is_join = matches!(frame.body, SyncBody::JoinRoom { .. });
        let has_broker = self.has_broker();

        let (deltas, people, left, wants_siblings) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let from = guard.connections.get(&session_id).cloned();
            let Some(entry) = guard.rooms.get_mut(&room_id) else {
                refuse(SyncRejectReason::RoomNotFound, outbound);
                return Err(SyncServerError::RoomNotFound(room_id));
            };
            entry.room.set_has_siblings(has_broker);
            let before = entry.room.peer_for_session(session_id);
            let from = from.unwrap_or_else(|| session_id.into());
            let mut deltas = Vec::new();
            let handled = if !has_broker && entry.ui_subs.is_empty() {
                entry.room.handle_sync_frame(from, frame, now_ms)
            } else {
                entry
                    .room
                    .handle_sync_frame_with_applied(from, frame, now_ms, &mut deltas)
            };
            let _ = entry.room.drain_all_outbound(outbound);
            // People first: the frames after that name them as authors.
            let people = entry.announce_people(room_id, has_broker);
            for bytes in &deltas {
                notify_ui_sync(&mut entry.ui_subs, bytes.clone(), None);
            }
            // The session left, came back as another peer, or was refused.
            let after = entry.room.peer_for_session(session_id);
            let mut left = Vec::new();
            if let Some(peer) = before.filter(|_| after != before) {
                entry.notify_ui_left(room_id, peer, now_ms);
                left.push((room_id, peer));
            }
            let _ = entry.room.take_presence_ui_dirty();
            let wants_siblings = entry.room.take_wants_siblings();

            if after.is_none() {
                if guard.session_to_room.get(&session_id) == Some(&room_id) {
                    guard.session_to_room.remove(&session_id);
                }
            } else if is_join
                && let Some(old_room) = guard.session_to_room.insert(session_id, room_id)
                && old_room != room_id
                && let Some(old) = guard.rooms.get_mut(&old_room)
                && let Some(peer) = old.room.on_peer_disconnected(session_id, now_ms)
            {
                let _ = old.room.drain_all_outbound(outbound);
                let _ = old.room.take_presence_ui_dirty();
                old.notify_ui_left(old_room, peer, now_ms);
                left.push((old_room, peer));
            }
            if let Err(error) = handled {
                drop(guard);
                for (room_id, peer) in left {
                    self.publish_broker_peer_left(room_id, peer, now_ms);
                }
                return Err(error.into());
            }
            (deltas, people, left, wants_siblings)
        };

        if has_broker {
            if wants_siblings {
                self.publish_broker_packet(RoomBrokerKind::ResyncRequest, room_id, &[]);
            }
            for bytes in people.into_iter().chain(deltas) {
                self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
            }
            for (room_id, peer) in left {
                self.publish_broker_peer_left(room_id, peer, now_ms);
            }
        }
        Ok(room_id)
    }

    /// Processes an incoming `PresenceFrame` payload from `session_id`.
    /// Pure 20–30 Hz cursor moves (`meta_dirty == false`) NEVER wake `PresenceSubscription::MetaOnly`.
    pub fn handle_presence_bytes(
        &self,
        session_id: SessionId,
        payload: &[u8],
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<RoomId, SyncServerError> {
        let has_broker = self.has_broker();
        let (room_id, accepted) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let room_id = match guard.session_to_room.get(&session_id).copied() {
                Some(rid) => rid,
                None => PresenceFrameView::decode(payload)?.header.room_id,
            };
            let entry = guard
                .rooms
                .get_mut(&room_id)
                .ok_or(SyncServerError::RoomNotFound(room_id))?;

            let accepted = entry
                .room
                .handle_presence_bytes(session_id, payload, now_ms)?;
            let _ = entry.room.drain_all_outbound(outbound);
            // Always consume `ui_meta_dirty` / `ui_cursor_dirty` even when `ui_subs` is empty so
            // earlier joins/meta edits never leak stale `meta_dirty` into future `MetaOnly` sessions.
            let (meta_dirty, cursor_dirty) = entry.room.take_presence_ui_dirty();
            if accepted > 0 {
                notify_ui_presence_if_interested(
                    &mut entry.ui_subs,
                    payload,
                    meta_dirty,
                    cursor_dirty,
                );
            }
            (room_id, accepted)
        };
        if has_broker && accepted > 0 {
            let is_leave = PresenceFrameView::decode(payload).is_ok_and(|view| {
                view.header.op == PresenceOp::PeerLeft
                    || view.entries().any(|entry| entry.header.is_leaving())
            });
            let kind = if is_leave {
                RoomBrokerKind::PresenceLeave
            } else {
                RoomBrokerKind::PresenceUpdate
            };
            self.publish_broker_packet(kind, room_id, payload);
        }
        Ok(room_id)
    }

    /// Evicts `session_id` immediately on abrupt or clean disconnect, freeing its `PresenceTable`
    /// slot in O(1), queueing reliable `PeerLeft` to all remaining peers, propagating `PresenceLeave`
    /// to any attached [`RoomBroker`], and notifying UI sessions.
    pub fn on_peer_disconnected(
        &self,
        session_id: SessionId,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Option<RoomId> {
        let has_broker = self.has_broker();
        let (room_id, evicted_peer) = {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.connections.remove(&session_id);
            let room_id = guard.session_to_room.remove(&session_id)?;
            let entry = guard.rooms.get_mut(&room_id)?;
            let evicted = entry.room.on_peer_disconnected(session_id, now_ms);
            if let Some(peer_id) = evicted {
                let _ = entry.room.drain_all_outbound(outbound);
                let _ = entry.room.take_presence_ui_dirty();
                entry.notify_ui_left(room_id, peer_id, now_ms);
            }
            (room_id, evicted)
        };
        if has_broker && let Some(peer_id) = evicted_peer {
            self.publish_broker_peer_left(room_id, peer_id, now_ms);
        }
        Some(room_id)
    }
}
