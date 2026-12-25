#![cfg(not(target_arch = "wasm32"))]
//! Views show who wrote something and who is here, and follow when that changes.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::pump_surface;
use nativeview_abi::SurfaceId;
use nativeview_reactive::create_effect;
use nativeview_sync::{
    Connection, ManualSyncRandom, PeerOwner, PeopleUpdate, PersonRecord, RoomConfig, RoomPolicy,
    SessionId, SyncBody, SyncFrame, SyncRejectReason,
};
use nativeview_sync_view::prelude::*;
use nativeview_view::{Node, ReactiveSurface};

const ROOM: RoomId = RoomId::of("people.view");
const READER: PeerId = PeerId::new(1);
const AUTHOR: PeerId = PeerId::new(2);

/// Everyone reads; nobody writes once `locked`.
struct Lockable {
    locked: bool,
}

impl RoomPolicy for Lockable {
    fn authorize(
        &self,
        _room: RoomId,
        _person: &Person,
        _peer: PeerId,
        requested: PeerRole,
    ) -> Result<PeerRole, SyncRejectReason> {
        Ok(if self.locked {
            PeerRole::ReadOnly
        } else {
            requested
        })
    }
}

fn person(id: &str, name: &str) -> Person {
    Person::new(id, name).expect("person")
}

struct Net {
    room: nativeview_sync::Room<Lockable>,
    reader: RoomHandle,
    from: Connection,
}

impl Net {
    fn pump(&mut self) {
        for _ in 0..4 {
            while let Some(frame) = self.reader.pop_sync_outbound() {
                let _ = self.room.handle_sync_frame(self.from.clone(), frame, 1_000);
            }
            let mut out = Vec::new();
            self.room.drain_all_outbound(&mut out);
            for (sid, packet) in out {
                if sid == self.from.session_id {
                    let frame = SyncFrame::decode(&packet.payload, 1 << 20).expect("frame");
                    self.reader.ingest_sync_frame(frame, 1_000).expect("ingest");
                }
            }
        }
    }
}

#[test]
fn an_author_name_and_the_own_role_follow_the_server() {
    let reader = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(ROOM, READER));
    type Seen = Vec<(Option<String>, PeerRole)>;
    let seen: Rc<RefCell<Seen>> = Rc::default();
    let (mounted, log) = (reader.clone(), Rc::clone(&seen));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RoomProvider::new(mounted, move || {
            let people = use_people();
            let status = use_room_status();
            create_effect(move || {
                let author = people.of_peer(AUTHOR).map(|p| p.name().to_owned());
                log.borrow_mut().push((author, status.role()));
            });
            Node::new()
        })
    });
    let mut frame = 0;
    pump_surface(&mut surface, &mut frame);
    assert_eq!(*seen.borrow(), [(None, PeerRole::CrdtPeer)]);

    let mut net = Net {
        room: nativeview_sync::Room::with_policy(
            RoomConfig::new(ROOM),
            Lockable { locked: false },
            &ManualSyncRandom::new(1),
        )
        .expect("room"),
        from: Connection::new(SessionId::new(1).expect("sid"), person("reader", "Rita"), 1),
        reader,
    };
    net.reader.with_client_mut(|c| c.connect());
    let author = Connection::new(SessionId::new(2).expect("sid"), person("a", "Ann"), 1);
    let join = SyncBody::JoinRoom {
        peer_id: AUTHOR,
        role: PeerRole::CrdtPeer,
        version_vector: Default::default(),
        last_seq: 0,
        room_epoch: 0,
        accept_less: false,
    };
    let joined = net
        .room
        .handle_sync_frame(author, SyncFrame::new(ROOM, join), 1_000);
    joined.expect("join");
    net.pump();
    pump_surface(&mut surface, &mut frame);
    let ann = |role| Some((Some("Ann".to_owned()), role));
    assert_eq!(seen.borrow().last().cloned(), ann(PeerRole::CrdtPeer));
    assert_eq!(net.reader.me(), Some(person("reader", "Rita")));

    assert!(net.room.describe_person(&person("a", "Ann B."), 2_000));
    net.pump();
    pump_surface(&mut surface, &mut frame);
    let name = seen.borrow().last().and_then(|(name, _)| name.clone());
    assert_eq!(name.as_deref(), Some("Ann B."));

    net.room.policy_mut().locked = true;
    net.room.recheck_access(None, 3_000);
    net.pump();
    pump_surface(&mut surface, &mut frame);
    let role = seen.borrow().last().map(|(_, role)| *role);
    assert_eq!(role, Some(PeerRole::ReadOnly));

    // Nothing new, nothing to run again.
    let runs = seen.borrow().len();
    let again = PeopleUpdate {
        since: 99,
        revision: 100,
        persons: vec![PersonRecord {
            person: person("x", "X"),
            as_of_ms: 0,
        }],
        peers: vec![PeerOwner {
            peer: AUTHOR,
            person: 0,
            since_ms: 0,
        }],
    };
    let gap = SyncFrame::new(ROOM, SyncBody::People(again));
    net.reader.ingest_sync_frame(gap, 4_000).expect("ingest");
    pump_surface(&mut surface, &mut frame);
    assert_eq!(
        seen.borrow().len(),
        runs,
        "an update with a gap before it is asked for again"
    );
    assert!(net.reader.pop_sync_outbound().is_some());
}
