//! Who may take part in a [`Room`], for as long as they are connected.

use bytes::Bytes;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, PeerId, Unit, VersionVector};

use super::{PeerPrincipal, RefusedRecord, Room, RoomPolicy};
use crate::error::SyncError;
use crate::handles::SessionId;
use crate::people::{People, PeopleUpdate, Person, PersonId};
use crate::wire::{PeerRole, SyncBody, SyncFrame, SyncRejectReason};

impl<P: RoomPolicy> Room<P> {
    /// The people of this room and their peers, including those who left long ago.
    #[inline]
    pub const fn people(&self) -> &People {
        &self.people
    }

    /// The policy that decides about this room.
    #[inline]
    pub const fn policy(&self) -> &P {
        &self.policy
    }

    /// The same as a mutable reference. After changing rights, call [`Self::recheck_access`].
    #[inline]
    pub fn policy_mut(&mut self) -> &mut P {
        &mut self.policy
    }

    /// Who takes part over `session_id`.
    pub fn principal(&self, session_id: SessionId) -> Option<&PeerPrincipal> {
        self.peers.get(&session_id).map(|s| &s.principal)
    }

    /// Asks the policy again about everyone who takes part, or about one person only.
    ///
    /// Whoever has no access any more is out when this returns: nothing that was queued for them is
    /// sent, and nothing they sent and the room has not handled yet is taken. Their client gets
    /// [`SyncRejectReason::AccessRevoked`]. A changed role applies from the next record on.
    ///
    /// Returns the sessions that are out.
    pub fn recheck_access(
        &mut self,
        person: Option<&PersonId>,
        now_ms: u64,
    ) -> Vec<(SessionId, PeerId)> {
        let mut sessions: Vec<SessionId> = self
            .peers
            .iter()
            .filter(|(_, s)| person.is_none_or(|id| s.principal.person.id() == id))
            .map(|(&sid, _)| sid)
            .collect();
        sessions.sort_unstable();
        let mut out = Vec::new();
        for sid in sessions {
            let Some(session) = self.peers.get_mut(&sid) else {
                continue;
            };
            let who = &session.principal;
            let room_id = self.config.room_id;
            match self
                .policy
                .authorize(room_id, &who.person, who.peer_id, who.requested)
            {
                Ok(role) => {
                    session.role_changed |= role != who.role;
                    session.principal.role = role;
                }
                Err(reason) => {
                    out.push((sid, who.peer_id));
                    let detail = format!("{reason:?}");
                    self.remove(sid, SyncRejectReason::AccessRevoked, &detail, now_ms);
                }
            }
        }
        out
    }

    /// Takes a session out of the room with everything queued for it. The reason is the last thing
    /// it hears.
    pub(super) fn remove(
        &mut self,
        session_id: SessionId,
        reason: SyncRejectReason,
        detail: &str,
        now_ms: u64,
    ) {
        let Some(peer) = self.on_peer_disconnected(session_id, now_ms) else {
            return;
        };
        self.unjoined_outbox.retain(|(sid, _)| *sid != session_id);
        let whole = IdSpan::new(OpId::new(peer, 0), 1);
        // Encoding a refusal cannot fail: its only variable part is cut to size.
        let _ = self.enqueue_unjoined_reject(session_id, whole, reason, detail);
    }

    /// Asks sessions of an earlier room under the same id to join this one.
    pub fn ask_to_join(&mut self, sessions: impl IntoIterator<Item = SessionId>) {
        for sid in sessions {
            let whole = IdSpan::new(OpId::ZERO, 1);
            // See above.
            let _ = self.enqueue_unjoined_reject(sid, whole, SyncRejectReason::NotJoined, "");
        }
    }

    /// Tells whether other server nodes have this room as well. A client that knows more than this
    /// node then waits a little for them, before it takes the room to have lost something.
    #[inline]
    pub fn set_has_siblings(&mut self, has_siblings: bool) {
        self.has_siblings = has_siblings;
    }

    /// Whether a client knows more than this node since the last call, so that it should ask the
    /// other ones.
    #[inline]
    pub fn take_wants_siblings(&mut self) -> bool {
        core::mem::take(&mut self.wants_siblings)
    }

    /// Takes over a new description of a person this room knows, for example after a change of
    /// name. Everyone in the room gets to see it. Returns whether anything changed.
    pub fn describe_person(&mut self, person: &Person, as_of_ms: u64) -> bool {
        if self.people.get(person.id()).is_none() || !self.people.describe(person, as_of_ms) {
            return false;
        }
        self.refresh_principals();
        true
    }

    fn refresh_principals(&mut self) {
        for session in self.peers.values_mut() {
            if let Some(person) = self.people.get(session.principal.person.id()) {
                session.principal.person = person.clone();
            }
        }
    }

    /// Joins what another server node knows about people. Returns the sessions that had to go
    /// because their peer turned out to belong to someone else.
    pub fn merge_people(&mut self, update: &PeopleUpdate, now_ms: u64) -> Vec<(SessionId, PeerId)> {
        let mut people = core::mem::take(&mut self.people);
        let moved = people.merge(update, |peer| self.is_live(peer));
        self.people = people;
        self.refresh_principals();
        let mut out = Vec::new();
        for peer in moved {
            let Some(&sid) = self.peer_id_to_session.get(&peer) else {
                continue;
            };
            let own = self.peers.get(&sid).map(|s| s.principal.person.id());
            if own.is_some_and(|id| !self.people.may_use(peer, id)) {
                out.push((sid, peer));
                self.remove(sid, SyncRejectReason::PeerIdTaken, "", now_ms);
            }
        }
        out
    }

    /// Whether others have a reason to know about `peer`: it takes part or has written something.
    pub(super) fn is_live(&self, peer: PeerId) -> bool {
        self.peer_id_to_session.contains_key(&peer)
            || self.presence.get(peer).is_some()
            || self.doc.last_known_seq(peer) > 0
    }

    /// Announces peers of another node that begin to matter here. Call it before they do.
    pub(super) fn announce_new(&mut self, peers: impl Iterator<Item = PeerId>) {
        let mut last = None;
        for peer in peers {
            if last.replace(peer) != Some(peer) && !self.is_live(peer) {
                self.people.touch(peer);
            }
        }
    }

    /// Gives `peer` to `person` for good. The caller checked that it is free.
    pub(super) fn bind_peer(&mut self, peer: PeerId, person: &Person, as_of_ms: u64, now_ms: u64) {
        let mut people = core::mem::take(&mut self.people);
        people.bind(peer, person, as_of_ms, now_ms, |p| self.is_live(p));
        self.people = people;
        self.refresh_principals();
    }

    /// Encodes what changed about the people of this room since `since`, as a [`SyncFrame`].
    ///
    /// Peers that only looked in and left again are not listed from the start (`since` 0), so a
    /// room with many visitors does not get slower to join.
    pub fn people_frame(&mut self, since: u64) -> Result<Bytes, SyncError> {
        let revision = self.people.revision();
        if let Some((from, to, frame)) = &self.people_frame
            && (*from, *to) == (since, revision)
        {
            return Ok(frame.clone());
        }
        let update = self
            .people
            .update_since(since, |peer| since > 0 || self.is_live(peer));
        let frame = SyncFrame::new(self.config.room_id, SyncBody::People(update)).encode_bytes()?;
        self.people_frame = Some((since, revision, frame.clone()));
        Ok(frame)
    }

    /// Lets the policy decide about a session the server hosts itself. `peer_id` is its author id.
    pub fn admit_hosted(
        &self,
        person: &Person,
        peer_id: PeerId,
        requested: PeerRole,
    ) -> Result<PeerPrincipal, SyncError> {
        let role = self
            .policy
            .authorize(self.config.room_id, person, peer_id, requested)
            .map_err(SyncError::Unauthorized)?;
        Ok(PeerPrincipal {
            session_id: None,
            peer_id,
            role,
            requested,
            person: person.clone(),
        })
    }

    /// Whether `peer` never took part in this room, so that a hosted session can use it.
    pub fn is_unused_peer(&self, peer: PeerId) -> bool {
        self.people.of_peer(peer).is_none() && !self.is_live(peer)
    }

    /// Judges and merges what a hosted session wrote, like the records of any other peer.
    ///
    /// `units` says which records belong together ([`crate::RoomHandle::units_among`]).
    /// `applied_out` receives the frames for other hosted sessions. Returns the refused records; the
    /// session has to take them back ([`crate::RoomHandle::take_back_refused`]).
    pub fn commit_hosted_records(
        &mut self,
        principal: &PeerPrincipal,
        records: Vec<CrdtRecord>,
        units: Vec<Unit>,
        now_ms: u64,
        applied_out: &mut Vec<Bytes>,
    ) -> Result<Vec<RefusedRecord>, SyncError> {
        let peer = principal.peer_id;
        if !self.people.may_use(peer, principal.person.id()) {
            return Err(SyncError::Unauthorized(SyncRejectReason::PeerIdTaken));
        }
        if self.people.of_peer(peer).is_none() {
            self.bind_peer(peer, &principal.person, 0, now_ms);
        }
        let mut version = VersionVector::new();
        for record in &records {
            version.observe(record.op_ids().last());
        }
        let delta = NvCrdtDelta::new(peer, version, records).with_units(units);
        self.judge(principal, false, delta, now_ms, Some(applied_out))
    }
}
