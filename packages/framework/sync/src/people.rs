//! Which person is behind a peer.
//!
//! A [`PeerId`] names one connection of one device or tab, and it is the author of everything
//! written there. Whose it is, the server says: it knows the person from the connection
//! ([`Connection`]), and the room keeps the answer ([`People`]) for as long as it exists. Clients
//! get a copy, so they can name the author of any piece of text, also of someone who left long ago.

use std::collections::BTreeMap;

use nativeview_codec::truncate_utf8;
use nativeview_crdt::PeerId;

use crate::error::SyncError;
use crate::handles::{SessionId, Shared};

/// Longest [`PersonId`] in bytes.
pub const MAX_PERSON_ID_BYTES: usize = 128;
/// Longest [`Person::name`] in bytes; longer ones are cut.
pub const MAX_PERSON_NAME_BYTES: usize = 256;
/// Longest [`Person::image`] in bytes.
pub const MAX_PERSON_IMAGE_BYTES: usize = 1_024;

/// Peers of one person that never wrote anything and are not connected, of which a room keeps the
/// owner. Beyond that it forgets the oldest, so that opening a document again and again does not
/// make it grow. Peers that wrote are never forgotten.
pub const MAX_IDLE_PEERS_PER_PERSON: usize = 256;

/// Stable id of a person, as the app's server names its users.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PersonId(Shared<str>);

impl PersonId {
    /// Creates an id. It must not be empty or longer than [`MAX_PERSON_ID_BYTES`].
    pub fn new(id: &str) -> Result<Self, SyncError> {
        if id.is_empty() {
            return Err(SyncError::InvalidValue("a person needs an id"));
        }
        Self::checked(id)
    }

    /// Also takes the empty id of [`Person::anonymous`].
    pub(crate) fn checked(id: &str) -> Result<Self, SyncError> {
        check_len("person_id", id, MAX_PERSON_ID_BYTES)?;
        Ok(Self(Shared::from(id)))
    }

    /// The id as the server gave it.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for PersonId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "PersonId({:?})", self.as_str())
    }
}

impl core::fmt::Display for PersonId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

fn check_len(kind: &'static str, text: &str, max: usize) -> Result<(), SyncError> {
    if text.len() > max {
        return Err(SyncError::PayloadTooLarge {
            kind,
            len: text.len(),
            max,
        });
    }
    Ok(())
}

/// A person as the server describes them. Two people can have the same name, never the same id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    id: PersonId,
    name: Shared<str>,
    image: Option<Shared<str>>,
}

impl Person {
    /// Creates a person with the stable `id` of the app's server and the name to show.
    pub fn new(id: &str, name: &str) -> Result<Self, SyncError> {
        Ok(Self::named(PersonId::new(id)?, name))
    }

    pub(crate) fn named(id: PersonId, name: &str) -> Self {
        Self {
            id,
            name: Shared::from(truncate_utf8(name, MAX_PERSON_NAME_BYTES)),
            image: None,
        }
    }

    /// Adds the address of a picture.
    pub fn with_image(mut self, image: &str) -> Result<Self, SyncError> {
        check_len("person_image", image, MAX_PERSON_IMAGE_BYTES)?;
        self.image = Some(Shared::from(image));
        Ok(self)
    }

    /// Everyone the server does not know. A room that is open to them cannot tell them apart.
    pub fn anonymous() -> Self {
        Self::named(PersonId(Shared::from("")), "")
    }

    /// Whether the server does not know who this is.
    #[inline]
    pub fn is_anonymous(&self) -> bool {
        self.id.as_str().is_empty()
    }

    /// Stable id of this person.
    #[inline]
    pub const fn id(&self) -> &PersonId {
        &self.id
    }

    /// Name to show.
    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Address of a picture.
    #[inline]
    pub fn image(&self) -> Option<&str> {
        self.image.as_deref()
    }
}

/// Where a frame comes from: the transport session, and who the server found behind it.
///
/// A bare [`SessionId`] converts into a connection of [`Person::anonymous`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// Transport session.
    pub session_id: SessionId,
    /// Who the server found behind it.
    pub person: Person,
    /// When the server looked the person up, in milliseconds. A room keeps the latest description.
    pub as_of_ms: u64,
}

impl Connection {
    /// Describes a connection whose person was looked up at `as_of_ms`.
    #[inline]
    pub const fn new(session_id: SessionId, person: Person, as_of_ms: u64) -> Self {
        Self {
            session_id,
            person,
            as_of_ms,
        }
    }
}

impl From<SessionId> for Connection {
    fn from(session_id: SessionId) -> Self {
        Self::new(session_id, Person::anonymous(), 0)
    }
}

/// A person with the time of the description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonRecord {
    /// The person.
    pub person: Person,
    /// When the server looked the description up, in milliseconds.
    pub as_of_ms: u64,
}

/// Whose a peer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerOwner {
    /// The peer.
    pub peer: PeerId,
    /// Index into [`PeopleUpdate::persons`].
    pub person: u32,
    /// When the peer first joined, in milliseconds.
    pub since_ms: u64,
}

/// What changed in the [`People`] of a room.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeopleUpdate {
    /// Revision this is relative to; `0` for everything.
    pub since: u64,
    /// Revision this leads to.
    pub revision: u64,
    /// Everyone named by `peers`, and those whose description changed.
    pub persons: Vec<PersonRecord>,
    /// Peers and their owners.
    pub peers: Vec<PeerOwner>,
}

#[derive(Debug, Clone)]
struct Known {
    record: PersonRecord,
    revision: u64,
}

#[derive(Debug, Clone)]
struct Owned {
    person: PersonId,
    since_ms: u64,
    revision: u64,
}

/// The people of a room and their peers.
#[derive(Debug, Clone, Default)]
pub struct People {
    persons: BTreeMap<PersonId, Known>,
    peers: BTreeMap<PeerId, Owned>,
    revision: u64,
}

impl People {
    /// The person behind `peer`, connected or not. `None` for a peer the server itself writes as,
    /// and for one nobody has heard of.
    pub fn of_peer(&self, peer: PeerId) -> Option<&Person> {
        self.get(&self.peers.get(&peer)?.person)
    }

    /// The person with this id.
    pub fn get(&self, id: &PersonId) -> Option<&Person> {
        self.persons.get(id).map(|known| &known.record.person)
    }

    /// Whether both peers belong to one person the server knows.
    pub fn is_same_person(&self, a: PeerId, b: PeerId) -> bool {
        match (self.of_peer(a), self.of_peer(b)) {
            (Some(x), Some(y)) => x.id == y.id && !x.is_anonymous(),
            _ => false,
        }
    }

    /// Everyone, by id.
    pub fn iter(&self) -> impl Iterator<Item = &Person> {
        self.persons.values().map(|known| &known.record.person)
    }

    /// All peers of a person.
    pub fn peers_of<'a>(&'a self, id: &'a PersonId) -> impl Iterator<Item = PeerId> + 'a {
        let peers = self.peers.iter();
        peers.filter_map(move |(&peer, owned)| (owned.person == *id).then_some(peer))
    }

    /// Grows with every change.
    #[inline]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    fn next_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    /// Takes over a description unless a later one is known. Returns whether anything changed.
    pub(crate) fn describe(&mut self, person: &Person, as_of_ms: u64) -> bool {
        let rank = |r: &PersonRecord| {
            let image = r.person.image.clone();
            (r.as_of_ms, r.person.name.clone(), image)
        };
        let record = PersonRecord {
            person: person.clone(),
            as_of_ms,
        };
        match self.persons.get_mut(person.id()) {
            // Nodes that looked at the same moment must end up with the same description.
            Some(known) if rank(&known.record) >= rank(&record) => return false,
            Some(known) if known.record.person == *person => {
                known.record.as_of_ms = as_of_ms;
                return false;
            }
            _ => {}
        }
        let revision = self.next_revision();
        self.persons
            .insert(person.id().clone(), Known { record, revision });
        true
    }

    /// Whether `person` may use `peer`: it is theirs, or nobody's yet.
    pub(crate) fn may_use(&self, peer: PeerId, person: &PersonId) -> bool {
        self.peers.get(&peer).is_none_or(|o| o.person == *person)
    }

    /// Gives `peer` to its person for good, if it is still free. `is_live` tells which peers wrote
    /// something or are connected.
    pub(crate) fn bind(
        &mut self,
        peer: PeerId,
        person: &Person,
        as_of_ms: u64,
        now_ms: u64,
        is_live: impl Fn(PeerId) -> bool,
    ) {
        self.describe(person, as_of_ms);
        if self.peers.contains_key(&peer) {
            if !is_live(peer) {
                self.touch(peer);
            }
            return;
        }
        self.forget_idle(person.id(), is_live);
        let revision = self.next_revision();
        let owned = Owned {
            person: person.id().clone(),
            since_ms: now_ms,
            revision,
        };
        self.peers.insert(peer, owned);
    }

    /// Tells everyone about `peer` again: clients that came while it was away did not hear of it.
    pub(crate) fn touch(&mut self, peer: PeerId) {
        let revision = self.revision + 1;
        if let Some(owned) = self.peers.get_mut(&peer) {
            owned.revision = revision;
            self.revision = revision;
        }
    }

    fn forget_idle(&mut self, person: &PersonId, is_live: impl Fn(PeerId) -> bool) {
        let idle = self
            .peers
            .iter()
            .filter(|(peer, owned)| owned.person == *person && !is_live(**peer));
        let mut idle: Vec<(u64, PeerId)> = idle.map(|(&p, o)| (o.since_ms, p)).collect();
        if idle.len() < MAX_IDLE_PEERS_PER_PERSON {
            return;
        }
        idle.sort_unstable();
        for (_, peer) in &idle[..=idle.len() - MAX_IDLE_PEERS_PER_PERSON] {
            self.peers.remove(peer);
        }
    }

    /// What changed since revision `since`, limited to peers others have to know (`is_shown`).
    pub fn update_since(&self, since: u64, is_shown: impl Fn(PeerId) -> bool) -> PeopleUpdate {
        let mut out = PeopleUpdate {
            since,
            revision: self.revision,
            ..PeopleUpdate::default()
        };
        let mut index: BTreeMap<&PersonId, u32> = BTreeMap::new();
        for (&peer, owned) in &self.peers {
            let Some(known) = self.persons.get(&owned.person) else {
                continue;
            };
            let is_new = owned.revision > since;
            if (!is_new && known.revision <= since) || !is_shown(peer) {
                continue;
            }
            let person = *index.entry(&owned.person).or_insert_with(|| {
                out.persons.push(known.record.clone());
                (out.persons.len() - 1) as u32
            });
            if is_new {
                out.peers.push(PeerOwner {
                    peer,
                    person,
                    since_ms: owned.since_ms,
                });
            }
        }
        out
    }

    /// Takes over what the room says. Returns `false` when something in between is missing.
    pub(crate) fn follow(&mut self, update: &PeopleUpdate) -> bool {
        if update.since > self.revision {
            return false;
        }
        if update.since == 0 {
            self.persons.clear();
            self.peers.clear();
        }
        for record in &update.persons {
            self.persons.insert(
                record.person.id().clone(),
                Known {
                    record: record.clone(),
                    revision: update.revision,
                },
            );
        }
        for owner in &update.peers {
            if let Some(record) = update.persons.get(owner.person as usize) {
                let owned = Owned {
                    person: record.person.id().clone(),
                    since_ms: owner.since_ms,
                    revision: update.revision,
                };
                self.peers.insert(owner.peer, owned);
            }
        }
        self.revision = self.revision.max(update.revision);
        true
    }

    /// Asks the room for everything the next time.
    pub(crate) fn expect_all(&mut self) {
        self.revision = 0;
    }

    /// Joins the knowledge of another server node. The earlier owner of a peer keeps it and the
    /// later description of a person wins, so all nodes end up with the same. A peer that is not
    /// `is_live` here is new to the clients, even when the server knew it.
    ///
    /// Returns the peers that changed their owner.
    pub(crate) fn merge(
        &mut self,
        update: &PeopleUpdate,
        is_live: impl Fn(PeerId) -> bool,
    ) -> Vec<PeerId> {
        for record in &update.persons {
            self.describe(&record.person, record.as_of_ms);
        }
        let mut moved = Vec::new();
        for owner in &update.peers {
            let Some(record) = update.persons.get(owner.person as usize) else {
                continue;
            };
            let id = record.person.id();
            if let Some(owned) = self.peers.get(&owner.peer) {
                if (owned.since_ms, &owned.person) <= (owner.since_ms, id) {
                    if owned.person == *id && !is_live(owner.peer) {
                        self.touch(owner.peer);
                    }
                    continue;
                }
                if owned.person != *id {
                    moved.push(owner.peer);
                }
            }
            let revision = self.next_revision();
            let owned = Owned {
                person: id.clone(),
                since_ms: owner.since_ms,
                revision,
            };
            self.peers.insert(owner.peer, owned);
        }
        moved
    }
}
