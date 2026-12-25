//! Who is behind a transport session, and access that changes while people are connected.

use bytes::Bytes;
use nativeview_sync::{
    Connection, OutboundChannel, OutboundPacket, PeerId, PeopleUpdate, Person, PersonId,
    PresenceFrameView, RoomId, RoomPolicy, SaveMark, SavedRoom, SessionId, SyncBody, SyncFrame,
    SyncOp,
};

use super::encode::{encode_peer_left_bytes, notify_ui_presence, notify_ui_sync};
use super::{RegistryInner, RoomEntry, RoomRegistry};
use crate::SyncServerError;
use crate::broker::RoomBrokerKind;

impl<P: RoomPolicy> RoomEntry<P> {
    /// Hands what changed about the people of this room to hosted sessions, and returns what other
    /// nodes have to know if the change happened here.
    pub(super) fn announce_people(&mut self, room_id: RoomId, is_local: bool) -> Option<Bytes> {
        let revision = self.room.people().revision();
        let since = core::mem::replace(&mut self.people_announced, revision);
        if since == revision {
            return None;
        }
        if !self.ui_subs.is_empty()
            && let Ok(frame) = self.room.people_frame(since)
        {
            notify_ui_sync(&mut self.ui_subs, frame, None);
        }
        is_local
            .then(|| encode_people(room_id, self.room.people().update_since(since, |_| true)))
            .flatten()
    }

    /// Asks the policy again about the hosted sessions. Those without access end at once.
    fn recheck_hosted(&mut self, person: Option<&PersonId>) {
        let room = &self.room;
        self.ui_subs.retain_mut(|sub| {
            let who = &sub.principal;
            if person.is_some_and(|id| who.person.id() != id) {
                return true;
            }
            match room.admit_hosted(&who.person, who.peer_id, who.requested) {
                Ok(principal) => {
                    if principal.role != who.role {
                        sub.access.send_replace(Some(principal.role));
                    }
                    sub.principal = principal;
                    true
                }
                Err(_) => {
                    sub.access.send_replace(None);
                    false
                }
            }
        });
    }

    /// Tells hosted sessions that a peer is gone.
    pub(super) fn notify_ui_left(&mut self, room_id: RoomId, peer: PeerId, now_ms: u64) {
        if !self.ui_subs.is_empty()
            && let Some(bytes) = encode_peer_left_bytes(room_id, peer, now_ms)
        {
            notify_ui_presence(&mut self.ui_subs, bytes, true);
        }
    }
}

/// Encodes everything a server node knows about the people of a room, for the other nodes.
pub(super) fn encode_people(room_id: RoomId, update: PeopleUpdate) -> Option<Bytes> {
    if update.persons.is_empty() {
        return None;
    }
    SyncFrame::new(room_id, SyncBody::People(update))
        .encode_bytes()
        .ok()
}

impl<P: RoomPolicy> RegistryInner<P> {
    /// Takes the sessions that lost their place out of the books.
    pub(super) fn drop_sessions(
        &mut self,
        room_id: RoomId,
        gone: &[(SessionId, PeerId)],
        now_ms: u64,
    ) {
        for (sid, peer) in gone {
            if self.session_to_room.get(sid) == Some(&room_id) {
                self.session_to_room.remove(sid);
            }
            if let Some(entry) = self.rooms.get_mut(&room_id) {
                entry.notify_ui_left(room_id, *peer, now_ms);
            }
        }
    }

    /// Rechecks one room; see [`RoomRegistry::recheck_access`].
    pub(super) fn recheck_room(
        &mut self,
        room_id: RoomId,
        person: Option<&PersonId>,
        now_ms: u64,
        outbound: Option<&mut Vec<(SessionId, OutboundPacket)>>,
    ) -> Vec<PeerId> {
        let Some(entry) = self.rooms.get_mut(&room_id) else {
            return Vec::new();
        };
        let gone = entry.room.recheck_access(person, now_ms);
        entry.recheck_hosted(person);
        if let Some(outbound) = outbound {
            entry.room.drain_all_outbound(outbound);
        }
        let _ = entry.room.take_presence_ui_dirty();
        self.drop_sessions(room_id, &gone, now_ms);
        gone.into_iter().map(|(_, peer)| peer).collect()
    }

    /// Whether a packet may still go to its session: only members hear anything from a room. A
    /// refusal is the exception, it is what a former member hears last.
    pub(crate) fn fate(&self, sid: SessionId, packet: &OutboundPacket) -> PacketFate {
        let is_member = |room_id| {
            self.rooms
                .get(&room_id)
                .is_some_and(|e| e.room.is_peer_joined(sid))
        };
        match packet.channel {
            OutboundChannel::ReliableSync => match SyncFrame::decode_header(&packet.payload) {
                Ok(header) if is_member(header.room_id) => PacketFate::Send,
                Ok(header) if header.op == SyncOp::SyncReject => {
                    if self.session_to_room.contains_key(&sid) {
                        PacketFate::Send
                    } else {
                        PacketFate::SendLast
                    }
                }
                _ => PacketFate::Drop,
            },
            _ => match PresenceFrameView::decode(&packet.payload) {
                Ok(view) if is_member(view.header.room_id) => PacketFate::Send,
                _ => PacketFate::Drop,
            },
        }
    }
}

/// What to do with a packet on its way out ([`RegistryInner::fate`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PacketFate {
    /// Its session takes part in the room.
    Send,
    /// The session takes part in no room: nothing queued before this may go out any more.
    SendLast,
    /// The session does not take part any more.
    Drop,
}

impl<P: RoomPolicy + Send + 'static> RoomRegistry<P> {
    /// Notes who the server found behind a transport session, before its first frame. A session
    /// nobody was named for is [`Person::anonymous`].
    pub fn connect(&self, session_id: SessionId, person: Person, now_ms: u64) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let connection = Connection::new(session_id, person, now_ms);
        guard.connections.insert(session_id, connection);
    }

    /// Asks the [`RoomPolicy`] again what people may do, in one room or in all, after rights have
    /// changed. `None` for `person` asks about everybody.
    ///
    /// Whoever lost access is out when this returns, and their queued packets are gone. That covers
    /// sessions the server hosts itself, and other server nodes are told to do the same. Clients
    /// learn the reason and keep what they have not sent.
    ///
    /// The policy must see the new rights already: it is the only source of truth, also for the
    /// next attempt to join. Returns the number of clients that are out on this node.
    pub fn recheck_access(
        &self,
        person: Option<&PersonId>,
        room: Option<RoomId>,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> usize {
        let gone = self.recheck_local(person, room, now_ms, Some(outbound));
        for &(room_id, peer) in &gone {
            self.publish_broker_peer_left(room_id, peer, now_ms);
        }
        let id = person.map_or(&[][..], |id| id.as_str().as_bytes());
        let everywhere = RoomId::from_raw(0);
        let target = room.unwrap_or(everywhere);
        self.publish_broker_packet(RoomBrokerKind::RecheckAccess, target, id);
        gone.len()
    }

    /// The part of [`Self::recheck_access`] that concerns this node. Without `outbound`, packets
    /// stay in their rooms.
    pub(super) fn recheck_local(
        &self,
        person: Option<&PersonId>,
        room: Option<RoomId>,
        now_ms: u64,
        mut outbound: Option<&mut Vec<(SessionId, OutboundPacket)>>,
    ) -> Vec<(RoomId, PeerId)> {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let rooms: Vec<RoomId> = match room {
            Some(room_id) => vec![room_id],
            None => guard.rooms.keys().copied().collect(),
        };
        let mut gone = Vec::new();
        for room_id in rooms {
            let peers = guard.recheck_room(room_id, person, now_ms, outbound.as_deref_mut());
            gone.extend(peers.into_iter().map(|peer| (room_id, peer)));
        }
        gone
    }

    /// Takes over a new name or picture of a person, everywhere they ever took part. Everybody
    /// sees it, also on texts from long ago.
    pub fn describe_person(
        &self,
        person: &Person,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) {
        let mut published = Vec::new();
        {
            let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.refresh_connections(person, now_ms);
            for (&room_id, entry) in &mut guard.rooms {
                if entry.room.describe_person(person, now_ms) {
                    entry.room.drain_all_outbound(outbound);
                    let update = entry.announce_people(room_id, true);
                    published.extend(update.map(|bytes| (room_id, bytes)));
                }
            }
        }
        for (room_id, bytes) in published {
            self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
        }
    }

    /// Encodes `room_id` for the server's own storage, with everything that has to survive a
    /// restart ([`nativeview_sync::Room::save`]).
    ///
    /// A server that keeps rooms goes through these steps again and again:
    ///
    /// 1. ask [`Self::unsaved_rooms`] which rooms changed,
    /// 2. call this,
    /// 3. store the bytes so that they survive a crash,
    /// 4. call [`Self::confirm_saved`]. **Only now authors hear that their work is safe.**
    pub fn save_room(&self, room_id: RoomId) -> Result<SavedRoom, SyncServerError> {
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.rooms.get(&room_id);
        let entry = entry.ok_or(SyncServerError::RoomNotFound(room_id))?;
        Ok(entry.room.save()?)
    }

    /// Notes that the bytes of [`Self::save_room`] are stored and survive a crash
    /// ([`nativeview_sync::Room::confirm_saved`]).
    pub fn confirm_saved(
        &self,
        room_id: RoomId,
        mark: &SaveMark,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) {
        let mut guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.rooms.get_mut(&room_id) {
            entry.room.confirm_saved(mark);
            entry.room.drain_all_outbound(outbound);
        }
    }

    /// Rooms kept by the app ([`nativeview_sync::RoomStorage::App`]) that changed since the last
    /// [`Self::confirm_saved`].
    pub fn unsaved_rooms(&self) -> Vec<RoomId> {
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let rooms = guard.rooms.iter();
        rooms
            .filter(|(_, entry)| entry.room.has_unsaved_changes())
            .map(|(&room_id, _)| room_id)
            .collect()
    }

    /// Decides what happens to outgoing packets, for all at the same moment.
    pub(crate) fn fates(&self, packets: &[(SessionId, OutboundPacket)]) -> Vec<PacketFate> {
        let guard = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        packets.iter().map(|(sid, p)| guard.fate(*sid, p)).collect()
    }
}

impl<P: RoomPolicy> RegistryInner<P> {
    /// Connections that are open since before a change must not bring the old name back.
    pub(super) fn refresh_connections(&mut self, person: &Person, as_of_ms: u64) {
        for connection in self.connections.values_mut() {
            if connection.person.id() == person.id() && connection.as_of_ms <= as_of_ms {
                connection.person = person.clone();
                connection.as_of_ms = as_of_ms;
            }
        }
    }
}
