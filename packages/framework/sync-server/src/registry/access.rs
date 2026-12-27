//! Who is behind a transport session, and access that changes while people are connected.

use bytes::Bytes;
use nativeview_crdt::CrdtRecord;
use nativeview_sync::{
    Connection, OutboundChannel, OutboundPacket, PeerId, PeerRole, PeopleUpdate, Person, PersonId,
    PresenceFrameView, RoomId, RoomPolicy, SaveMark, SavedRoom, SessionId, SyncBody, SyncDoc,
    SyncError, SyncFrame, SyncOp, SyncRejectReason,
};

use super::encode::{encode_peer_left_bytes, notify_ui_presence, notify_ui_sync};
use super::{RegistryShared, RoomEntry, RoomRegistry};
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
    pub(super) fn recheck_hosted(&mut self, person: Option<&PersonId>) {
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

impl<P: RoomPolicy + Send + 'static> RegistryShared<P> {
    /// Takes sessions that lost their place out of `session_to_room` while the room's mutex is
    /// still held, checking `room_gen` so a replaced room never evicts a successor room's route.
    pub(super) fn drop_session_routes_locked(
        &self,
        room_id: RoomId,
        room_gen: u64,
        gone: &[(SessionId, PeerId)],
    ) {
        if gone.is_empty() {
            return;
        }
        let mut s2r = self
            .session_to_room
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if !self.is_current_room_gen(room_id, room_gen) {
            return;
        }
        for (sid, _) in gone {
            if s2r.get(sid) == Some(&room_id) {
                s2r.remove(sid);
            }
        }
    }

    /// Connections that are open since before a change must not bring the old name back.
    pub(super) fn refresh_connections(&self, person: &Person, as_of_ms: u64) {
        let mut conns = self.connections.write().unwrap_or_else(|e| e.into_inner());
        for connection in conns.values_mut() {
            if connection.person.id() == person.id() && connection.as_of_ms <= as_of_ms {
                connection.person = person.clone();
                connection.as_of_ms = as_of_ms;
            }
        }
    }

    /// Rechecks one room; see [`RoomRegistry::recheck_access`].
    pub(super) fn recheck_room(
        &self,
        room_id: RoomId,
        person: Option<&PersonId>,
        now_ms: u64,
        outbound: Option<&mut Vec<(SessionId, OutboundPacket)>>,
    ) -> Vec<PeerId> {
        let Some(room) = self.get_room(room_id) else {
            return Vec::new();
        };
        let gone = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            let gone = entry.room.recheck_access(person, now_ms);
            entry.recheck_hosted(person);
            if let Some(outbound) = outbound {
                entry.room.drain_all_outbound(outbound);
            }
            let _ = entry.room.take_presence_ui_dirty();
            for &(sid, peer) in &gone {
                entry.member_epochs.remove(&sid);
                entry.notify_ui_left(room_id, peer, now_ms);
            }
            self.drop_session_routes_locked(room_id, entry.room_gen, &gone);
            gone
        };
        gone.into_iter().map(|(_, peer)| peer).collect()
    }

    /// Whether a packet may still go to its session: only members hear anything from a room. A
    /// refusal is the exception, it is what a former member hears last.
    pub(crate) fn fate(&self, sid: SessionId, packet: &OutboundPacket) -> PacketFate {
        let is_member = |room_id| {
            self.get_room(room_id)
                .is_some_and(|r| r.lock().unwrap_or_else(|e| e.into_inner()).room.is_peer_joined(sid))
        };
        match packet.channel {
            OutboundChannel::ReliableSync => match SyncFrame::decode_header(&packet.payload) {
                Ok(header) if is_member(header.room_id) => PacketFate::Send,
                Ok(header) if header.op == SyncOp::SyncReject => {
                    if self
                        .session_to_room
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .contains_key(&sid)
                    {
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

/// What to do with a packet on its way out ([`RegistryShared::fate`]).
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
        let connection = Connection::new(session_id, person, now_ms);
        self.shared
            .connections
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session_id, connection);
    }

    /// Asks the [`RoomPolicy`] again what people may do, in one room or in all, after rights have
    /// changed. `None` for `person` asks about everybody.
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
        let rooms: Vec<RoomId> = match room {
            Some(room_id) => vec![room_id],
            None => self
                .shared
                .rooms
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .keys()
                .copied()
                .collect(),
        };
        let mut gone = Vec::new();
        for room_id in rooms {
            let peers = self
                .shared
                .recheck_room(room_id, person, now_ms, outbound.as_deref_mut());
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
        self.shared.refresh_connections(person, now_ms);
        let mut published = Vec::new();
        for (room_id, room_arc) in self.shared.snapshot_rooms() {
            let mut entry = room_arc.lock().unwrap_or_else(|e| e.into_inner());
            if entry.room.describe_person(person, now_ms) {
                entry.room.drain_all_outbound(outbound);
                let update = entry.announce_people(room_id, true);
                published.extend(update.map(|bytes| (room_id, bytes)));
            }
        }
        for (room_id, bytes) in published {
            self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
        }
    }

    /// Encodes `room_id` for the server's own storage, with everything that has to survive a
    /// restart ([`nativeview_sync::Room::save`]).
    pub fn save_room(&self, room_id: RoomId) -> Result<SavedRoom, SyncServerError> {
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        let entry = room.lock().unwrap_or_else(|e| e.into_inner());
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
        let Some(room) = self.shared.get_room(room_id) else {
            return;
        };
        let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
        entry.room.confirm_saved(mark);
        entry.room.drain_all_outbound(outbound);
    }

    /// Rooms kept by the app ([`nativeview_sync::RoomStorage::App`]) that changed since the last
    /// [`Self::confirm_saved`].
    pub fn unsaved_rooms(&self) -> Vec<RoomId> {
        let mut out = Vec::new();
        for (room_id, room_arc) in self.shared.snapshot_rooms() {
            let entry = room_arc.lock().unwrap_or_else(|e| e.into_inner());
            if entry.room.has_unsaved_changes() {
                out.push(room_id);
            }
        }
        out
    }

    /// Applies mutations on behalf of an authenticated `person` (e.g. from a no-JS HTTP `POST`
    /// `FormRoute` action), enforcing [`RoomPolicy::authorize`] and per-record judgment via
    /// [`nativeview_sync::Room::commit_hosted_records`], attributing records to a peer owned by
    /// `person`, announcing `People`, broadcasting accepted deltas to all CRDT peers & UI
    /// subscribers, and publishing to any attached [`crate::broker::RoomBroker`].
    ///
    /// Peer slots are allocated and cached in `form_peers` ONLY after policy authorization
    /// succeeds and at least one record is produced, so denied callers cannot exhaust peer slots.
    pub fn mutate_room_doc_as(
        &self,
        room_id: RoomId,
        person: &Person,
        now_ms: u64,
        f: impl FnOnce(&mut SyncDoc) -> Result<Vec<CrdtRecord>, SyncError>,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        let has_broker = self.has_broker();
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        let mut frames = Vec::new();
        let (accepted, people) = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            let cached_peer = if person.is_anonymous() {
                entry
                    .anonymous_form_peer
                    .filter(|&p| !entry.room.is_peer_retired(p))
            } else {
                entry
                    .form_peers
                    .get(person.id())
                    .copied()
                    .filter(|&p| !entry.room.is_peer_retired(p))
            };
            // Authorize BEFORE allocating a peer slot so denied or ReadOnly callers never
            // consume host-peer offsets or slots.
            let probe_peer = cached_peer.unwrap_or_else(|| entry.room.config().server_peer_id);
            let probe_principal = entry
                .room
                .admit_hosted(person, probe_peer, PeerRole::ThinClient)?;
            if probe_principal.role == PeerRole::ReadOnly {
                return Err(SyncServerError::Sync(SyncError::Unauthorized(
                    SyncRejectReason::Unauthorized,
                )));
            }
            let (host_peer, principal) = match cached_peer {
                Some(existing) => (existing, probe_principal),
                None => {
                    let allocated = self.shared.allocate_host_peer(&entry)?;
                    let principal = entry
                        .room
                        .admit_hosted(person, allocated, PeerRole::ThinClient)?;
                    if principal.role == PeerRole::ReadOnly {
                        return Err(SyncServerError::Sync(SyncError::Unauthorized(
                            SyncRejectReason::Unauthorized,
                        )));
                    }
                    (allocated, principal)
                }
            };

            let mut staging = entry.room.doc().clone_as_peer(host_peer);
            let records = f(&mut staging)?;
            let count = records.len();
            if count == 0 {
                return Ok(0);
            }
            let refused = entry.room.commit_hosted_records(
                &principal,
                records,
                Vec::new(),
                now_ms,
                &mut frames,
            )?;
            if person.is_anonymous() {
                entry.anonymous_form_peer = Some(host_peer);
            } else {
                entry.form_peers.insert(person.id().clone(), host_peer);
            }
            let people = entry.announce_people(room_id, has_broker);
            let _ = entry.room.drain_all_outbound(outbound);
            for bytes in &frames {
                notify_ui_sync(&mut entry.ui_subs, bytes.clone(), None);
            }
            (count.saturating_sub(refused.len()), people)
        };
        if has_broker {
            for bytes in people.into_iter().chain(frames) {
                self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &bytes);
            }
        }
        Ok(accepted)
    }

    /// Permanently retires a departed `peer` in `room_id`, closing any causal gaps so subsequent
    /// operations never stall waiting on lost sequences, forwarding the gap-closure delta to
    /// hosted UI subscribers and any attached [`crate::broker::RoomBroker`], and cleaning any
    /// cached form-action peer binding.
    pub fn retire_room_peer(
        &self,
        room_id: RoomId,
        peer: PeerId,
        now_ms: u64,
        outbound: &mut Vec<(SessionId, OutboundPacket)>,
    ) -> Result<usize, SyncServerError> {
        let has_broker = self.has_broker();
        let room = self
            .shared
            .get_room(room_id)
            .ok_or(SyncServerError::RoomNotFound(room_id))?;
        let (closed_count, skipped_frame, had_active) = {
            let mut entry = room.lock().unwrap_or_else(|e| e.into_inner());
            let active_sid = entry
                .room
                .joined_sessions()
                .find(|&sid| entry.room.peer_for_session(sid) == Some(peer));
            let (closed, skipped_frame) = entry.room.retire_peer_with_frame(peer, now_ms)?;
            entry.form_peers.retain(|_, &mut p| p != peer);
            if entry.anonymous_form_peer == Some(peer) {
                entry.anonymous_form_peer = None;
            }
            if let Some(sid) = active_sid {
                entry.member_epochs.remove(&sid);
                entry.notify_ui_left(room_id, peer, now_ms);
                self.shared
                    .drop_session_routes_locked(room_id, entry.room_gen, &[(sid, peer)]);
            }
            if let Some(ref frame) = skipped_frame {
                notify_ui_sync(&mut entry.ui_subs, frame.clone(), None);
            }
            let _ = entry.room.drain_all_outbound(outbound);
            (closed.len(), skipped_frame, active_sid.is_some())
        };
        if has_broker {
            if let Some(frame) = skipped_frame {
                self.publish_broker_packet(RoomBrokerKind::CrdtDelta, room_id, &frame);
            }
            if had_active {
                self.publish_broker_peer_left(room_id, peer, now_ms);
            }
        }
        Ok(closed_count)
    }

    /// Decides what happens to outgoing packets, for all at the same moment.
    pub(crate) fn fates(&self, packets: &[(SessionId, OutboundPacket)]) -> Vec<PacketFate> {
        packets
            .iter()
            .map(|(sid, p)| self.shared.fate(*sid, p))
            .collect()
    }
}
