//! Whoever cannot join gets an answer, also when the server cannot read the frame.

use nativeview_sync::{
    PeerId, RoomConfig, RoomId, RoomStatus, SYNC_FRAME_VERSION, SessionId, SyncClient,
    SyncRejectReason,
};
use nativeview_sync_server::RoomRegistry;

const ROOM: RoomId = RoomId::of("join-refusal");

fn join() -> (SyncClient, Vec<u8>) {
    let mut client = SyncClient::with_peer_id(ROOM, PeerId::new(1));
    client.connect();
    let frame = client.pop_sync_outbound().expect("join");
    (client, frame.encode().expect("encode"))
}

fn answered(registry: &RoomRegistry, mut client: SyncClient, frame: &[u8]) -> SyncClient {
    let mut outbound = Vec::new();
    let sid = SessionId::new(1).expect("session");
    let handled = registry.handle_sync_frame_bytes(sid, frame, 1_000, &mut outbound);
    assert!(handled.is_err());
    assert_eq!(outbound.len(), 1);
    assert_eq!(outbound[0].0, sid);
    client
        .handle_sync_bytes(&outbound[0].1.payload, 1 << 20, 1_001)
        .expect("readable");
    client
}

#[test]
fn an_older_and_a_newer_client_learn_that_they_do_not_fit() {
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(ROOM)).expect("create room");
    for version in [SYNC_FRAME_VERSION - 1, SYNC_FRAME_VERSION + 1] {
        let (client, mut frame) = join();
        frame[0] = version;
        let client = answered(&registry, client, &frame);
        assert_eq!(client.status(), RoomStatus::Refused);
        let refusal = client.join_refusal().expect("refusal");
        assert_eq!(refusal.reason, SyncRejectReason::UnsupportedVersion);
        assert!(refusal.detail.contains(&version.to_string()));
    }
}

#[test]
fn a_room_that_does_not_exist_is_reported() {
    let registry = RoomRegistry::new();
    let (client, frame) = join();
    let client = answered(&registry, client, &frame);
    assert_eq!(client.status(), RoomStatus::Refused);
    let refusal = client.join_refusal().expect("refusal");
    assert_eq!(refusal.reason, SyncRejectReason::RoomNotFound);
}
