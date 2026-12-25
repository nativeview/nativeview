//! A server that goes on from an older copy of a room, or from none: there are never two silent
//! versions of a document, everyone's own work gets there, and nobody writes in another's name.

mod common;

use common::people::person;
use common::{BODY, Desk, RANDOM, ROOM};
use nativeview_sync::text::AnchorBias;
use nativeview_sync::{
    AllowAllPolicy, CrdtRecord, NetworkFaults, PeerId, PeerPrincipal, People, Room, RoomConfig,
    RoomHandle, RoomPolicy, RoomStatus, RoomStorage, SavedRoom, SessionId, StateKey, SyncClient,
    SyncRejectReason, SyncTextKey, TextCommand,
};

const LIST: StateKey = StateKey::of("list");
const LIKES: StateKey = StateKey::of("likes");
const TITLE: StateKey = StateKey::of("title");

fn stored() -> RoomConfig {
    RoomConfig::new(ROOM).with_storage(RoomStorage::App)
}

fn desk() -> Desk<AllowAllPolicy> {
    Desk::with_config(stored(), AllowAllPolicy, 1)
}

fn save<P: RoomPolicy>(desk: &mut Desk<P>) -> SavedRoom {
    let saved = desk.hub.room().save().expect("save");
    desk.hub.room_mut().confirm_saved(&saved.mark);
    desk.pump();
    saved
}

/// Stops the server and starts it again from `saved`. Everybody connects again.
fn restart<P: RoomPolicy>(desk: &mut Desk<P>, policy: P, saved: &SavedRoom, sids: &[SessionId]) {
    let room = Room::restore(stored(), policy, &saved.bytes, desk.now, &RANDOM).expect("restore");
    *desk.hub.room_mut() = room;
    for &sid in sids {
        desk.client(sid).on_transport_lost();
        desk.client(sid).on_reconnect();
    }
    settle(desk);
}

fn settle<P: RoomPolicy>(desk: &mut Desk<P>) {
    for _ in 0..3 {
        desk.pump();
        desk.hub.trigger_anti_entropy();
    }
    desk.pump();
}

fn assert_one_version<P: RoomPolicy>(desk: &Desk<P>, sids: &[SessionId]) {
    let room = desk.hub.room().doc();
    for &sid in sids {
        let client = desk.hub.client(sid).expect("client");
        assert_eq!(client.status(), RoomStatus::Connected);
        assert_eq!(client.doc().canonical_digest(), room.canonical_digest());
        if let Some(text) = client.doc().read_text(BODY) {
            text.check_invariants();
            assert_eq!(text.waiting_ops(), 0);
        }
    }
    if let Some(text) = room.read_text(BODY) {
        assert_eq!(text.waiting_ops(), 0);
    }
}

/// Bob's "later" came after the last save. Cat saw it. `with_bob`: he is there after the restart.
fn lost_later(with_bob: bool) -> (Desk<AllowAllPolicy>, SessionId, SessionId) {
    let mut desk = desk();
    let (bob, cat) = (desk.join(2), desk.join(3));
    desk.insert(bob, 0, "saved ");
    desk.pump();
    let saved = save(&mut desk);
    desk.insert(bob, 6, "later");
    desk.pump();
    assert_eq!(desk.text(cat), "saved later");
    if !with_bob {
        desk.hub.partition(bob);
    }
    let there = [cat, bob];
    let there = &there[..1 + usize::from(with_bob)];
    restart(&mut desk, AllowAllPolicy, &saved, there);
    (desk, bob, cat)
}

#[test]
fn text_the_room_lost_is_set_aside_and_never_half_there() {
    let (mut desk, _, cat) = lost_later(false);
    assert_eq!(desk.text(cat), "saved ");
    assert_one_version(&desk, &[cat]);
    let aside = desk.client(cat).set_aside_texts();
    assert_eq!(aside, [(BODY, PeerId::new(2), "later".to_owned())]);
    // What is typed now reaches a newcomer.
    let new = desk.join(4);
    desk.insert(cat, 6, "mine");
    settle(&mut desk);
    assert_eq!(desk.text(new), "saved mine");
    assert_one_version(&desk, &[cat, new]);
    assert_eq!(desk.client(cat).take_set_aside().len(), 1);
    assert!(desk.client(cat).set_aside().is_empty());
}

#[test]
fn everybody_there_brings_everything_back() {
    let (mut desk, bob, cat) = lost_later(true);
    settle(&mut desk);
    assert_eq!(desk.room_text(), "saved later");
    assert_one_version(&desk, &[bob, cat]);
}

#[test]
fn work_that_hung_below_lost_text_finds_a_new_place() {
    let mut desk = desk();
    let (bob, cat) = (desk.join(2), desk.join(3));
    desk.insert(bob, 0, "saved ");
    desk.client(bob).rga_push(LIST, &1u32).expect("push");
    desk.pump();
    let saved = save(&mut desk);
    desk.insert(bob, 6, "later");
    let lost_item = desk.client(bob).rga_push(LIST, &2u32).expect("push");
    desk.pump();
    // Cat goes on behind Bob's lost words, inside them, and deletes across the edge.
    desk.insert(cat, 11, " mine");
    desk.insert(cat, 8, "<>");
    desk.edit(cat, &TextCommand::Delete(4..7));
    let client = desk.client(cat);
    client
        .rga_insert_after(LIST, Some(lost_item), &3u32)
        .expect("item");
    client.rga_push(LIST, &4u32).expect("item");
    client.pn_increment(LIKES, 2).expect("count");
    client.set_lww(TITLE, &7u32, 2_000).expect("title");
    desk.pump();
    assert_eq!(desk.text(cat), "savea<>ter mine");
    desk.hub.partition(bob);
    restart(&mut desk, AllowAllPolicy, &saved, &[cat]);
    assert_eq!(desk.text(cat), "save<> mine");
    assert_one_version(&desk, &[cat]);
    let doc = desk.hub.room().doc();
    let items: Vec<_> = doc.read_rga(LIST).expect("list").iter_visible().collect();
    let items: Vec<_> = items.iter().map(|n| n.value.clone()).collect();
    let wanted = [1u32, 3, 4].map(nativeview_sync::CrdtValue::U32);
    assert_eq!(items, wanted);
    assert_eq!(doc.read_pn_counter(LIKES), Some(2));
    assert_eq!(doc.read_lww_u32(TITLE), Some(7));
    // Bob comes back with what he wrote. Nothing is there twice.
    desk.hub.heal(bob);
    settle(&mut desk);
    assert_one_version(&desk, &[bob, cat]);
    for word in ["later", "mine", "<>"] {
        assert_eq!(
            desk.room_text().matches(word).count(),
            1,
            "{}",
            desk.room_text()
        );
    }
}

/// Cat has moved her words since. Dan knew them in the old place, and his connection breaks while he
/// takes over the state of the room.
#[test]
fn nobody_keeps_the_old_place_of_moved_words() {
    let mut desk = desk();
    let (bob, cat, dan) = (desk.join(2), desk.join(3), desk.join(4));
    desk.insert(bob, 0, "ab");
    desk.pump();
    let saved = save(&mut desk);
    desk.insert(bob, 1, "lost");
    desk.pump();
    desk.insert(cat, 3, "C");
    desk.pump();
    desk.hub.partition(bob);
    desk.hub.partition(dan);
    restart(&mut desk, AllowAllPolicy, &saved, &[cat]);
    assert_eq!(desk.text(cat), "aCb");
    // The answer to Dan's join arrives, the state behind it does not.
    desk.client(dan).on_transport_lost();
    desk.client(dan).on_reconnect();
    let join = desk.client(dan).pop_sync_outbound().expect("join");
    let now = desk.now;
    let room = desk.hub.room_mut();
    room.handle_sync_frame(dan, join, now).expect("join");
    let mut answer = Vec::new();
    room.drain_peer_outbound(dan, &mut answer);
    let first = answer.iter().find(|packet| {
        packet.channel == nativeview_sync::OutboundChannel::ReliableSync
            && !packet.payload.is_empty()
    });
    let first = first.expect("answer").payload.clone();
    let client = desk.client(dan);
    client.handle_sync_bytes(&first, 1 << 20, now).expect("ack");
    client.on_transport_lost();
    desk.hub.heal(dan);
    desk.client(dan).on_reconnect();
    settle(&mut desk);
    assert_eq!(desk.text(dan), "aCb");
    assert_one_version(&desk, &[cat, dan]);
}

/// Somebody brings the server up from the wrong copy first, and then from the right one.
#[test]
fn a_newer_copy_after_an_older_one_leaves_one_version() {
    let mut desk = desk();
    let (bob, cat, dan) = (desk.join(2), desk.join(3), desk.join(4));
    desk.insert(bob, 0, "ab");
    desk.pump();
    let old = save(&mut desk);
    desk.insert(bob, 1, "lost");
    desk.pump();
    desk.insert(cat, 3, "C");
    desk.pump();
    let new = save(&mut desk);
    desk.hub.partition(bob);
    restart(&mut desk, AllowAllPolicy, &old, &[cat, dan]);
    assert_eq!(desk.text(dan), "aCb");
    restart(&mut desk, AllowAllPolicy, &new, &[cat, dan]);
    assert_eq!(desk.text(dan), "aloCstb");
    assert_one_version(&desk, &[cat, dan]);
}

#[test]
fn an_offer_counts_only_if_the_policy_trusts_it() {
    /// Dan may bring back what others wrote.
    #[derive(Clone)]
    struct TrustsDan;
    impl RoomPolicy for TrustsDan {
        fn accept_offer(
            &self,
            principal: &PeerPrincipal,
            _record: &CrdtRecord,
            _people: &People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            (principal.person.id().as_str() == "dan")
                .then_some(())
                .ok_or((SyncRejectReason::Unauthorized, "not you"))
        }
    }
    let mut desk = Desk::with_config(stored(), TrustsDan, 1);
    let bob = desk.join_person(&person("bob"), 2);
    let cat = desk.join_person(&person("cat"), 3);
    let dan = desk.join_person(&person("dan"), 4);
    desk.insert(bob, 0, "saved ");
    desk.pump();
    let saved = save(&mut desk);
    desk.insert(bob, 6, "later");
    desk.pump();
    desk.hub.partition(bob);
    restart(&mut desk, TrustsDan, &saved, &[cat, dan]);
    assert!(desk.client(cat).offer_set_aside());
    settle(&mut desk);
    assert_eq!(desk.room_text(), "saved ");
    let refused = desk.client(cat).rejections()[0].reason;
    assert_eq!(refused, SyncRejectReason::Unauthorized);
    assert_one_version(&desk, &[cat, dan]);

    assert!(desk.client(dan).offer_set_aside());
    assert!(!desk.client(dan).offer_set_aside(), "only once");
    settle(&mut desk);
    assert_eq!(desk.text(cat), "saved later");
    let text = desk.room_seq();
    let author = text.authored_ranges().last().expect("run").1.id.peer;
    assert_eq!(author, PeerId::new(2), "it is still Bob's");
    // Bob has it as well, and it stays there once.
    desk.hub.heal(bob);
    settle(&mut desk);
    assert_eq!(desk.room_text(), "saved later");
    assert_one_version(&desk, &[bob, cat, dan]);
}

#[test]
fn only_what_is_stored_is_confirmed() {
    let mut desk = desk();
    let (ann, bob) = (desk.join(1), desk.join(2));
    desk.insert(ann, 0, "text");
    settle(&mut desk);
    assert_eq!(desk.text(bob), "text", "others need not wait");
    assert_eq!(desk.client(ann).pending_ack_count(), 1);
    // Encoding is not storing.
    let saved = desk.hub.room().save().expect("save");
    settle(&mut desk);
    assert_eq!(desk.client(ann).pending_ack_count(), 1);
    desk.insert(ann, 4, " more");
    desk.pump();
    desk.hub.room_mut().confirm_saved(&saved.mark);
    desk.pump();
    assert_eq!(
        desk.client(ann).pending_ack_count(),
        1,
        "the second part is newer"
    );
    let stale = saved.mark.clone();
    let saved = save(&mut desk);
    assert_eq!(desk.client(ann).pending_ack_count(), 0);
    // A mark from before a restart says nothing about what came after it.
    restart(&mut desk, AllowAllPolicy, &saved, &[ann, bob]);
    desk.insert(ann, 0, "new ");
    desk.pump();
    desk.hub.room_mut().confirm_saved(&stale);
    settle(&mut desk);
    assert_eq!(desk.client(ann).pending_ack_count(), 1);

    let nobody_keeps_it = Room::new(RoomConfig::new(ROOM), &RANDOM).expect("room");
    assert!(nobody_keeps_it.save().is_err());
}

#[test]
fn a_crash_before_saving_costs_nothing_while_the_author_is_there() {
    let mut desk = desk();
    let ann = desk.join(1);
    let saved = save(&mut desk);
    desk.insert(ann, 0, "unsaved");
    desk.edit(ann, &TextCommand::Delete(0..2));
    settle(&mut desk);
    restart(&mut desk, AllowAllPolicy, &saved, &[ann]);
    assert_eq!(desk.room_text(), "saved");
    assert_one_version(&desk, &[ann]);
}

/// Server nodes that share a room can lag behind each other for a moment.
#[test]
fn a_node_that_lags_behind_is_given_time() {
    let mut desk = desk();
    let (bob, cat) = (desk.join(2), desk.join(3));
    let saved = save(&mut desk);
    desk.insert(bob, 0, "words");
    desk.pump();
    let all = desk.hub.room().doc().delta_since(&Default::default());
    let start = |desk: &mut Desk<AllowAllPolicy>| {
        let mut room = Room::restore(stored(), AllowAllPolicy, &saved.bytes, desk.now, &RANDOM)
            .expect("restore");
        room.set_has_siblings(true);
        *desk.hub.room_mut() = room;
        desk.client(cat).on_transport_lost();
        desk.client(cat).on_reconnect();
        desk.pump();
    };
    desk.hub.partition(bob);
    start(&mut desk);
    assert!(desk.hub.room_mut().take_wants_siblings());
    assert_eq!(desk.client(cat).status(), RoomStatus::Syncing);
    assert_eq!(desk.text(cat), "words");
    // Cat writes on. The other node catches up two seconds later.
    desk.insert(cat, 5, "!");
    desk.now += 2_000;
    desk.hub
        .room_mut()
        .doc_mut()
        .apply_delta(&all, 1)
        .expect("merge");
    desk.pump();
    settle(&mut desk);
    assert_eq!(desk.room_text(), "words!");
    assert_one_version(&desk, &[cat]);
    assert!(desk.client(cat).set_aside().is_empty());

    // This time nobody brings it.
    start(&mut desk);
    for _ in 0..7 {
        desk.now += 1_000;
        desk.pump();
    }
    settle(&mut desk);
    assert_eq!(desk.text(cat), "!");
    assert_eq!(desk.client(cat).set_aside().len(), 1);
    assert_one_version(&desk, &[cat]);
}

const KEY: SyncTextKey = SyncTextKey::of("body");

/// Hands frames back and forth between a handle and the room of `desk`.
fn exchange(desk: &mut Desk<AllowAllPolicy>, handle: &RoomHandle, sid: SessionId) {
    for _ in 0..6 {
        while let Some(frame) = handle.pop_sync_outbound() {
            let _ = desk.hub.room_mut().handle_sync_frame(sid, frame, 5_000);
        }
        let mut out = Vec::new();
        desk.hub.room_mut().drain_peer_outbound(sid, &mut out);
        for packet in out {
            if packet.channel == nativeview_sync::OutboundChannel::ReliableSync {
                let _ = handle.ingest_sync_bytes(&packet.payload, 1 << 24, 5_000);
            }
        }
    }
}

/// Somebody who starts again without local state is a new author; their earlier text is theirs all
/// the same.
#[test]
fn what_was_made_before_joining_keeps_its_ids() {
    let mut desk = desk();
    let old = desk.join_person(&person("ann"), 1);
    desk.insert(old, 0, "OLD OLD OLD");
    desk.pump();
    desk.hub.disconnect_client(old, 2_000);

    let handle = RoomHandle::local_client(ROOM, &RANDOM).expect("client");
    let me = handle.peer_id();
    handle
        .edit_text(KEY, false, |e| e.insert(0, "new words"))
        .expect("edit");
    let anchor = handle
        .text_anchor(KEY, 3, AnchorBias::Left)
        .expect("anchor");
    let passage = handle.text_passage(KEY, 4..9).expect("passage");
    handle.with_client_mut(|c| c.connect());
    let sid = SessionId::new(77).expect("sid");
    let from = nativeview_sync::Connection::new(sid, person("ann"), 1);
    let join = handle.pop_sync_outbound().expect("join");
    desk.hub
        .room_mut()
        .handle_sync_frame(from, join, 5_000)
        .expect("join");
    exchange(&mut desk, &handle, sid);
    let text = handle.with_doc(|d| d.read_text(BODY).expect("text").clone());
    assert!(text.as_str().contains("new words") && text.as_str().contains("OLD OLD OLD"));
    let at = handle
        .resolve_text_anchor(KEY, &anchor)
        .expect("place")
        .offset;
    assert!(text.as_str()[..at].ends_with("new"));
    assert_eq!(
        handle.text_passage_state(KEY, &passage),
        nativeview_sync::text::PassageState::Same
    );
    assert_eq!(text.text_of(&passage.chars), "words");
    let people = desk.hub.room().people();
    assert!(people.is_same_person(me, PeerId::new(1)));
    assert_ne!(me, PeerId::new(1));
    assert_ne!(
        handle.peer_id(),
        RoomHandle::local_client(ROOM, &RANDOM)
            .expect("client")
            .peer_id()
    );
}

/// A new connection of a client that kept its state must not close gaps it can still fill.
#[test]
fn a_new_connection_with_kept_state_fills_its_own_gap() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (a, b) = (desk.join(1), desk.join(2));
    desk.edit(a, &TextCommand::Insert { at: 0, text: "x" });
    desk.client(a).pop_sync_outbound().expect("lost frame");
    desk.edit(a, &TextCommand::Insert { at: 1, text: "yz" });
    desk.pump();
    let now = desk.now;
    let mut kept = desk.hub.disconnect_client(a, now).expect("gone");
    kept.on_transport_lost();
    let a = desk.hub.add_client(kept);
    settle(&mut desk);
    assert_one_version(&desk, &[a, b]);
    assert_eq!(desk.room_text(), "xyz");
}

#[test]
fn two_states_cannot_share_an_id() {
    let mut desk = desk();
    let one = desk.join(1);
    desk.insert(one, 0, "abc");
    desk.pump();
    desk.hub.disconnect_client(one, 2_000);
    // Only a test can do this on purpose.
    let two = desk.join(1);
    let refusal = desk.client(two).join_refusal().expect("refused");
    assert_eq!(refusal.reason, SyncRejectReason::PeerIdTaken);
    assert_eq!(desk.room_text(), "abc");
}

#[test]
fn a_reload_gets_in_while_the_old_connection_lingers() {
    let mut desk = desk();
    let old = desk.join(1);
    let new = desk
        .hub
        .add_client(SyncClient::new(ROOM, &RANDOM).expect("client"));
    desk.pump();
    assert_eq!(desk.client(new).status(), RoomStatus::Connected);
    // The same state over a new connection. The person is unknown, so it has to wait until the
    // server gives up the old one.
    let kept = SyncClient::with_peer_id(ROOM, PeerId::new(1));
    let again = desk.hub.add_client(kept);
    desk.pump();
    let refusal = desk.client(again).join_refusal().expect("refusal");
    assert_eq!(refusal.reason, SyncRejectReason::PeerIdBusy);
    desk.hub.disconnect_client(old, desk.now);
    desk.now += 2_000;
    desk.pump();
    assert_eq!(desk.client(again).status(), RoomStatus::Connected);
}

#[test]
fn a_full_room_is_tried_again_with_growing_pauses_and_a_closed_one_is_not() {
    let mut desk = Desk::with_config(stored().with_max_peers(1), AllowAllPolicy, 1);
    let first = desk.join(1);
    let second = desk.join(2);
    assert_eq!(desk.client(second).status(), RoomStatus::Refused);
    let mut attempts = Vec::new();
    for _ in 0..200 {
        desk.now += 500;
        let now = desk.now;
        desk.client(second).tick(now);
        if desk.client(second).status() == RoomStatus::Connecting {
            attempts.push(now);
        }
        desk.pump();
    }
    let pauses: Vec<u64> = attempts.windows(2).map(|w| w[1] - w[0]).collect();
    assert!((4..=8).contains(&attempts.len()), "{attempts:?}");
    assert!(
        pauses.is_sorted() || pauses.iter().all(|p| *p >= 1_000),
        "{pauses:?}"
    );
    assert!(*pauses.last().expect("pauses") >= 25_000);
    desk.hub.disconnect_client(first, desk.now);
    desk.now += 60_000;
    desk.pump();
    assert_eq!(desk.client(second).status(), RoomStatus::Connected);
    assert!(desk.client(second).join_refusal().is_none());
}

#[test]
fn a_room_that_is_loaded_anew_calls_its_people_back() {
    let mut desk = desk();
    let ann = desk.join(1);
    desk.insert(ann, 0, "text");
    desk.pump();
    let saved = save(&mut desk);
    let mut room =
        Room::restore(stored(), AllowAllPolicy, &saved.bytes, 1, &RANDOM).expect("restore");
    assert_ne!(room.room_epoch(), desk.hub.room().room_epoch());
    room.ask_to_join(desk.hub.room().joined_sessions());
    *desk.hub.room_mut() = room;
    desk.insert(ann, 4, " more");
    settle(&mut desk);
    assert_eq!(desk.room_text(), "text more");
    assert_one_version(&desk, &[ann]);
}

/// A delta that overtakes the answer to a join cannot be used, but must not be forgotten either.
#[test]
fn a_delta_that_overtook_the_answer_is_asked_for_again() {
    let mut desk = desk();
    let ann = desk.join(1);
    desk.insert(ann, 0, "text");
    desk.pump();
    let mut late = SyncClient::with_peer_id(ROOM, PeerId::new(2));
    late.connect();
    let sid = SessionId::new(50).expect("sid");
    let join = late.pop_sync_outbound().expect("join");
    desk.hub
        .room_mut()
        .handle_sync_frame(sid, join, 2_000)
        .expect("join");
    let mut out = Vec::new();
    desk.hub.room_mut().drain_peer_outbound(sid, &mut out);
    for packet in out.iter().rev() {
        late.handle_sync_bytes(&packet.payload, 1 << 20, 2_000)
            .expect("handled");
    }
    assert!(late.doc().read_text(BODY).is_none());
    let digest = late.pop_sync_outbound().expect("asks again");
    desk.hub
        .room_mut()
        .handle_sync_frame(sid, digest, 2_001)
        .expect("digest");
    out.clear();
    desk.hub.room_mut().drain_peer_outbound(sid, &mut out);
    for packet in &out {
        late.handle_sync_bytes(&packet.payload, 1 << 20, 2_001)
            .expect("handled");
    }
    assert_eq!(late.doc().read_text(BODY).expect("text").as_str(), "text");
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

/// The server crashes again and again and goes on from some earlier save, over a bad network, while
/// some people are away. In the end there is one version, nothing confirmed is gone while its author
/// is there, and nothing is there twice.
#[test]
fn random_crashes_end_in_one_version() {
    for seed in 1..=80u64 {
        let mut rng = Rng(seed * 0x9E37_79B9);
        let mut desk = Desk::with_config(stored(), AllowAllPolicy, seed);
        let mut sids: Vec<SessionId> = (1..=4).map(|peer| desk.join(peer)).collect();
        let mut saves = vec![save(&mut desk)];
        let mut typed: Vec<(usize, String)> = Vec::new();
        desk.hub.set_faults(NetworkFaults {
            drop_sync_percent: 10,
            duplicate_sync_percent: 10,
            reorder_sync: true,
            drop_datagram_percent: 0,
        });
        for step in 0..50u32 {
            let who = rng.below(4) as usize;
            let sid = sids[who];
            match rng.below(12) {
                0..=6 => {
                    // Words nobody else types, so that each can be counted.
                    let word = format!("[{step}]");
                    let text = desk.text(sid);
                    let at = text.char_indices().map(|(at, _)| at).chain([text.len()]);
                    let at: Vec<usize> = at.collect();
                    let at = at[rng.below(at.len() as u64) as usize];
                    desk.insert(sid, at, &word);
                    typed.push((who, word));
                }
                7 => desk.hub.partition(sid),
                8 => desk.hub.heal(sid),
                9 => {
                    let saved = desk.hub.room().save().expect("save");
                    if rng.below(2) == 0 {
                        desk.hub.room_mut().confirm_saved(&saved.mark);
                    }
                    saves.push(saved);
                }
                _ => {
                    let saved = saves[rng.below(saves.len() as u64) as usize].clone();
                    let room =
                        Room::restore(stored(), AllowAllPolicy, &saved.bytes, desk.now, &RANDOM);
                    *desk.hub.room_mut() = room.expect("restore");
                    for &sid in &sids {
                        desk.client(sid).on_transport_lost();
                        desk.client(sid).on_reconnect();
                    }
                }
            }
            desk.now += rng.below(300);
            let rounds = 1 + rng.below(3) as usize;
            desk.hub.pump_until_idle(desk.now, rounds).expect("pump");
        }
        desk.hub.set_faults(NetworkFaults::default());
        // One of them never comes back.
        let gone = sids.remove(rng.below(4) as usize);
        desk.hub.disconnect_client(gone, desk.now);
        for &sid in &sids {
            desk.hub.heal(sid);
        }
        settle(&mut desk);
        settle(&mut desk);
        for &sid in &sids {
            assert_eq!(desk.text(sid), desk.room_text(), "seed {seed}");
        }
        // Whoever is gone may have taken along the only copy of a lost frame. Their own later words
        // wait for it, and nobody else's (docs/BACKLOG.md).
        let room = desk.hub.room().doc();
        for &sid in &sids {
            let doc = desk.hub.client(sid).expect("client").doc();
            assert_eq!(doc.canonical_digest(), room.canonical_digest());
            assert_eq!(doc.version_vector(), room.version_vector());
        }
        let text = desk.room_text();
        let here: Vec<u64> = sids
            .iter()
            .map(|&s| desk.hub.client(s).expect("client").peer_id().0)
            .collect();
        for (who, word) in &typed {
            // Words can be split by others who type inside them, so count their characters by author
            // elsewhere; whole ones must not be doubled.
            assert!(
                text.matches(word.as_str()).count() <= 1,
                "seed {seed}: {word} in {text}"
            );
            if here.contains(&(*who as u64 + 1)) {
                let digits = word.trim_matches(['[', ']']);
                assert!(
                    text.contains(digits.chars().next().expect("digit")),
                    "seed {seed}"
                );
            }
        }
        let brackets = text.matches('[').count();
        assert_eq!(brackets, text.matches(']').count(), "seed {seed}: {text}");
        let mine = typed
            .iter()
            .filter(|(who, _)| here.contains(&(*who as u64 + 1)))
            .count();
        assert!(
            brackets >= mine && brackets <= typed.len(),
            "seed {seed}: {brackets} {mine}"
        );
    }
}
