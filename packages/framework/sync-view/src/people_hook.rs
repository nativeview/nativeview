//! Reactive hook for the people of a room ([`use_people`]).

use nativeview_reactive::StoredValue;
use nativeview_sync::{PeerId, Person, PersonId};

use crate::bridge::{SyncBridge, consume_bridge};
use crate::presence_state::PresentPerson;
use crate::runtime::RoomHandle;

/// `Copy` reactive handle returned by [`use_people`]. Everything here is what the server says; no
/// client can claim to be somebody else.
///
/// Reads track people joining and leaving, new names, and changed presence metadata, never cursor
/// moves.
#[derive(Clone, Copy)]
pub struct UsePeople {
    bridge: StoredValue<SyncBridge>,
}

impl UsePeople {
    fn tracked(&self) -> RoomHandle {
        let (room, trigger) = self
            .bridge
            .with(|b| (b.room().clone(), b.presence_meta_trigger()));
        trigger.track();
        room
    }

    /// The person behind a peer, for example the author of a piece of text, also when they left
    /// long ago ([`RoomHandle::person_of`]).
    pub fn of_peer(&self, peer: PeerId) -> Option<Person> {
        self.tracked().person_of(peer)
    }

    /// The person with this id, if they ever took part.
    pub fn get(&self, id: &PersonId) -> Option<Person> {
        self.tracked().person(id)
    }

    /// The user of this room, once connected.
    pub fn me(&self) -> Option<Person> {
        self.tracked().me()
    }

    /// Who is here, each person once however many devices and tabs they have open
    /// ([`RoomHandle::present_people`]).
    pub fn present(&self) -> Vec<PresentPerson> {
        self.tracked().present_people()
    }
}

/// Returns the people of the nearest [`crate::RoomProvider`]. Calling it subscribes to nothing.
pub fn use_people() -> UsePeople {
    UsePeople {
        bridge: StoredValue::new(consume_bridge()),
    }
}
