//! A client the room does not take must find out why. Before, it stayed "connecting" for good while
//! its user went on typing.

mod common;

use common::{BODY, Desk, ROOM};
use nativeview_sync::text::IdSpan;
use nativeview_sync::{
    MemorySyncHub, OpId, PeerId, PeerRole, Person, RoomConfig, RoomId, RoomPolicy, RoomStatus,
    SYNC_FRAME_VERSION, SyncBody, SyncClient, SyncError, SyncFrame, SyncRejectReason, TextCommand,
};

/// Lets in the only member.
struct Members;

impl RoomPolicy for Members {
    fn authorize(
        &self,
        _room: RoomId,
        person: &Person,
        _peer: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        (person.id().as_str() == "member")
            .then_some(requested)
            .ok_or(SyncRejectReason::Unauthorized)
    }
}

fn client(peer: u64) -> SyncClient {
    SyncClient::with_peer_id(ROOM, PeerId::new(peer))
}

fn member() -> Person {
    Person::new("member", "Ann").expect("person")
}

#[test]
fn a_refused_join_says_why_and_can_be_tried_again() {
    let mut desk = Desk::with_policy(Members, 1);
    let sid = desk.hub.add_client(client(1));
    desk.pump();
    let refused = desk.client(sid);
    assert_eq!(refused.status(), RoomStatus::Refused);
    let refusal = refused.join_refusal().expect("refusal");
    assert_eq!(refusal.reason, SyncRejectReason::Unauthorized);
    // What is typed meanwhile stays local and is not lost.
    desk.edit(
        sid,
        &TextCommand::Insert {
            at: 0,
            text: "draft",
        },
    );
    desk.pump();
    assert_eq!(desk.client(sid).pending_ack_count(), 1);
    assert!(desk.hub.room().doc().read_text(BODY).is_none());

    let mut again = desk.hub.disconnect_client(sid, 2_000).expect("client");
    assert_eq!(again.status(), RoomStatus::Refused);
    again.on_transport_lost();
    let sid = desk.hub.add_client_of(member(), again);
    desk.pump();
    let client = desk.client(sid);
    assert_eq!(client.status(), RoomStatus::Connected);
    assert!(client.join_refusal().is_none());
    assert_eq!(desk.room_text(), "draft");
}

/// A refusal of an earlier attempt can overtake the acknowledgement of the current one.
#[test]
fn a_connected_client_reports_no_refusal() {
    let mut client = client(1);
    client.connect();
    let late = SyncBody::SyncReject {
        rejected: IdSpan::new(OpId::new(PeerId::new(1), 0), 1),
        reason: SyncRejectReason::RoomFull,
        detail: String::new(),
    };
    let handled = client.handle_sync_frame(SyncFrame::new(ROOM, late), 1);
    handled.expect("handled");
    assert_eq!(client.status(), RoomStatus::Refused);

    let mut desk = Desk::with_policy(Members, 1);
    let sid = desk.hub.add_client_of(member(), client);
    desk.pump();
    assert_eq!(desk.client(sid).status(), RoomStatus::Connected);
    assert!(desk.client(sid).join_refusal().is_none());
}

#[test]
fn a_full_room_refuses() {
    let config = RoomConfig::new(ROOM).with_max_peers(1);
    let mut desk = Desk {
        hub: MemorySyncHub::with_policy(config, Members, 1),
        now: 1_000,
    };
    let first = desk.hub.add_client_of(member(), client(1));
    let second = desk.hub.add_client_of(member(), client(2));
    desk.pump();
    assert_eq!(desk.client(first).status(), RoomStatus::Connected);
    assert_eq!(desk.client(second).status(), RoomStatus::Refused);
    let refusal = desk.client(second).join_refusal().expect("refusal");
    assert_eq!(refusal.reason, SyncRejectReason::RoomFull);
}

/// The join of a client that speaks another version: only the first 12 bytes can be relied on.
fn join_in_version(version: u8) -> Vec<u8> {
    let mut join = client(1);
    join.connect();
    let frame = join.pop_sync_outbound().expect("join");
    let mut bytes = frame.encode().expect("encode");
    bytes[0] = version;
    // Whatever that version puts behind the header.
    bytes.truncate(12);
    bytes.extend([0xAB; 9]);
    bytes
}

#[test]
fn a_join_in_another_version_is_answered_in_that_version() {
    for version in [1, SYNC_FRAME_VERSION - 1, SYNC_FRAME_VERSION + 1, u8::MAX] {
        let join = join_in_version(version);
        let error = SyncFrame::decode(&join, 1 << 20).expect_err("another version");
        assert_eq!(error, SyncError::UnsupportedVersion(version));
        let answer =
            SyncFrame::refuse_join(&join, SyncRejectReason::UnsupportedVersion).expect("an answer");
        assert_eq!(answer[0], version, "the client reads its own version");
        let frame = SyncFrame::decode(&answer, 1 << 20).expect("readable in every version");
        assert_eq!(frame.room_id, ROOM);
        let mut waiting = client(1);
        waiting.connect();
        waiting.handle_sync_frame(frame, 1_000).expect("handled");
        assert_eq!(waiting.status(), RoomStatus::Refused);
        let refusal = waiting.join_refusal().expect("refusal");
        assert_eq!(refusal.reason, SyncRejectReason::UnsupportedVersion);
        assert!(!refusal.detail.is_empty());
    }
    // Only a join is answered: anything else could start an endless exchange.
    let mut other = join_in_version(1);
    other[1] = 5;
    assert_eq!(
        SyncFrame::refuse_join(&other, SyncRejectReason::UnsupportedVersion),
        None
    );
    assert_eq!(
        SyncFrame::refuse_join(&other[..11], SyncRejectReason::UnsupportedVersion),
        None
    );
}

#[test]
fn a_room_that_answers_in_another_version_is_noticed() {
    let mut waiting = client(1);
    waiting.connect();
    let leave = SyncBody::LeaveRoom {
        peer_id: PeerId::new(1),
    };
    let mut bytes = SyncFrame::new(ROOM, leave).encode().expect("encode");
    bytes[0] = SYNC_FRAME_VERSION + 1;
    assert_eq!(
        waiting.handle_sync_bytes(&bytes, 1 << 20, 1_000),
        Err(SyncError::UnsupportedVersion(SYNC_FRAME_VERSION + 1))
    );
    assert_eq!(waiting.status(), RoomStatus::Refused);
    // Garbage is not a version.
    let mut waiting = client(1);
    waiting.connect();
    assert!(waiting.handle_sync_bytes(&[], 1 << 20, 1_000).is_err());
    assert_eq!(waiting.status(), RoomStatus::Connecting);
}
