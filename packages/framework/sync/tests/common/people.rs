//! A notebook shared by a few people whose rights change while they write.
#![allow(dead_code, reason = "every test binary uses its own part")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_sync::text::TextOp;
use nativeview_sync::{
    CrdtRecord, PeerId, PeerPrincipal, PeerRole, People, Person, RoomId, RoomPolicy,
    SyncRejectReason,
};

/// Current rights by person id, as a server would look them up in its database.
#[derive(Clone, Default)]
pub struct Rights(Arc<Mutex<BTreeMap<String, PeerRole>>>);

impl Rights {
    pub fn of(people: &[&str]) -> Self {
        let rights = Self::default();
        for id in people {
            rights.grant(id, PeerRole::CrdtPeer);
        }
        rights
    }

    pub fn grant(&self, id: &str, role: PeerRole) {
        self.0.lock().expect("rights").insert(id.to_owned(), role);
    }

    pub fn revoke(&self, id: &str) {
        self.0.lock().expect("rights").remove(id);
    }

    pub fn get(&self, id: &str) -> Option<PeerRole> {
        self.0.lock().expect("rights").get(id).copied()
    }
}

/// Everyone may write what their rights say, and bring back only what they deleted themselves.
#[derive(Clone)]
pub struct Notebook(pub Rights);

impl RoomPolicy for Notebook {
    fn authorize(
        &self,
        _room: RoomId,
        person: &Person,
        _peer: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        match self.0.get(person.id().as_str()) {
            Some(PeerRole::ReadOnly) => Ok(PeerRole::ReadOnly),
            Some(_) => Ok(requested),
            None => Err(SyncRejectReason::Unauthorized),
        }
    }

    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        record: &CrdtRecord,
        people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if let CrdtRecord::Text {
            op: TextOp::TakeBack { targets, .. },
            ..
        } = record
            && !targets
                .iter()
                .all(|t| people.is_same_person(t.id.peer, principal.peer_id))
        {
            return Err((
                SyncRejectReason::ConflictRejected,
                "someone else deleted it",
            ));
        }
        Ok(())
    }
}

pub fn person(id: &str) -> Person {
    Person::new(id, &format!("Name of {id}")).expect("person")
}
