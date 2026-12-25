//! Ids come from the source an app passes, and never from anywhere else.

use std::collections::BTreeSet;

use nativeview_sync::{
    AllowAllPolicy, ManualSyncRandom, PeerId, Room, RoomConfig, RoomHandle, RoomId, RoomPolicy,
    SyncClient, SyncError, SyncRandom, SystemSyncRandom, is_reserved_server_peer,
};

const ROOM: RoomId = RoomId::of("random");

/// Gives these numbers one after the other, and then fails.
struct Numbers(std::sync::Mutex<Vec<u64>>);

impl Numbers {
    fn new(numbers: &[u64]) -> Self {
        Self(std::sync::Mutex::new(
            numbers.iter().rev().copied().collect(),
        ))
    }
}

impl SyncRandom for Numbers {
    fn next_u64(&self) -> Result<u64, SyncError> {
        let mut left = self.0.lock().expect("numbers");
        left.pop().ok_or(SyncError::NoRandom)
    }
}

/// A broken source that says the same again and again.
struct Always(u64);

impl SyncRandom for Always {
    fn next_u64(&self) -> Result<u64, SyncError> {
        Ok(self.0)
    }
}

fn saved() -> Vec<u8> {
    let config = RoomConfig::new(ROOM).with_storage(nativeview_sync::RoomStorage::App);
    let room = Room::new(config, &ManualSyncRandom::new(1)).expect("room");
    room.save().expect("saved").bytes
}

#[test]
fn without_random_numbers_nothing_is_created() {
    let nothing = Numbers::new(&[]);
    assert_eq!(
        SyncClient::new(ROOM, &nothing).err(),
        Some(SyncError::NoRandom)
    );
    assert_eq!(
        RoomHandle::local_client(ROOM, &nothing).err(),
        Some(SyncError::NoRandom)
    );
    let config = || RoomConfig::new(ROOM);
    assert_eq!(
        Room::new(config(), &nothing).err(),
        Some(SyncError::NoRandom)
    );
    let policy = Room::with_policy(config(), AllowAllPolicy, &nothing);
    assert_eq!(policy.err(), Some(SyncError::NoRandom));
    let restored = Room::restore(config(), AllowAllPolicy, &saved(), 1, &nothing);
    assert_eq!(restored.err(), Some(SyncError::NoRandom));
}

/// An id a server uses for itself is drawn again. A source that has nothing else does not hang the
/// app and does not get its way.
#[test]
fn a_number_that_cannot_be_an_id_is_drawn_again() {
    let reserved = u64::MAX;
    assert!(is_reserved_server_peer(PeerId::new(reserved)));
    let client = SyncClient::new(ROOM, &Numbers::new(&[0, reserved, 7, 8]));
    assert_eq!(client.expect("client").peer_id(), PeerId::new(7));
    for broken in [0, reserved] {
        let client = SyncClient::new(ROOM, &Always(broken));
        assert_eq!(client.err(), Some(SyncError::NoRandom));
    }
    let room = Room::new(RoomConfig::new(ROOM), &Numbers::new(&[0, 1 << 32, 5]));
    assert_eq!(room.expect("room").room_epoch(), 5);
    let room = Room::new(RoomConfig::new(ROOM), &Always(0));
    assert_eq!(room.err(), Some(SyncError::NoRandom));
}

fn ids(random: &dyn SyncRandom) -> Vec<PeerId> {
    let client = |_| SyncClient::new(ROOM, random).expect("client").peer_id();
    (0..1_000).map(client).collect()
}

#[test]
fn every_client_and_every_start_of_a_room_gets_a_number_of_its_own() {
    for random in [
        &SystemSyncRandom as &dyn SyncRandom,
        &ManualSyncRandom::new(1),
    ] {
        let own: BTreeSet<PeerId> = ids(random).into_iter().collect();
        assert_eq!(own.len(), 1_000);
    }
    let start = || Room::restore(config(), AllowAllPolicy, &saved(), 1, &SystemSyncRandom);
    fn config() -> RoomConfig {
        RoomConfig::new(ROOM)
    }
    fn epoch<P: RoomPolicy>(room: Result<Room<P>, SyncError>) -> u32 {
        room.expect("room").room_epoch()
    }
    assert_ne!(epoch(start()), epoch(start()));
}

#[test]
fn a_test_gets_the_same_numbers_again() {
    let first = ids(&ManualSyncRandom::new(9));
    assert_eq!(first, ids(&ManualSyncRandom::new(9)));
    assert_ne!(first, ids(&ManualSyncRandom::new(10)));
}
