//! Who is behind a peer: the server says so, it stays that way, and everybody gets to know.

mod common;

use common::people::{Notebook, Rights, person};
use common::{BODY, Desk, RANDOM, ROOM};
use nativeview_sync::{
    CrdtRecord, MAX_IDLE_PEERS_PER_PERSON, MAX_PERSON_ID_BYTES, MAX_PERSON_NAME_BYTES, PeerId,
    PeerOwner, PeerPrincipal, People, PeopleUpdate, Person, PersonId, PersonRecord, Room,
    RoomConfig, RoomHandle, RoomPolicy, RoomStatus, SessionId, SyncBody, SyncClient, SyncError,
    SyncFrame, SyncRejectReason, TextCommand,
};

fn desk(people: &[&str]) -> Desk<Notebook> {
    Desk::with_policy(Notebook(Rights::of(people)), 1)
}

fn name_of(desk: &mut Desk<Notebook>, sid: SessionId, peer: u64) -> Option<String> {
    let people = desk.client(sid).people();
    people
        .of_peer(PeerId::new(peer))
        .map(|p| p.name().to_owned())
}

fn reason(desk: &mut Desk<Notebook>, sid: SessionId) -> SyncRejectReason {
    assert_eq!(desk.client(sid).status(), RoomStatus::Refused);
    desk.client(sid).join_refusal().expect("refusal").reason
}

#[test]
fn the_author_of_a_text_is_known_long_after_they_left() {
    let mut desk = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    desk.insert(ann, 0, "by Ann");
    desk.pump();
    desk.hub.disconnect_client(ann, 2_000);
    let bob = desk.join_person(&person("bob"), 2);
    let text = desk.client(bob).doc().read_text(BODY).expect("text");
    let author = text.authored_ranges().next().expect("run").1.id.peer;
    let who = desk.client(bob).people().of_peer(author).expect("author");
    assert_eq!((who.id().as_str(), who.name()), ("ann", "Name of ann"));
    assert_eq!(desk.client(bob).people().of_peer(PeerId::new(77)), None);
}

#[test]
fn nobody_can_pass_as_someone_else_in_presence() {
    let mut desk = desk(&["ann", "mal"]);
    let ann = desk.join_person(&person("ann"), 1);
    let mal = desk.join_person(&person("mal"), 2);
    desk.client(mal)
        .set_presence_meta(b"Name of ann")
        .expect("meta");
    desk.client(mal).set_cursor(1.0, 2.0);
    desk.now += 100;
    desk.hub.tick_presence(desk.now).expect("tick");
    let (_, claim) = desk
        .hub
        .client(ann)
        .expect("ann")
        .presence()
        .get(PeerId::new(2))
        .expect("present");
    assert_eq!(claim, b"Name of ann");
    assert_eq!(name_of(&mut desk, ann, 2).as_deref(), Some("Name of mal"));

    // Frames only the room may send change nothing when a client sends them.
    let forged = PeopleUpdate {
        since: 0,
        revision: 99,
        persons: vec![PersonRecord {
            person: person("ann"),
            as_of_ms: u64::MAX,
        }],
        peers: vec![PeerOwner {
            peer: PeerId::new(2),
            person: 0,
            since_ms: 0,
        }],
    };
    let frame = SyncFrame::new(ROOM, SyncBody::People(forged));
    let _ = desk.hub.room_mut().handle_sync_frame(mal, frame, desk.now);
    desk.pump();
    assert_eq!(name_of(&mut desk, ann, 2).as_deref(), Some("Name of mal"));
}

#[test]
fn a_peer_belongs_to_its_person_for_good() {
    let mut desk = desk(&["ann", "mal", ""]);
    let ann = desk.join_person(&person("ann"), 1);
    for (step, thief) in [person("mal"), Person::anonymous()].iter().enumerate() {
        // While Ann is here, and after she left without having written anything.
        let early = desk.join_person(thief, 1);
        assert_eq!(reason(&mut desk, early), SyncRejectReason::PeerIdTaken);
        if step == 1 {
            desk.hub.disconnect_client(ann, 2_000);
            let late = desk.join_person(thief, 1);
            assert_eq!(reason(&mut desk, late), SyncRejectReason::PeerIdTaken);
        } else {
            assert_eq!(desk.client(ann).status(), RoomStatus::Connected);
        }
    }
    // The other way round: nobody takes over what an unknown person wrote.
    let stranger = desk.join_person(&Person::anonymous(), 5);
    desk.insert(stranger, 0, "?");
    desk.pump();
    desk.hub.disconnect_client(stranger, 2_100);
    let claim = desk.join_person(&person("mal"), 5);
    assert_eq!(reason(&mut desk, claim), SyncRejectReason::PeerIdTaken);
    // Another peer id works, and Ann gets hers back.
    let other = desk.join_person(&person("mal"), 6);
    assert_eq!(desk.client(other).status(), RoomStatus::Connected);
    let back = desk.join_person(&person("ann"), 1);
    assert_eq!(desk.client(back).status(), RoomStatus::Connected);
}

#[test]
fn a_restart_between_joining_and_writing_changes_nothing() {
    let rights = Rights::of(&["ann", "mal"]);
    let config = RoomConfig::new(ROOM).with_storage(nativeview_sync::RoomStorage::App);
    let mut desk = Desk::with_config(config, Notebook(rights.clone()), 1);
    let ann = desk.join_person(&person("ann"), 1);
    let saved = desk.hub.room().save().expect("save");
    let client = desk.hub.disconnect_client(ann, 2_000).expect("client");

    *desk.hub.room_mut() = Room::restore(config, Notebook(rights), &saved.bytes, 2_100, &RANDOM).expect("restore");
    let mal = desk.join_person(&person("mal"), 1);
    assert_eq!(reason(&mut desk, mal), SyncRejectReason::PeerIdTaken);
    let mut client = client;
    client.on_transport_lost();
    let ann = desk.hub.add_client_of(person("ann"), client);
    desk.insert(ann, 0, "after the restart");
    desk.pump();
    assert_eq!(desk.room_text(), "after the restart");
    let owner = desk.hub.room().people().of_peer(PeerId::new(1));
    assert_eq!(owner.expect("owner").id().as_str(), "ann");
}

#[test]
fn a_person_with_two_tabs_is_one_person_with_two_cursors() {
    let mut desk = desk(&["ann", "bob"]);
    let bob = desk.join_person(&person("bob"), 9);
    let tabs = [(1, 10.0), (2, 20.0)];
    for (peer, x) in tabs {
        let sid = desk.join_person(&person("ann"), peer);
        desk.client(sid).set_cursor(x, 0.0);
    }
    desk.client(bob).set_cursor(0.0, 0.0);
    desk.now += 100;
    desk.hub.tick_presence(desk.now).expect("tick");
    let client = desk.hub.disconnect_client(bob, desk.now).expect("client");
    let room = RoomHandle::from_client(client);
    room.set_local_cursor(0.0, 0.0);
    let present = room.present_people();
    assert_eq!(present.len(), 1, "Bob did not register his own presence");
    assert_eq!(present[0].peers, [PeerId::new(1), PeerId::new(2)]);
    let ann = present[0].person.as_ref().expect("known");
    assert_eq!(ann.id().as_str(), "ann");
    let cursors = room.remote_cursors();
    assert_eq!(
        cursors.iter().map(|c| c.x).collect::<Vec<_>>(),
        [10.0, 20.0]
    );
    assert_eq!(room.me().expect("me").id().as_str(), "bob");
    let meta = room.peers_meta::<String>();
    assert!(meta.iter().all(|m| m.person.as_ref() == Some(ann)));

    room.set_local_meta(&"typing".to_owned()).expect("meta");
    let present = room.present_people();
    assert_eq!(present.len(), 2);
    assert!(present[0].is_self && !present[1].is_self);
}

#[test]
fn people_with_the_same_name_stay_two_people() {
    let mut desk = desk(&["a1", "a2"]);
    let same = |id| Person::new(id, "Alex Smith").expect("person");
    let one = desk.join_person(&same("a1"), 1);
    desk.join_person(&same("a2"), 2);
    let people = desk.client(one).people();
    assert!(!people.is_same_person(PeerId::new(1), PeerId::new(2)));
    assert_eq!(people.iter().count(), 2);
    assert_ne!(
        people.of_peer(PeerId::new(1)),
        people.of_peer(PeerId::new(2))
    );
    // Unknown people are never "the same".
    let mut desk = Desk::with_policy(nativeview_sync::AllowAllPolicy, 1);
    let sid = desk.join(1);
    desk.join(2);
    let people = desk.client(sid).people();
    assert!(!people.is_same_person(PeerId::new(1), PeerId::new(2)));
}

#[test]
fn a_new_name_reaches_everyone_and_an_old_one_does_not_come_back() {
    let mut desk = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    desk.insert(ann, 0, "text");
    desk.pump();
    desk.hub.disconnect_client(ann, 2_000);
    let bob = desk.join_person(&person("bob"), 2);
    let renamed = Person::new("ann", "Ann B.").expect("person");
    let room = desk.hub.room_mut();
    assert!(room.describe_person(&renamed, 5_000));
    assert!(!room.describe_person(&renamed, 5_001), "nothing changed");
    assert!(!room.describe_person(&person("nobody"), 5_000), "not here");
    desk.pump();
    assert_eq!(name_of(&mut desk, bob, 1).as_deref(), Some("Ann B."));
    // A connection from before the change still carries the old name.
    let old = desk.join_person(&person("ann"), 3);
    assert_eq!(name_of(&mut desk, bob, 3).as_deref(), Some("Ann B."));
    assert_eq!(name_of(&mut desk, old, 1).as_deref(), Some("Ann B."));
    let principal = desk.hub.room().principal(old).expect("principal");
    assert_eq!(principal.person.name(), "Ann B.");
}

#[test]
fn visitors_who_never_wrote_do_not_make_the_room_heavier() {
    let mut desk = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    desk.insert(ann, 0, "text");
    desk.pump();
    desk.hub.disconnect_client(ann, 2_000);
    for visit in 0..MAX_IDLE_PEERS_PER_PERSON as u64 + 20 {
        let sid = desk.join_person(&person("ann"), 1_000 + visit);
        desk.hub.disconnect_client(sid, 2_000);
    }
    let ann_id = PersonId::new("ann").expect("id");
    let known = desk.hub.room().people().peers_of(&ann_id).count();
    assert_eq!(known, MAX_IDLE_PEERS_PER_PERSON + 1);
    let room = desk.hub.room().people();
    assert!(room.of_peer(PeerId::new(1)).is_some(), "authors stay");
    assert!(
        room.of_peer(PeerId::new(1_000)).is_none(),
        "the oldest visit goes"
    );
    // Clients hear about authors and those who are here.
    let bob = desk.join_person(&person("bob"), 2);
    let seen = desk.client(bob).people();
    assert_eq!(seen.peers_of(&ann_id).collect::<Vec<_>>(), [PeerId::new(1)]);
}

#[test]
fn a_visitor_who_comes_back_is_known_to_those_who_came_in_between() {
    let mut desk = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    desk.hub.disconnect_client(ann, 2_000);
    let bob = desk.join_person(&person("bob"), 2);
    assert_eq!(name_of(&mut desk, bob, 1), None);
    desk.join_person(&person("ann"), 1);
    assert_eq!(name_of(&mut desk, bob, 1).as_deref(), Some("Name of ann"));
}

#[test]
fn a_person_can_undo_in_one_tab_what_they_deleted_in_another() {
    let mut desk = desk(&["ann", "bob"]);
    let first = desk.join_person(&person("ann"), 1);
    let second = desk.join_person(&person("ann"), 2);
    let bob = desk.join_person(&person("bob"), 3);
    desk.insert(first, 0, "one two");
    desk.pump();
    desk.edit(first, &TextCommand::Delete(3..7));
    desk.pump();
    let gone = desk.room_seq().deletions()[0].chars.clone();
    desk.edit(bob, &TextCommand::Restore(&gone));
    desk.pump();
    assert_eq!(
        (desk.text(bob), desk.room_text()),
        ("one".into(), "one".into())
    );
    let refused = desk.client(bob).rejections()[0].reason;
    assert_eq!(refused, SyncRejectReason::ConflictRejected);
    desk.edit(second, &TextCommand::Restore(&gone));
    desk.pump();
    for sid in [first, second, bob] {
        assert_eq!(desk.text(sid), "one two");
    }
}

/// Everyone may change what they made, on any of their devices, and nothing else.
struct OwnWorkOnly;

impl RoomPolicy for OwnWorkOnly {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        record: &CrdtRecord,
        people: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let CrdtRecord::Text { op, .. } = record else {
            return Ok(());
        };
        if op.concerns_others(|peer| people.is_same_person(peer, principal.peer_id)) {
            return Err((SyncRejectReason::Unauthorized, "not yours"));
        }
        Ok(())
    }
}

#[test]
fn own_text_is_not_foreign_on_a_second_device() {
    let mut desk = Desk::with_policy(OwnWorkOnly, 1);
    let phone = desk.join_person(&person("ann"), 1);
    let laptop = desk.join_person(&person("ann"), 2);
    let bob = desk.join_person(&person("bob"), 3);
    desk.insert(phone, 0, "one two");
    desk.pump();
    desk.edit(bob, &TextCommand::Delete(0..3));
    desk.pump();
    assert_eq!(
        (desk.text(bob), desk.room_text()),
        ("one two".into(), "one two".into())
    );
    desk.edit(laptop, &TextCommand::Delete(3..7));
    desk.pump();
    for sid in [phone, laptop, bob] {
        assert_eq!(desk.text(sid), "one");
    }
}

#[test]
fn a_connection_that_lingers_does_not_lock_its_person_out() {
    let mut desk = desk(&["ann", ""]);
    let old = desk.join_person(&person("ann"), 1);
    // The network broke off and the server has not noticed yet.
    let new = desk.join_person(&person("ann"), 1);
    assert_eq!(desk.client(new).status(), RoomStatus::Connected);
    assert_eq!(reason(&mut desk, old), SyncRejectReason::PeerIdTaken);
    assert_eq!(desk.hub.room().peer_count(), 1);
    // The old one goes for good; that must not touch the new one.
    desk.hub.disconnect_client(old, 3_000);
    desk.insert(new, 0, "still here");
    desk.pump();
    assert_eq!(desk.room_text(), "still here");
    // Two unknown people can be two people.
    let first = desk.join_person(&Person::anonymous(), 5);
    let second = desk.join_person(&Person::anonymous(), 5);
    assert_eq!(desk.client(first).status(), RoomStatus::Connected);
    assert_eq!(reason(&mut desk, second), SyncRejectReason::PeerIdBusy);
}

#[test]
fn people_have_bounds() {
    assert!(Person::new("", "nobody").is_err());
    assert!(PersonId::new(&"x".repeat(MAX_PERSON_ID_BYTES + 1)).is_err());
    let long = Person::new("id", &"ä".repeat(MAX_PERSON_NAME_BYTES)).expect("cut");
    assert_eq!(long.name().len(), MAX_PERSON_NAME_BYTES);
    assert!(Person::anonymous().is_anonymous());
    assert!(!long.is_anonymous());
}

fn update(persons: &[(&str, &str, u64)], peers: &[(u64, u32, u64)]) -> PeopleUpdate {
    PeopleUpdate {
        since: 3,
        revision: 9,
        persons: persons
            .iter()
            .map(|&(id, name, as_of_ms)| PersonRecord {
                person: Person::new(id, name)
                    .and_then(|p| p.with_image("https://example.org/a.png"))
                    .expect("person"),
                as_of_ms,
            })
            .collect(),
        peers: peers
            .iter()
            .map(|&(peer, person, since_ms)| PeerOwner {
                peer: PeerId::new(peer),
                person,
                since_ms,
            })
            .collect(),
    }
}

#[test]
fn a_people_frame_is_read_as_written_and_nothing_else_is() {
    let frame = |update| SyncFrame::new(ROOM, SyncBody::People(update));
    let good = frame(update(
        &[("a", "Ann", 5), ("b", "", 0)],
        &[(1, 0, 7), (2, 1, 8)],
    ));
    let bytes = good.encode().expect("encode");
    assert_eq!(SyncFrame::decode(&bytes, 1 << 20), Ok(good));
    for len in 0..bytes.len() {
        assert!(SyncFrame::decode(&bytes[..len], 1 << 20).is_err());
    }
    let dangling = frame(update(&[("a", "Ann", 5)], &[(1, 1, 7)]));
    let bytes = dangling.encode().expect("encode");
    let refused = SyncFrame::decode(&bytes, 1 << 20);
    assert!(matches!(refused, Err(SyncError::InvalidValue(_))));
}

#[test]
fn server_nodes_agree_on_people_whatever_the_order() {
    // Both nodes gave peer 1 away while they could not reach each other.
    let updates = [
        update(&[("a", "Ann", 5)], &[(1, 0, 70)]),
        update(
            &[("b", "Bob", 5), ("a", "Ann C.", 9)],
            &[(1, 0, 60), (2, 1, 10)],
        ),
        update(&[("a", "Ann B.", 9)], &[(2, 0, 10)]),
    ];
    for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2], [0, 2, 1]] {
        let mut room = Room::new(RoomConfig::new(ROOM), &RANDOM).expect("room");
        for at in order.into_iter().chain(order) {
            room.merge_people(&updates[at], 1_000);
        }
        let owner = |peer| {
            let person = room.people().of_peer(PeerId::new(peer)).expect("owner");
            (person.id().as_str().to_owned(), person.name().to_owned())
        };
        assert_eq!(
            owner(1),
            ("b".into(), "Bob".into()),
            "the earlier one keeps it"
        );
        assert_eq!(owner(2), ("a".into(), "Ann C.".into()));
    }
}

#[test]
fn whoever_loses_a_peer_to_another_node_has_to_go() {
    let mut desk = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    let bob = desk.join_person(&person("bob"), 2);
    let earlier = update(&[("cat", "Cat", 1)], &[(1, 0, 1)]);
    let gone = desk.hub.room_mut().merge_people(&earlier, 3_000);
    assert_eq!(gone, [(ann, PeerId::new(1))]);
    desk.pump();
    assert_eq!(reason(&mut desk, ann), SyncRejectReason::PeerIdTaken);
    assert_eq!(name_of(&mut desk, bob, 1).as_deref(), Some("Cat"));
}

#[test]
fn an_own_peer_is_known_before_the_first_word() {
    let mut desk = desk(&["ann"]);
    let ann = desk.join_person(&person("ann"), 1);
    assert_eq!(name_of(&mut desk, ann, 1).as_deref(), Some("Name of ann"));
    let offline = SyncClient::with_peer_id(ROOM, PeerId::new(4));
    assert!(RoomHandle::from_client(offline).me().is_none());
}
