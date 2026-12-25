//! Access that changes while people are connected and writing.

mod common;

use common::people::{Notebook, Rights, person};
use common::{BODY, Desk, RANDOM, ROOM};
use nativeview_sync::{
    MemorySyncHub, NetworkFaults, OutboundChannel, PeerId, PeerRole, PersonId, PresenceTable, Room,
    RoomConfig, RoomHandle, RoomStatus, RoomStorage, SessionId, StateKey, SyncBody, SyncClient, SyncDoc,
    SyncError, SyncFrame, SyncKey, SyncRejectReason, SyncTextKey, TextCommand,
};

fn desk(people: &[&str]) -> (Desk<Notebook>, Rights) {
    let rights = Rights::of(people);
    (Desk::with_policy(Notebook(rights.clone()), 1), rights)
}

fn id(id: &str) -> PersonId {
    PersonId::new(id).expect("id")
}

#[test]
fn nothing_goes_out_after_access_was_taken_away() {
    let (mut desk, rights) = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    let tabs = [
        desk.join_person(&person("bob"), 2),
        desk.join_person(&person("bob"), 3),
    ];
    // A burst is on its way to Bob, and he is typing himself.
    for at in 0..50 {
        desk.insert(ann, at, "x");
        desk.client(ann).flush_local_deltas();
        while let Some(frame) = desk.client(ann).pop_sync_outbound() {
            let now = desk.now;
            desk.hub
                .room_mut()
                .handle_sync_frame(ann, frame, now)
                .expect("delta");
        }
    }
    desk.insert(tabs[0], 0, "sent too late");
    let late = desk.client(tabs[0]).pop_sync_outbound().expect("frame");
    desk.insert(tabs[0], 0, "never sent, ");
    assert!(desk.hub.room().peer_outbox_len(tabs[0]) > 40);

    rights.revoke("bob");
    let gone = desk.hub.room_mut().recheck_access(Some(&id("bob")), 5_000);
    assert_eq!(gone, [(tabs[0], PeerId::new(2)), (tabs[1], PeerId::new(3))]);
    let now = desk.now;
    let refused = desk.hub.room_mut().handle_sync_frame(tabs[0], late, now);
    assert_eq!(refused, Err(SyncError::SessionNotFound(tabs[0])));
    for sid in tabs {
        let mut out = Vec::new();
        desk.hub.room_mut().drain_peer_outbound(sid, &mut out);
        assert_eq!(out.len(), 1, "only the reason");
        assert_eq!(out[0].channel, OutboundChannel::ReliableSync);
        let frame = SyncFrame::decode(&out[0].payload, 1 << 20).expect("frame");
        let SyncBody::SyncReject { reason, .. } = &frame.body else {
            panic!("expected the reason, got {frame:?}");
        };
        assert_eq!(*reason, SyncRejectReason::AccessRevoked);
        desk.client(sid)
            .handle_sync_frame(frame, 5_001)
            .expect("handled");
    }
    desk.insert(ann, 0, "secret ");
    desk.pump();
    let bob = desk.client(tabs[0]);
    assert_eq!(bob.status(), RoomStatus::Refused);
    assert_eq!(bob.presence().active_count(), 0);
    assert_eq!(bob.pending_ack_count(), 2, "what Bob wrote stays with him");
    assert!(!desk.text(tabs[0]).contains("secret"));
    assert!(!desk.room_text().contains("sent"));
    // He does not knock again on his own.
    for _ in 0..5 {
        desk.pump();
        assert!(!desk.client(tabs[0]).has_sync_outbound());
    }
    // With his rights back, his work gets there.
    rights.grant("bob", PeerRole::CrdtPeer);
    desk.client(tabs[0]).connect();
    desk.pump();
    assert_eq!(desk.client(tabs[0]).status(), RoomStatus::Connected);
    assert!(desk.room_text().contains("never sent, sent too late"));
    assert_eq!(desk.text(tabs[0]), desk.room_text());
}

#[test]
fn a_reader_cannot_write_from_the_moment_of_the_change() {
    let (mut desk, rights) = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    let bob = desk.join_person(&person("bob"), 2);
    desk.insert(bob, 0, "before. ");
    desk.pump();
    desk.insert(bob, 8, "on its way");
    rights.grant("bob", PeerRole::ReadOnly);
    let room = desk.hub.room_mut();
    assert!(room.recheck_access(None, 5_000).is_empty());
    assert_eq!(room.principal(bob).expect("bob").role, PeerRole::ReadOnly);
    desk.pump();
    assert_eq!(desk.client(bob).role(), PeerRole::ReadOnly);
    assert_eq!(desk.client(ann).role(), PeerRole::CrdtPeer);
    let lost = &desk.client(bob).rejections()[0];
    assert_eq!(lost.reason, SyncRejectReason::Unauthorized, "Bob is told");
    // He goes on reading.
    desk.insert(ann, 0, "Ann: ");
    desk.pump();
    assert_eq!(desk.text(bob), "Ann: before. ");
    // And writes again without a new connection.
    rights.grant("bob", PeerRole::CrdtPeer);
    desk.hub.room_mut().recheck_access(Some(&id("bob")), 6_000);
    desk.pump();
    assert_eq!(desk.client(bob).role(), PeerRole::CrdtPeer);
    desk.insert(bob, 13, "after.");
    desk.pump();
    assert_eq!(desk.room_text(), "Ann: before. after.");
}

#[test]
fn access_that_ended_while_offline_is_noticed_on_the_way_back() {
    let (mut desk, rights) = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    let bob = desk.join_person(&person("bob"), 2);
    desk.hub.partition(bob);
    desk.insert(bob, 0, "written on the train");
    rights.revoke("bob");
    desk.hub.room_mut().recheck_access(Some(&id("bob")), 5_000);
    desk.insert(ann, 0, "secret");
    desk.pump();
    desk.hub.heal(bob);
    desk.pump();
    let client = desk.client(bob);
    assert_eq!(client.status(), RoomStatus::Refused);
    let refusal = client.join_refusal().expect("refusal");
    assert_eq!(refusal.reason, SyncRejectReason::Unauthorized);
    assert_eq!(client.pending_ack_count(), 1);
    assert_eq!(desk.text(bob), "written on the train");
    assert_eq!(desk.room_text(), "secret");
}

#[test]
fn whoever_is_refused_on_joining_again_is_out() {
    let (mut desk, rights) = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    let bob = desk.join_person(&person("bob"), 2);
    rights.revoke("bob");
    // The connection is the same, only the client starts over.
    desk.client(bob).connect();
    desk.pump();
    assert_eq!(desk.client(bob).status(), RoomStatus::Refused);
    assert!(!desk.hub.room().is_peer_joined(bob));
    desk.insert(ann, 0, "secret");
    desk.pump();
    assert_eq!(desk.text(bob), "");
}

#[test]
fn a_role_that_was_lost_on_the_way_is_said_again() {
    let (mut desk, rights) = desk(&["bob"]);
    let bob = desk.join_person(&person("bob"), 2);
    rights.grant("bob", PeerRole::ReadOnly);
    desk.hub.room_mut().recheck_access(None, 5_000);
    let mut lost = Vec::new();
    desk.hub.room_mut().drain_all_outbound(&mut lost);
    assert_eq!(lost.len(), 1);
    desk.hub.trigger_anti_entropy();
    desk.pump();
    assert_eq!(desk.client(bob).role(), PeerRole::ReadOnly);
}

const TITLE: SyncKey<String> = SyncKey::of("title");

/// A session the server hosts, for example for a browser without scripts.
fn hosted(room: &Room<Notebook>, who: &str, peer: u64) -> RoomHandle {
    let peer = PeerId::new(peer);
    let person = person(who);
    let principal = room
        .admit_hosted(&person, peer, PeerRole::ThinClient)
        .expect("admitted");
    let mut doc = SyncDoc::new(peer);
    doc.set_room_epoch(room.room_epoch());
    let all = room
        .doc()
        .full_delta_since(&nativeview_sync::VersionVector::new());
    doc.apply_delta(&all, 1_000).expect("seed");
    let handle = RoomHandle::from_doc(ROOM, doc, PresenceTable::new(8, 1_000));
    handle.set_in_process_people(person, principal.role, room.people().clone());
    handle
}

#[test]
fn a_session_the_server_hosts_obeys_the_same_rules() {
    let (mut desk, rights) = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    desk.insert(ann, 0, "Ann's text");
    desk.client(ann)
        .set_lww(TITLE.state_key(), &"Plan".to_owned(), 1_500)
        .expect("title");
    // What is typed and deleted before it was sent never reaches the room.
    desk.pump();
    desk.edit(ann, &TextCommand::Delete(5..10));
    desk.pump();
    let gone = desk.room_seq().deletions()[0].chars.clone();

    let handle = hosted(desk.hub.room(), "bob", 50);
    assert_eq!(handle.me().expect("bob").id().as_str(), "bob");
    let commit = |desk: &mut Desk<Notebook>, who: &str| {
        let mut records = Vec::new();
        handle.take_host_records(&mut records);
        let units = handle.units_among(&records);
        let principal =
            desk.hub
                .room()
                .admit_hosted(&person(who), PeerId::new(50), PeerRole::ThinClient);
        let room = desk.hub.room_mut();
        let mut frames = Vec::new();
        let refused =
            room.commit_hosted_records(&principal?, records, units, 2_000, &mut frames)?;
        handle.take_back_refused(room, &refused);
        Ok::<_, SyncError>(refused.len())
    };
    let body = SyncTextKey::of("body");
    assert_eq!(body.state_key(), BODY);

    handle
        .edit_text(body, false, |e| e.insert(5, "!"))
        .expect("edit");
    handle
        .set_lww(TITLE, &"Bob's plan".to_owned())
        .expect("title");
    assert_eq!(commit(&mut desk, "bob").expect("commit"), 0);
    desk.pump();
    assert_eq!(desk.text(ann), "Ann's!");
    let people = desk.client(ann).people();
    let author = people.of_peer(PeerId::new(50)).expect("author");
    assert_eq!(author.id().as_str(), "bob");

    // Not his to bring back.
    handle
        .edit_text(body, false, |e| e.restore(&gone))
        .expect("edit");
    assert_eq!(commit(&mut desk, "bob").expect("commit"), 1);
    assert_eq!(
        handle.with_doc(|d| d.read_text(BODY).expect("text").as_str().to_owned()),
        "Ann's!"
    );
    assert!(!handle.undo_text().is_ok_and(|_| {
        handle.with_doc(|d| d.read_text(BODY).expect("text").as_str() == "Ann's text!")
    }));
    let mut undone = Vec::new();
    handle.take_host_records(&mut undone);

    rights.grant("bob", PeerRole::ReadOnly);
    handle.set_lww(TITLE, &"Mine".to_owned()).expect("title");
    assert_eq!(commit(&mut desk, "bob").expect("commit"), 1);
    let title = |d: &SyncDoc| d.read_lww_str(TITLE.state_key()).map(str::to_owned);
    assert_eq!(handle.with_doc(title).as_deref(), Some("Bob's plan"));
    let why = handle.last_rejected_for_key(TITLE.state_key());
    assert_eq!(why, Some(SyncRejectReason::Unauthorized));

    // Nobody writes under the author id of someone else.
    handle.set_lww(TITLE, &"Forged".to_owned()).expect("title");
    let forged = commit(&mut desk, "ann");
    assert_eq!(
        forged,
        Err(SyncError::Unauthorized(SyncRejectReason::PeerIdTaken))
    );
    rights.revoke("bob");
    let refused = commit(&mut desk, "bob");
    assert_eq!(
        refused,
        Err(SyncError::Unauthorized(SyncRejectReason::Unauthorized))
    );
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// People write, rename themselves, lose and get back access, and the server restarts, all over a
/// network that loses, doubles, and reorders frames.
#[test]
fn everyone_agrees_on_text_and_people_in_the_end() {
    const PEOPLE: [&str; 4] = ["ann", "bob", "cat", "dan"];
    for seed in 1..=60 {
        let mut rng = Rng(seed * 0x9E37_79B9);
        let rights = Rights::of(&PEOPLE);
        let config = RoomConfig::new(ROOM).with_storage(RoomStorage::App);
        let mut desk = Desk {
            hub: MemorySyncHub::with_policy(config, Notebook(rights.clone()), seed),
            now: 1_000,
        };
        let sids: Vec<(SessionId, &str)> = (0..6u64)
            .map(|at| {
                let who = PEOPLE[at as usize % PEOPLE.len()];
                (desk.join_person(&person(who), 1 + at), who)
            })
            .collect();
        desk.hub.set_faults(NetworkFaults {
            drop_sync_percent: 15,
            duplicate_sync_percent: 15,
            reorder_sync: true,
            drop_datagram_percent: 30,
        });
        for step in 0..60u64 {
            let (sid, who) = sids[rng.below(6) as usize];
            match rng.below(10) {
                0..=5 => {
                    let len = desk.text(sid).len() as u64;
                    let at = rng.below(len + 1) as usize;
                    if rng.below(4) == 0 && at < len as usize {
                        desk.edit(sid, &TextCommand::Delete(at..at + 1));
                    } else {
                        desk.insert(sid, at, "ab");
                    }
                }
                6 => {
                    rights.revoke(who);
                    let gone = desk.hub.room_mut().recheck_access(Some(&id(who)), desk.now);
                    for (sid, _) in gone {
                        assert_eq!(desk.hub.room().peer_outbox_len(sid), 0);
                    }
                }
                7 => {
                    let role = [PeerRole::ReadOnly, PeerRole::CrdtPeer][rng.below(2) as usize];
                    rights.grant(who, role);
                    desk.hub.room_mut().recheck_access(Some(&id(who)), desk.now);
                }
                8 => {
                    let renamed = nativeview_sync::Person::new(who, &format!("{who} {step}"));
                    let renamed = renamed.expect("person");
                    desk.hub
                        .room_mut()
                        .describe_person(&renamed, desk.now + step);
                }
                _ => {
                    let saved = desk.hub.room().save().expect("save");
                    let policy = Notebook(rights.clone());
                    let room = Room::restore(config, policy, &saved.bytes, desk.now, &RANDOM).expect("restore");
                    assert_eq!(
                        room.doc().canonical_digest(),
                        desk.hub.room().doc().canonical_digest()
                    );
                    *desk.hub.room_mut() = room;
                    for &(sid, _) in &sids {
                        desk.client(sid).on_transport_lost();
                        desk.client(sid).on_reconnect();
                    }
                }
            }
            desk.now += 1;
            desk.hub
                .pump_until_idle(desk.now, 1 + rng.below(3) as usize)
                .expect("pump");
        }
        desk.hub.set_faults(NetworkFaults::default());
        for who in PEOPLE {
            rights.grant(who, PeerRole::CrdtPeer);
        }
        desk.hub.room_mut().recheck_access(None, desk.now);
        for &(sid, _) in &sids {
            desk.client(sid).on_transport_lost();
            desk.client(sid).on_reconnect();
        }
        for _ in 0..4 {
            desk.pump();
            desk.hub.trigger_anti_entropy();
        }
        let saved = desk.hub.room().save().expect("save");
        desk.hub.room_mut().confirm_saved(&saved.mark);
        desk.pump();
        for &(sid, who) in &sids {
            assert_eq!(
                desk.client(sid).status(),
                RoomStatus::Connected,
                "seed {seed}"
            );
            assert_eq!(desk.client(sid).pending_ack_count(), 0, "seed {seed}");
            assert_eq!(desk.text(sid), desk.room_text(), "seed {seed}");
            let peer = desk.client(sid).peer_id();
            for &(other, _) in &sids {
                let seen = desk.client(other).people().of_peer(peer).cloned();
                let known = desk.hub.room().people().of_peer(peer).cloned();
                assert_eq!(seen, known, "seed {seed}");
                assert_eq!(seen.expect("known").id().as_str(), who, "seed {seed}");
            }
        }
    }
}

#[test]
fn a_saved_room_keeps_what_was_refused_and_goes_on_counting() {
    let rights = Rights::of(&["ann", "bob"]);
    let config = RoomConfig::new(ROOM).with_storage(RoomStorage::App);
    let mut desk = Desk::with_config(config, Notebook(rights.clone()), 1);
    let ann = desk.join_person(&person("ann"), 1);
    let bob = desk.join_person(&person("bob"), 2);
    desk.insert(ann, 0, "kept ");
    let room = desk.hub.room_mut();
    let key = StateKey::of("server");
    let first = room.doc_mut().set_lww(key, &1u32, 1_000).expect("write");
    let before = room.revision();
    desk.pump();
    assert_ne!(desk.hub.room().revision(), before);
    // Bob's edit is refused, but the answer does not reach him before the restart.
    desk.insert(bob, 0, "refused");
    let edit = desk.client(bob).pop_sync_outbound().expect("frame");
    rights.grant("bob", PeerRole::ReadOnly);
    desk.hub.room_mut().recheck_access(None, 2_000);
    let now = desk.now;
    desk.hub
        .room_mut()
        .handle_sync_frame(bob, edit, now)
        .expect("handled");
    let saved = desk.hub.room().save().expect("save");
    let policy = || Notebook(rights.clone());
    *desk.hub.room_mut() = Room::restore(config, policy(), &saved.bytes, 3_000, &RANDOM).expect("restore");
    for sid in [ann, bob] {
        desk.client(sid).on_transport_lost();
        desk.client(sid).on_reconnect();
    }
    desk.pump();
    assert_eq!(desk.text(bob), "kept ");
    assert_eq!(desk.client(bob).rejections().len(), 1);
    let next = desk.hub.room_mut().doc_mut();
    let next = next.set_lww(key, &2u32, 3_000).expect("write");
    assert!(
        next.op_ids().id > first.op_ids().id,
        "numbers are not used twice"
    );

    let saved = saved.bytes;
    let other = RoomConfig::new(nativeview_sync::RoomId::of("other"));
    assert!(Room::restore(other, policy(), &saved, 1, &RANDOM).is_err());
    for len in 0..saved.len() {
        assert!(Room::restore(config, policy(), &saved[..len], 1, &RANDOM).is_err());
    }
    // Damaged bytes may be refused or read as something else, but never bring the server down.
    let mut rng = Rng(7);
    for _ in 0..2_000 {
        let mut damaged = saved.clone();
        let at = rng.below(damaged.len() as u64) as usize;
        damaged[at] ^= 1 << rng.below(8);
        let _ = Room::restore(config, policy(), &damaged, 1, &RANDOM);
    }
}

#[test]
fn a_client_keeps_asking_for_what_it_missed_about_people() {
    let (mut desk, _) = desk(&["ann", "bob"]);
    let ann = desk.join_person(&person("ann"), 1);
    desk.hub.add_client_of(
        person("bob"),
        SyncClient::with_peer_id(ROOM, PeerId::new(2)),
    );
    let bob = SessionId::new(2).expect("session");
    let join = desk.client(bob).pop_sync_outbound().expect("join");
    let from = nativeview_sync::Connection::new(bob, person("bob"), 5);
    desk.hub
        .room_mut()
        .handle_sync_frame(from, join, 2_000)
        .expect("join");
    let mut lost = Vec::new();
    desk.hub.room_mut().drain_peer_outbound(ann, &mut lost);
    assert!(!lost.is_empty(), "Ann misses that Bob came");
    let renamed = nativeview_sync::Person::new("bob", "Bob B.").expect("person");
    desk.hub.room_mut().describe_person(&renamed, 9_000);
    desk.pump();
    let people = desk.client(ann).people();
    let bob = people.of_peer(PeerId::new(2)).expect("Bob after all");
    assert_eq!(bob.name(), "Bob B.");
}
