//! People on a [`RoomHandle`]: who wrote something, who is here, and what the user may do.

use std::collections::BTreeMap;

use nativeview_crdt::{CrdtRecord, PeerId};

use super::{RoomHandle, SyncRoomBackend};
use crate::doc::{SlotSnapshot, record_state_key};
use crate::handles::StateKey;
use crate::people::{People, Person, PersonId};
use crate::presence::state::PresentPerson;
use crate::room::{RefusedRecord, Room, RoomPolicy};
use crate::wire::PeerRole;

impl RoomHandle {
    /// The person behind `peer`, for example the author of a piece of text
    /// ([`nativeview_crdt::OpId::peer`]), also when they left long ago.
    ///
    /// The server says who it is; no client can claim to be somebody else. `None` for what the
    /// server itself wrote, for [`Person::anonymous`], and before the first connection.
    pub fn person_of(&self, peer: PeerId) -> Option<Person> {
        self.with_people(|people| people.of_peer(peer).cloned())
            .filter(|person| !person.is_anonymous())
    }

    /// The person with this id, if they ever took part.
    pub fn person(&self, id: &PersonId) -> Option<Person> {
        self.with_people(|people| people.get(id).cloned())
    }

    /// The user of this handle, as the server knows them.
    pub fn me(&self) -> Option<Person> {
        self.person_of(self.peer_id())
    }

    /// Runs a closure over everyone who ever took part.
    pub fn with_people<R>(&self, f: impl FnOnce(&People) -> R) -> R {
        self.0.state.with(|st| f(st.backend.people()))
    }

    /// What the room lets this handle do. It can change while connected.
    pub fn role(&self) -> PeerRole {
        self.0.state.with(|st| match &st.backend {
            SyncRoomBackend::Client(c) => c.role(),
            SyncRoomBackend::InProcess(ip) => ip.role,
        })
    }

    /// Who is here, each person once however many devices and tabs they have open. The user comes
    /// first. Nobody can tell peers without a known person apart or together, so each is listed on
    /// its own.
    pub fn present_people(&self) -> Vec<PresentPerson> {
        self.0.state.with(|st| {
            let me = st.backend.peer_id();
            let mut peers: Vec<PeerId> = st.backend.presence().iter_active().map(|(s, _)| s.peer_id).collect();
            if st.local_presence.registered {
                peers.push(me);
            }
            peers.sort_unstable();
            peers.dedup();
            let people = st.backend.people();
            let mut out: Vec<PresentPerson> = Vec::new();
            let mut index: BTreeMap<&PersonId, usize> = BTreeMap::new();
            for peer in peers {
                let person = people.of_peer(peer).filter(|p| !p.is_anonymous());
                let at = person.and_then(|p| index.get(p.id()).copied());
                if let Some(entry) = at.and_then(|at| out.get_mut(at)) {
                    entry.peers.push(peer);
                    entry.is_self |= peer == me;
                    continue;
                }
                if let Some(person) = person {
                    index.insert(person.id(), out.len());
                }
                out.push(PresentPerson {
                    person: person.cloned(),
                    is_self: peer == me,
                    peers: vec![peer],
                });
            }
            out.sort_by_key(|p| !p.is_self);
            out
        })
    }

    /// Tells an in-process handle for whom it works and who the people of the room are.
    pub fn set_in_process_people(&self, person: Person, role: PeerRole, people: People) {
        self.update_in_process(|ip| {
            ip.role = role;
            ip.people = people;
            ip.person = Some(person);
            ip.claim_own_peer();
        });
    }

    /// Changes what an in-process handle may do.
    pub fn set_in_process_role(&self, role: PeerRole) {
        self.update_in_process(|ip| ip.role = role);
    }

    fn update_in_process(&self, update: impl FnOnce(&mut super::InProcessRoom)) {
        let wake = self.0.state.with(|st| {
            if let SyncRoomBackend::InProcess(ip) = &mut st.backend {
                update(ip);
            }
            let dirty = st.backend.doc().has_dirty_slots();
            st.sync_versions_and_pick_wake(dirty)
        });
        if let Some(cb) = wake {
            cb();
        }
    }

    /// Takes back what `room` refused of the records of this in-process handle, so that its user
    /// sees the document as everyone else does. The reason is kept per key
    /// ([`Self::last_rejected_for_key`]).
    ///
    /// Call it before the handle writes again: other values under the same key are replaced by those
    /// of the room.
    pub fn take_back_refused<P: RoomPolicy>(&self, room: &Room<P>, refused: &[RefusedRecord]) {
        if refused.is_empty() {
            return;
        }
        let mut slots: BTreeMap<StateKey, Option<SlotSnapshot>> = BTreeMap::new();
        for RefusedRecord { record, .. } in refused {
            if !matches!(record, CrdtRecord::Text { .. })
                && let Some(key) = record_state_key(record)
            {
                slots
                    .entry(key)
                    .or_insert_with(|| room.doc().snapshot_slot(key));
            }
        }
        for RefusedRecord { record, .. } in refused {
            if matches!(record, CrdtRecord::Text { .. }) {
                self.0
                    .state
                    .with(|st| st.text_history.forget(record.op_ids()));
            }
        }
        self.update_in_process(|ip| {
            for RefusedRecord { record, reason } in refused {
                let Some(key) = record_state_key(record) else {
                    continue;
                };
                if let CrdtRecord::Text { op, .. } = record {
                    ip.doc.retract_text(key, op);
                }
                ip.key_rejections.insert(key, *reason);
            }
            for (key, slot) in slots {
                ip.doc.restore_slot(key, slot);
            }
        });
    }
}
