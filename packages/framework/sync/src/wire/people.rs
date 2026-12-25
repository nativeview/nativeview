//! Codec of [`PeopleUpdate`], the body of a `SyncOp::People` frame and part of a saved room.
//!
//! Layout: `since: u64`, `revision: u64`, persons (`id`, `name`, `has_image: u8`, `image`,
//! `as_of_ms: u64`), peers (`peer: u64`, index of the person `u32`, `since_ms: u64`).

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_crdt::PeerId;

use crate::error::SyncError;
use crate::people::{
    MAX_PERSON_ID_BYTES, MAX_PERSON_IMAGE_BYTES, MAX_PERSON_NAME_BYTES, PeerOwner, PeopleUpdate,
    Person, PersonId, PersonRecord,
};

/// Most people in one update.
pub const MAX_PEOPLE: usize = 65_536;
/// Most peers in one update.
pub const MAX_PEOPLE_PEERS: usize = 1 << 20;

const MIN_PERSON_BYTES: usize = 4 + 4 + 1 + 8;
const PEER_BYTES: usize = 8 + 4 + 8;

pub(crate) fn encode_people(w: &mut ByteWriter, update: &PeopleUpdate) -> Result<(), SyncError> {
    w.write_u64(update.since);
    w.write_u64(update.revision);
    w.write_len_max(update.persons.len(), MAX_PEOPLE)?;
    for PersonRecord { person, as_of_ms } in &update.persons {
        w.write_str_max(person.id().as_str(), MAX_PERSON_ID_BYTES)?;
        w.write_str_max(person.name(), MAX_PERSON_NAME_BYTES)?;
        w.write_u8(u8::from(person.image().is_some()));
        if let Some(image) = person.image() {
            w.write_str_max(image, MAX_PERSON_IMAGE_BYTES)?;
        }
        w.write_u64(*as_of_ms);
    }
    w.write_len_max(update.peers.len(), MAX_PEOPLE_PEERS)?;
    for owner in &update.peers {
        owner.peer.encode(w)?;
        w.write_u32(owner.person);
        w.write_u64(owner.since_ms);
    }
    Ok(())
}

pub(crate) fn decode_people(r: &mut ByteReader<'_>) -> Result<PeopleUpdate, SyncError> {
    let since = r.read_u64()?;
    let revision = r.read_u64()?;
    if since > revision {
        return Err(SyncError::InvalidValue("people update goes backwards"));
    }
    let count = r.read_len(MAX_PEOPLE, MIN_PERSON_BYTES)?;
    let mut persons = Vec::with_capacity(count);
    for _ in 0..count {
        let id = PersonId::checked(r.read_str(MAX_PERSON_ID_BYTES)?)?;
        let mut person = Person::named(id, r.read_str(MAX_PERSON_NAME_BYTES)?);
        if r.read_bool()? {
            person = person.with_image(r.read_str(MAX_PERSON_IMAGE_BYTES)?)?;
        }
        let as_of_ms = r.read_u64()?;
        persons.push(PersonRecord { person, as_of_ms });
    }
    let count = r.read_len(MAX_PEOPLE_PEERS, PEER_BYTES)?;
    let mut peers = Vec::with_capacity(count);
    for _ in 0..count {
        let owner = PeerOwner {
            peer: PeerId::decode(r)?,
            person: r.read_u32()?,
            since_ms: r.read_u64()?,
        };
        if owner.person as usize >= persons.len() {
            return Err(SyncError::InvalidValue(
                "peer of a person that is not listed",
            ));
        }
        peers.push(owner);
    }
    Ok(PeopleUpdate {
        since,
        revision,
        persons,
        peers,
    })
}
