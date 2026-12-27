//! Frames of transport sessions on their way into their room (per-room locking).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use nativeview_crdt::MAX_WIRE_BYTES;
use nativeview_sync::{
    OutboundChannel, OutboundPacket, PresenceFrameView, PresenceOp, RoomId, RoomPolicy, SessionId,
    SyncBody, SyncError, SyncFrame, SyncRejectReason,
};

use super::encode::{notify_ui_presence_if_interested, notify_ui_sync};
use super::{MAX_DISCONNECT_EPOCHS, RegistryShared, RoomRegistry};
use crate::SyncServerError;
use crate::broker::RoomBrokerKind;

struct InFlightJoinGuard<'a, P: RoomPolicy + Send + 'static> {
    shared: &'a RegistryShared<P>,
    session_id: SessionId,
}

impl<P: RoomPolicy + Send + 'static> Drop for InFlightJoinGuard<'_, P> {
    fn drop(&mut self) {
        let mut ev = self
            .shared
            .session_events
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(cnt) = ev.in_flight_joins.get_mut(&self.session_id) {
            *cnt = cnt.saturating_sub(1);
            if *cnt == 0 {
                ev.in_flight_joins.remove(&self.session_id);
            }
        }
    }
}

impl<P: RoomPolicy + Send + 'static> RegistryShared<P> {
    #[inline]
    pub(crate) fn current_room_gen(&self, room_id: RoomId) -> Option<u64> {
        self.room_gens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&room_id)
            .copied()
    }

    #[inline]
    pub(crate) fn is_current_room_gen(&self, room_id: RoomId, room_gen: u64) -> bool {
        self.current_room_gen(room_id) == Some(room_gen)
    }

    fn enter_in_flight_join(&self, session_id: SessionId) -> (InFlightJoinGuard<'_, P>, u64) {
        let mut ev = self
            .session_events
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *ev.in_flight_joins.entry(session_id).or_insert(0) += 1;
        let epoch = ev
            .disconnect_epochs
            .get(&session_id)
            .copied()
            .unwrap_or(0);
        (
            InFlightJoinGuard {
                shared: self,
                session_id,
            },
            epoch,
        )
    }

    #[inline]
    pub(crate) fn disconnect_epoch(&self, session_id: SessionId) -> u64 {
        self.session_events
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .disconnect_epochs
            .get(&session_id)
            .copied()
            .unwrap_or(0)
    }

    #[inline]
    pub(crate) fn join_epoch(&self, session_id: SessionId) -> u64 {
        self.session_events
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .join_epochs
            .get(&session_id)
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn note_join_commit_locked(&self, session_id: SessionId) -> u64 {
        let next = self
            .next_session_event_epoch
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        let mut ev = self
            .session_events
            .write()
            .unwrap_or_else(|e| e.into_inner());
        ev.join_epochs.insert(session_id, next);
        next
    }

    pub(crate) fn bump_disconnect_epoch_locked(
        &self,
        session_id: SessionId,
        active_routes: &HashMap<SessionId, RoomId>,
    ) -> u64 {
        let next = self
            .next_session_event_epoch
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        let mut ev = self
            .session_events
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if ev.disconnect_epochs.insert(session_id, next).is_none() {
            ev.order.push_back(session_id);
        }
        // Bounded scan over `order`: skip active routes and in-flight joins without stopping at
        // the first active entry, reclaiming inactive stale entries cleanly.
        let mut remaining = ev.order.len();
        while ev.disconnect_epochs.len() > MAX_DISCONNECT_EPOCHS && remaining > 0 {
            remaining -= 1;
            let Some(oldest) = ev.order.pop_front() else {
                break;
            };
            if oldest == session_id
                || active_routes.contains_key(&oldest)
                || ev.in_flight_joins.contains_key(&oldest)
            {
                ev.order.push_back(oldest);
            } else {
                ev.disconnect_epochs.remove(&oldest);
                ev.join_epochs.remove(&oldest);
            }
        }
        next
    }
}

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    /// Processes an incoming `StateSync` `SyncFrame` payload from `session_id`, locking only the
    /// target room so work in one room never contends with unrelated rooms.
    pub fn handle_sync_frame_bytes(
        &self,
        session_id: SessionId,
        payload: &[u8],
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<RoomId, SyncServerError> {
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

        let (_in_flight_guard, disconnect_before) = self.shared.enter_in_flight_join(session_id);
        let from = self
            .shared
            .connections
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .cloned()
            .unwrap_or_else(|| session_id.into());

        let Some(room) = self.shared.get_room(room_id) else {
            refuse(SyncRejectReason::RoomNotFound, outbound);
            return Err(SyncServerError::RoomNotFound(room_id));
        };

        let (deltas, people, mut left, wants_siblings, old_room, handled) = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            entry.room.set_has_siblings(has_broker);
            let before = entry.room.peer_for_session(session_id);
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
            // Check disconnect epoch, verify room generation, and commit session routing inside
            // ONE `session_to_room.write()` boundary so neither a racing disconnect nor room
            // replacement can publish a ghost or stale route.
            let mut after = entry.room.peer_for_session(session_id);
            let mut left = Vec::new();
            let old_room = {
                let mut s2r = self
                    .shared
                    .session_to_room
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if after.is_some() && self.shared.disconnect_epoch(session_id) != disconnect_before
                {
                    if let Some(peer) = entry.room.on_peer_disconnected(session_id, now_ms) {
                        let _ = entry.room.drain_all_outbound(outbound);
                        entry.notify_ui_left(room_id, peer, now_ms);
                        left.push((room_id, peer));
                    }
                    after = None;
                }
                if self.shared.is_current_room_gen(room_id, entry.room_gen) {
                    if after.is_none() {
                        entry.member_epochs.remove(&session_id);
                        if s2r.get(&session_id) == Some(&room_id) {
                            s2r.remove(&session_id);
                        }
                        None
                    } else if is_join {
                        let migration_epoch = self.shared.note_join_commit_locked(session_id);
                        let entry_ref = &mut *entry;
                        entry_ref.member_epochs.insert(session_id, migration_epoch);
                        if entry_ref.member_epochs.len()
                            > entry_ref.room.peer_count().saturating_add(16)
                        {
                            let room_ref = &entry_ref.room;
                            entry_ref
                                .member_epochs
                                .retain(|&sid, _| room_ref.is_peer_joined(sid));
                        }
                        s2r.insert(session_id, room_id)
                            .filter(|&old| old != room_id)
                            .and_then(|old| {
                                self.shared
                                    .current_room_gen(old)
                                    .map(|old_gen| (old, old_gen, migration_epoch))
                            })
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(peer) = before.filter(|_| after != before) {
                entry.notify_ui_left(room_id, peer, now_ms);
                left.push((room_id, peer));
            }
            let _ = entry.room.take_presence_ui_dirty();
            let wants_siblings = entry.room.take_wants_siblings();
            (deltas, people, left, wants_siblings, old_room, handled)
        };

        if let Some((old_room_id, expected_old_gen, migration_epoch)) = old_room
            && let Some(old_arc) = self.shared.get_room(old_room_id)
        {
            let mut old = old_arc.lock().unwrap_or_else(|e| e.into_inner());
            // Guard deferred migration cleanup with `(room_gen, current_route, per-room
            // member_epoch < migration_epoch)` so rapid `A -> B -> A` protects the newer
            // membership in A while `A -> B -> C` still cleanly removes the stale A membership.
            let should_evict = {
                let s2r = self
                    .shared
                    .session_to_room
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                old.room_gen == expected_old_gen
                    && s2r.get(&session_id) != Some(&old_room_id)
                    && old.member_epochs.get(&session_id).copied().unwrap_or(0) < migration_epoch
            };
            if should_evict {
                old.member_epochs.remove(&session_id);
                if let Some(peer) = old.room.on_peer_disconnected(session_id, now_ms) {
                    let _ = old.room.drain_all_outbound(outbound);
                    let _ = old.room.take_presence_ui_dirty();
                    old.notify_ui_left(old_room_id, peer, now_ms);
                    left.push((old_room_id, peer));
                }
            }
        }

        // Publish any already-emitted people/deltas (e.g. unblocked `keep_place` placeholders
        // committed before returning `SnapshotTooLarge`) and leave events to sibling servers
        // BEFORE propagating `handled`'s error so sibling nodes never strand waiting ops.
        if has_broker {
            if wants_siblings {
                self.publish_broker_packet(RoomBrokerKind::ResyncRequest, room_id, &[]);
            }
            for bytes in people.into_iter().chain(deltas) {
                self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
            }
            for (rid, peer) in left {
                self.publish_broker_peer_left(rid, peer, now_ms);
            }
        }

        if let Err(error) = handled {
            return Err(error.into());
        }
        Ok(room_id)
    }

    /// Processes an incoming `PresenceFrame` payload from `session_id` under that room's lock.
    /// Pure 20–30 Hz cursor moves (`meta_dirty == false`) NEVER wake `PresenceSubscription::MetaOnly`.
    pub fn handle_presence_bytes(
        &self,
        session_id: SessionId,
        payload: &[u8],
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<RoomId, SyncServerError> {
        let has_broker = self.has_broker();
        let room_id = match self
            .shared
            .session_to_room
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .copied()
        {
            Some(rid) => rid,
            None => PresenceFrameView::decode(payload)?.header.room_id,
        };
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;

        let accepted = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            let accepted = entry
                .room
                .handle_presence_bytes(session_id, payload, now_ms)?;
            let _ = entry.room.drain_all_outbound(outbound);
            let (meta_dirty, cursor_dirty) = entry.room.take_presence_ui_dirty();
            if accepted > 0 {
                notify_ui_presence_if_interested(
                    &mut entry.ui_subs,
                    payload,
                    meta_dirty,
                    cursor_dirty,
                );
            }
            accepted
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
        self.shared
            .connections
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&session_id);
        // Atomically bump disconnect epoch AND capture `(room_id, expected_room_gen)` inside ONE
        // `session_to_room.write()` boundary so any concurrent join or room replacement is strictly
        // ordered against this disconnect.
        let (room_id, expected_room_gen, my_epoch) = {
            let s2r = self
                .shared
                .session_to_room
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let my_epoch = self.shared.bump_disconnect_epoch_locked(session_id, &s2r);
            let rid = s2r.get(&session_id).copied()?;
            let rgen = self.shared.current_room_gen(rid)?;
            (rid, rgen, my_epoch)
        };
        let room = self.shared.get_room(room_id)?;
        let evicted_peer = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            // Verify room generation and connection join epoch inside `entry -> s2r` lock order
            // so a room replacement or session reuse in the gap never disconnects a successor.
            let mut s2r = self
                .shared
                .session_to_room
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if entry.room_gen != expected_room_gen
                || s2r.get(&session_id) != Some(&room_id)
                || self.shared.join_epoch(session_id) > my_epoch
            {
                return None;
            }
            entry.member_epochs.remove(&session_id);
            let evicted = entry.room.on_peer_disconnected(session_id, now_ms);
            if let Some(peer_id) = evicted {
                let _ = entry.room.drain_all_outbound(outbound);
                let _ = entry.room.take_presence_ui_dirty();
                entry.notify_ui_left(room_id, peer_id, now_ms);
            }
            s2r.remove(&session_id);
            evicted
        };
        if has_broker && let Some(peer_id) = evicted_peer {
            self.publish_broker_peer_left(room_id, peer_id, now_ms);
        }
        Some(room_id)
    }

    /// Returns `true` if any registered room has queued outbound packets awaiting transport drain
    /// (e.g. paced multi-chunk snapshot batches for idle joining peers). Snapshots room handles
    /// and releases the directory read lock before locking individual rooms; 0 alloc when warm.
    pub fn has_any_pending_outbound(&self) -> bool {
        let mut room_list = {
            let mut guard = self
                .shared
                .tick_rooms_scratch
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            core::mem::take(&mut *guard)
        };
        room_list.clear();
        {
            let rooms = self.shared.rooms.read().unwrap_or_else(|e| e.into_inner());
            room_list.extend(rooms.iter().map(|(&id, r)| (id, Arc::clone(r))));
        }
        let any = room_list.iter().any(|(_, r)| {
            r.lock()
                .unwrap_or_else(|e| e.into_inner())
                .room
                .has_pending_outbound()
        });
        room_list.clear();
        let mut guard = self
            .shared
            .tick_rooms_scratch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.capacity() < room_list.capacity() {
            *guard = room_list;
        }
        any
    }

    /// Drains all pending reliable outbound packets across every room (used when TTL expiry fires
    /// or paced chunked snapshots remain queued).
    pub fn drain_all_rooms_outbound(&self, outbound: &mut Vec<(SessionId, OutboundPacket)>) {
        for (_, room) in self.shared.snapshot_rooms() {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            let _ = entry.room.drain_all_outbound(outbound);
        }
    }
}
