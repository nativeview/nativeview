//! What a user does in one go reaches everybody as a whole, or nobody.

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use common::{BODY, Desk, RANDOM, ROOM};
use nativeview_sync::{
    AllowAllPolicy, CrdtRecord, CrdtValue, MAX_UNIT_BYTES, NetworkFaults, NvCrdtDelta, OpId,
    PeerId, PeerPrincipal, PeerRole, People, PresenceTable, Room, RoomConfig, RoomHandle,
    RoomPolicy, RoomStorage, SessionId, StateKey, SyncBody, SyncClient, SyncDoc, SyncError,
    SyncFrame, SyncListKey, SyncRejectReason, TextCommand, Unit, VersionVector,
};

const TODO: StateKey = StateKey::of("todo");
const DONE: StateKey = StateKey::of("done");
const COUNT: StateKey = StateKey::of("count");

fn items(doc: &SyncDoc, key: StateKey) -> Vec<u64> {
    let list = doc.read_rga(key).into_iter().flat_map(|l| l.iter_visible());
    let number = |value: &CrdtValue| match value {
        CrdtValue::U64(n) => Some(*n),
        _ => None,
    };
    list.map(|node| number(&node.value).expect("a number"))
        .collect()
}

fn unit<R>(
    client: &mut SyncClient,
    act: impl FnOnce(&mut SyncClient) -> Result<R, SyncError>,
) -> Result<R, SyncError> {
    client.unit(5_000, act)
}

/// Takes the card out of one list and puts it into the other.
fn move_card(client: &mut SyncClient, card: OpId, value: u64) -> Result<OpId, SyncError> {
    unit(client, |client| {
        client.rga_delete(TODO, card)?;
        client.pn_increment(COUNT, 1)?;
        client.rga_push(DONE, &value)
    })
}

/// Nothing is put into DONE while `0`. Everything else is allowed.
#[derive(Clone, Default)]
struct Closed(Arc<AtomicU64>);

impl RoomPolicy for Closed {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        _doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let closed = self.0.load(Ordering::Relaxed) == 0;
        match record {
            CrdtRecord::RgaInsert { list_id, .. } if closed && *list_id == DONE.raw() => {
                Err((SyncRejectReason::Unauthorized, "closed"))
            }
            _ => Ok(()),
        }
    }
}

fn same<P: RoomPolicy>(desk: &Desk<P>, sids: &[SessionId]) {
    let room = desk.hub.room().doc();
    for &sid in sids {
        let doc = desk.hub.client(sid).expect("client").doc();
        assert_eq!(doc.canonical_digest(), room.canonical_digest());
        assert_eq!(doc.version_vector(), room.version_vector());
    }
}

fn settle<P: RoomPolicy>(desk: &mut Desk<P>) {
    for _ in 0..4 {
        desk.pump();
        desk.hub.trigger_anti_entropy();
    }
    desk.pump();
}

#[test]
fn one_refused_record_takes_the_whole_unit_back() {
    let door = Closed::default();
    let mut desk = Desk::with_policy(door.clone(), 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    let card = desk.client(ann).rga_push(TODO, &7u64).expect("card");
    desk.pump();
    move_card(desk.client(ann), card, 7).expect("move");
    assert_eq!(items(desk.client(ann).doc(), DONE), [7]);
    settle(&mut desk);
    for sid in [ann, bob] {
        assert_eq!(items(desk.client(sid).doc(), TODO), [7]);
        assert_eq!(items(desk.client(sid).doc(), DONE), []);
        let count = desk.client(sid).doc().read_pn_counter(COUNT);
        assert_eq!(count.unwrap_or(0), 0);
    }
    same(&desk, &[ann, bob]);
    let refusals = desk.client(ann).rejections().to_vec();
    assert_eq!(refusals.len(), 1, "one verdict");
    assert_eq!(refusals[0].ops.len, 3);

    door.0.store(1, Ordering::Relaxed);
    move_card(desk.client(ann), card, 7).expect("move");
    settle(&mut desk);
    let late = desk.join(3);
    for sid in [ann, bob, late] {
        assert_eq!(items(desk.client(sid).doc(), TODO), []);
        assert_eq!(items(desk.client(sid).doc(), DONE), [7]);
    }
    same(&desk, &[ann, bob, late]);
    let last = desk.client(late).doc().version_vector().get(PeerId::new(1));
    let id = OpId::new(PeerId::new(1), last);
    let whole = desk
        .client(late)
        .doc()
        .unit_of(id)
        .expect("everybody knows the unit");
    assert_eq!(whole.ids.len, 3);
}

/// A rule about how records belong together.
struct CardsMove;

impl RoomPolicy for CardsMove {
    fn validate_unit(
        &self,
        _: &PeerPrincipal,
        doc: &SyncDoc,
        records: &[CrdtRecord],
        _: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let gone = records.iter().find_map(|record| match record {
            CrdtRecord::RgaDelete { target_id, .. } => Some(*target_id),
            _ => None,
        });
        let Some(gone) = gone else {
            return Ok(());
        };
        let card = doc.read_rga(TODO).and_then(|list| list.get(gone));
        let returns = records.iter().any(|record| {
            matches!(record, CrdtRecord::RgaInsert { value, .. }
                if card.is_some_and(|card| card.value == *value))
        });
        returns
            .then_some(())
            .ok_or((SyncRejectReason::ConflictRejected, "a card got lost"))
    }
}

#[test]
fn a_rule_sees_what_belongs_together_and_the_document_before_it() {
    let mut desk = Desk::with_policy(CardsMove, 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    let one = desk.client(ann).rga_push(TODO, &1u64).expect("card");
    let two = desk.client(ann).rga_push(TODO, &2u64).expect("card");
    desk.pump();
    desk.client(ann).rga_delete(TODO, one).expect("alone");
    settle(&mut desk);
    assert_eq!(items(desk.client(ann).doc(), TODO), [1, 2]);
    move_card(desk.client(ann), one, 9).expect("another value");
    settle(&mut desk);
    assert_eq!(items(desk.client(ann).doc(), TODO), [1, 2]);
    move_card(desk.client(ann), two, 2).expect("move");
    settle(&mut desk);
    assert_eq!(items(desk.client(bob).doc(), TODO), [1]);
    assert_eq!(items(desk.client(bob).doc(), DONE), [2]);
    same(&desk, &[ann, bob]);
}

#[test]
fn a_document_that_cannot_take_one_record_takes_none() {
    let config = RoomConfig::new(ROOM).with_max_slots(2);
    let mut desk = Desk::with_config(config, AllowAllPolicy, 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    desk.client(bob).set_lww(COUNT, &1u64, 1_000).expect("set");
    desk.pump();
    // There is room for one more slot, and this needs two.
    unit(desk.client(ann), |client| {
        client.set_lww(COUNT, &5u64, 2_000)?;
        client.rga_push(TODO, &1u64)?;
        client.rga_push(DONE, &1u64)
    })
    .expect("unit");
    settle(&mut desk);
    for sid in [ann, bob] {
        assert_eq!(desk.client(sid).doc().read_lww_u64(COUNT), Some(1));
        assert_eq!(items(desk.client(sid).doc(), TODO), []);
    }
    same(&desk, &[ann, bob]);
    let refusal = &desk.client(ann).rejections()[0];
    assert_eq!(refusal.reason, SyncRejectReason::RateLimited);
}

#[test]
fn a_reader_changes_nothing_in_whatever_form() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (ann, eve) = (desk.join(1), desk.join_as(2, PeerRole::ReadOnly));
    let card = desk.client(ann).rga_push(TODO, &7u64).expect("card");
    desk.insert(ann, 0, "words");
    desk.pump();
    let before = desk.hub.room().doc().canonical_digest();
    move_card(desk.client(eve), card, 7).expect("local");
    unit(desk.client(eve), |client| {
        client.edit_text(BODY, &TextCommand::Delete(0..5), 1_000)?;
        client.edit_text(BODY, &TextCommand::Insert { at: 0, text: "x" }, 1_000)
    })
    .expect("local");
    settle(&mut desk);
    assert_eq!(desk.hub.room().doc().canonical_digest(), before);
    same(&desk, &[ann, eve]);
}

#[test]
fn a_failed_unit_leaves_nothing_behind() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    let card = desk.client(ann).rga_push(TODO, &7u64).expect("card");
    desk.insert(ann, 0, "words");
    desk.pump();
    for online in [true, false] {
        if !online {
            desk.hub.partition(ann);
            desk.client(ann).on_transport_lost();
        }
        let before = desk.client(ann).doc().canonical_digest();
        let failed = unit(desk.client(ann), |client| {
            client.rga_delete(TODO, card)?;
            client.edit_text(BODY, &TextCommand::Insert { at: 5, text: "!" }, 1_000)?;
            client.edit_text(BODY, &TextCommand::Insert { at: 6, text: "?" }, 1_000)?;
            client.edit_text(BODY, &TextCommand::Delete(2..6), 1_000)?;
            client.edit_text(BODY, &TextCommand::Delete(90..91), 1_000)
        });
        assert!(failed.is_err());
        assert_eq!(desk.client(ann).doc().canonical_digest(), before);
        let seq = desk
            .client(ann)
            .doc()
            .read_text(BODY)
            .expect("text")
            .clone();
        seq.check_invariants();
        // What comes next arrives, so nobody waits for what never came.
        desk.insert(ann, 5, ".");
        desk.hub.heal(ann);
        if !online {
            desk.client(ann).on_reconnect();
        }
        settle(&mut desk);
        assert_eq!(desk.text(bob), desk.text(ann));
        same(&desk, &[ann, bob]);
        assert_eq!(desk.client(ann).pending_ack_count(), 0);
    }
    assert_eq!(desk.text(bob), "words..");
}

#[test]
fn a_unit_inside_another_belongs_to_it() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let ann = desk.join(1);
    let failed = unit(desk.client(ann), |client| {
        client.unit(1, |client| client.rga_push(TODO, &1u64))?;
        client.rga_push(TODO, &2u64)?;
        Err::<(), _>(SyncError::InvalidValue("no"))
    });
    assert!(failed.is_err());
    assert_eq!(items(desk.client(ann).doc(), TODO), []);
}

/// Sixty pages are nothing special. What does not fit says so, and is not half there.
#[test]
fn long_texts_are_one_unit_and_there_is_a_limit() {
    let page = "Lorem ipsum dolor sit amet, consetetur sadipscing elitr. ".repeat(53);
    assert!(page.len() > 3_000);
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    let paste = |client: &mut SyncClient, pages: usize| {
        unit(client, |client| {
            for paragraph in 0..pages as u64 * 10 {
                let key = StateKey(1_000 + paragraph);
                client.rga_push(TODO, &paragraph)?;
                let text = &page[..page.len() / 10];
                client.edit_text(key, &TextCommand::Insert { at: 0, text }, 1_000)?;
            }
            Ok(())
        })
    };
    paste(desk.client(ann), 60).expect("sixty pages");
    let frame = desk.client(ann).pop_sync_outbound().expect("frame");
    println!("60 pages: {} bytes", frame.encode().expect("encode").len());
    desk.client(ann).requeue_sync_outbound_front(frame);
    settle(&mut desk);
    assert_eq!(items(desk.client(bob).doc(), TODO).len(), 600);
    same(&desk, &[ann, bob]);
    let before = desk.client(ann).doc().canonical_digest();
    let refused = paste(desk.client(ann), 1_500);
    assert!(
        matches!(refused, Err(SyncError::PayloadTooLarge { kind: "unit", max, .. })
            if max == MAX_UNIT_BYTES),
        "{refused:?}"
    );
    assert_eq!(desk.client(ann).doc().canonical_digest(), before);
    settle(&mut desk);
    same(&desk, &[ann, bob]);
}

/// Typing right after a unit continues its text, and a catch-up sends both in one run.
#[test]
fn typing_on_after_a_unit_does_not_join_it() {
    let door = Closed::default();
    let mut desk = Desk::with_policy(door, 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    desk.hub.partition(ann);
    desk.client(ann).on_transport_lost();
    desk.insert(ann, 0, "a");
    unit(desk.client(ann), |client| {
        client.edit_text(
            BODY,
            &TextCommand::Insert {
                at: 1,
                text: "refused",
            },
            1,
        )?;
        client.rga_push(DONE, &1u64)
    })
    .expect("unit");
    unit(desk.client(ann), |client| {
        client.rga_push(TODO, &1u64)?;
        client.edit_text(BODY, &TextCommand::Insert { at: 8, text: "bc" }, 1)
    })
    .expect("unit");
    desk.insert(ann, 10, "d");
    desk.hub.heal(ann);
    desk.client(ann).on_reconnect();
    settle(&mut desk);
    assert_eq!(desk.text(bob), "abcd");
    assert_eq!(items(desk.client(bob).doc(), TODO), [1]);
    same(&desk, &[ann, bob]);
}

/// Entries behind a refused one stay where their author put them.
#[test]
fn an_entry_behind_a_refused_one_keeps_its_place() {
    /// Refuses the number 13.
    struct Superstitious;
    impl RoomPolicy for Superstitious {
        fn validate_record(
            &self,
            _: &PeerPrincipal,
            _doc: &nativeview_sync::SyncDoc,
            record: &CrdtRecord,
            _: &People,
        ) -> Result<(), (SyncRejectReason, &'static str)> {
            match record {
                CrdtRecord::RgaInsert { value, .. } if *value == CrdtValue::U64(13) => {
                    Err((SyncRejectReason::ConflictRejected, "no"))
                }
                _ => Ok(()),
            }
        }
    }
    for together in [false, true] {
        let mut desk = Desk::with_policy(Superstitious, 1);
        let (ann, bob) = (desk.join(1), desk.join(2));
        for n in [1u64, 2, 9] {
            desk.client(ann).rga_push(TODO, &n).expect("push");
        }
        desk.pump();
        // Two refused ones in a row, and what comes behind them, all on the way at once.
        let mut after = items_ids(desk.client(ann).doc())[1];
        for n in [13u64, 13, 3, 4] {
            after = desk
                .client(ann)
                .rga_insert_after(TODO, Some(after), &n)
                .expect("insert");
            if !together {
                desk.client(ann).flush_local_deltas();
            }
        }
        settle(&mut desk);
        let late = desk.join(3);
        for sid in [ann, bob, late] {
            assert_eq!(items(desk.client(sid).doc(), TODO), [1, 2, 3, 4, 9]);
        }
        same(&desk, &[ann, bob, late]);
    }
}

fn items_ids(doc: &SyncDoc) -> Vec<OpId> {
    doc.read_rga_visible_ids(TODO).expect("list").to_vec()
}

/// A modified client sends one half first, or claims units that overlap.
#[test]
fn a_unit_cannot_be_judged_in_two_halves() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    let peer = PeerId::new(1);
    let push = |seq: u64, after: Option<u64>| CrdtRecord::RgaInsert {
        namespace: 0,
        list_id: TODO.raw(),
        id: OpId::new(peer, seq),
        after_id: after.map(|seq| OpId::new(peer, seq)),
        value: CrdtValue::U64(seq),
    };
    let ids = |seq, len| nativeview_sync::text::IdSpan::new(OpId::new(peer, seq), len);
    let mut send = |records: Vec<CrdtRecord>, units: Vec<Unit>| {
        let delta = NvCrdtDelta::new(peer, VersionVector::new(), records).with_units(units);
        let room_epoch = desk.hub.room().room_epoch();
        let body = SyncBody::SyncDelta { room_epoch, delta };
        let bytes = SyncFrame::new(ROOM, body).encode()?;
        let frame = SyncFrame::decode(&bytes, 1 << 20)?;
        desk.hub.room_mut().handle_sync_frame(ann, frame, 1_000)
    };
    send(vec![push(1, None)], vec![]).expect("alone");
    let unit = Unit::new(ids(1, 3));
    send(
        vec![push(1, None), push(2, Some(1)), push(3, Some(2))],
        vec![unit],
    )
    .expect("handled");
    let overlapping = vec![Unit::new(ids(4, 2)), Unit::new(ids(5, 2))];
    assert!(send(vec![push(4, None)], overlapping).is_err());
    let foreign = nativeview_sync::text::IdSpan::new(OpId::new(PeerId::new(2), 1), 2);
    assert!(send(vec![push(4, None)], vec![Unit::new(foreign)]).is_err());
    desk.pump();
    assert_eq!(items(desk.client(bob).doc(), TODO), [1]);
}

/// One node of the room serves a page, whose session writes units of its own.
#[test]
fn a_hosted_session_writes_units_too() {
    let door = Closed::default();
    let list = |name: &'static str| SyncListKey::<u64>::of(name);
    let mut room = Room::with_policy(RoomConfig::new(ROOM), door.clone(), &RANDOM).expect("room");
    let host = PeerId::new(77);
    let handle = RoomHandle::from_doc(ROOM, SyncDoc::new(host), PresenceTable::new(8, 1_000));
    let person = common::people::person("ann");
    let principal = room
        .admit_hosted(&person, host, PeerRole::CrdtPeer)
        .expect("admitted");
    let commit = |room: &mut Room<Closed>| {
        let mut records = Vec::new();
        handle.take_host_records(&mut records);
        let units = handle.units_among(&records);
        let refused = room
            .commit_hosted_records(&principal, records, units, 1_000, &mut Vec::new())
            .expect("commit");
        handle.take_back_refused(room, &refused);
        refused.len()
    };
    handle.rga_push(list("todo"), &7).expect("card");
    assert_eq!(commit(&mut room), 0);
    let card = handle.with_doc(items_ids)[0];
    let act = |fail: bool| {
        handle.unit(|room| {
            room.rga_remove(list("todo"), card)?;
            room.rga_push(list("done"), &7)?;
            if fail {
                return Err(SyncError::InvalidValue("no"));
            }
            Ok(())
        })
    };
    assert!(act(true).is_err());
    assert_eq!(handle.with_doc(|d| items(d, TODO)), [7]);
    act(false).expect("unit");
    assert_eq!(commit(&mut room), 2, "both or none");
    for doc in [handle.with_doc(|d| items(d, TODO)), items(room.doc(), TODO)] {
        assert_eq!(doc, [7]);
    }
    door.0.store(1, Ordering::Relaxed);
    act(false).expect("unit");
    assert_eq!(commit(&mut room), 0);
    assert_eq!(items(room.doc(), DONE), [7]);
    assert_eq!(handle.with_doc(|d| items(d, TODO)), []);
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
}

/// Refuses some percent of all records, whatever they are.
struct Moody(u64);

impl RoomPolicy for Moody {
    fn validate_record(
        &self,
        _: &PeerPrincipal,
        _doc: &nativeview_sync::SyncDoc,
        record: &CrdtRecord,
        _: &People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let id = record.op_ids().id;
        let mixed = (id.seq ^ (id.peer.0 << 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        if (mixed >> 40) % 100 < self.0 {
            return Err((SyncRejectReason::RateLimited, "not now"));
        }
        Ok(())
    }
}

/// Every unit leaves its number in a text, a list, and a set. In the end each number is in all three
/// or in none, for everybody, over a network that loses frames and a room that refuses.
#[test]
fn random_units_are_there_as_a_whole_or_not_at_all() {
    const TAGS: u16 = 9;
    for seed in 1..=60u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let config = RoomConfig::new(ROOM).with_storage(RoomStorage::App);
        let mut desk = Desk::with_config(config, Moody(seed % 3 * 6), seed);
        let sids: Vec<SessionId> = (1..=3).map(|peer| desk.join(peer)).collect();
        desk.hub.set_faults(NetworkFaults {
            drop_sync_percent: 15,
            duplicate_sync_percent: 15,
            reorder_sync: true,
            drop_datagram_percent: 0,
        });
        for step in 0..50u64 {
            let sid = sids[rng.below(3) as usize];
            let text = desk.text(sid);
            let at: Vec<usize> = text
                .char_indices()
                .map(|c| c.0)
                .chain([text.len()])
                .collect();
            let at = at[rng.below(at.len() as u64) as usize];
            match rng.below(8) {
                0..=3 => {
                    let fails = rng.below(5) == 0;
                    // A letter of its own, so that others typing inside do not matter.
                    let mark = char::from_u32(0x4E00 + step as u32).expect("letter");
                    let word = mark.to_string();
                    let place = items_ids_or_none(desk.client(sid).doc(), &mut rng);
                    let made = unit(desk.client(sid), |client| {
                        client.edit_text(BODY, &TextCommand::Insert { at, text: &word }, 1_000)?;
                        client.rga_insert_after(TODO, place, &step)?;
                        client.orset_add_u64(TAGS, step)?;
                        client.set_lww(COUNT, &step, 1_000 + step)?;
                        if fails {
                            return Err(SyncError::InvalidValue("changed my mind"));
                        }
                        Ok(())
                    });
                    assert_eq!(made.is_err(), fails);
                }
                4 | 5 => desk.insert(sid, at, "x"),
                6 => desk.hub.partition(sid),
                _ => {
                    desk.hub.heal(sid);
                    desk.client(sid).on_reconnect();
                }
            }
            if rng.below(6) == 0 {
                let saved = desk.hub.room().save().expect("save");
                desk.hub.room_mut().confirm_saved(&saved.mark);
            }
            desk.now += 1;
            let rounds = 1 + rng.below(3) as usize;
            desk.hub.pump_until_idle(desk.now, rounds).expect("pump");
        }
        desk.hub.set_faults(NetworkFaults::default());
        for &sid in &sids {
            desk.hub.heal(sid);
            desk.client(sid).on_reconnect();
        }
        settle(&mut desk);
        let late = desk.join(9);
        for sid in sids.iter().copied().chain([late]) {
            let doc = desk.hub.client(sid).expect("client").doc();
            assert_eq!(
                doc.canonical_digest(),
                desk.hub.room().doc().canonical_digest(),
                "seed {seed}"
            );
            let words: BTreeSet<u64> = desk
                .text(sid)
                .chars()
                .filter(|c| *c != 'x')
                .map(|c| u64::from(c as u32 - 0x4E00))
                .collect();
            let list: BTreeSet<u64> = items(doc, TODO).into_iter().collect();
            let tags: BTreeSet<u64> = doc
                .read_orset_u64(TAGS)
                .map_or_else(BTreeSet::new, |set| set.iter().copied().collect());
            assert_eq!(words, list, "seed {seed}");
            assert_eq!(words, tags, "seed {seed}");
        }
    }
}

fn items_ids_or_none(doc: &SyncDoc, rng: &mut Rng) -> Option<OpId> {
    let ids = doc.read_rga_visible_ids(TODO).unwrap_or_default();
    ids.get(rng.below(ids.len() as u64 + 1) as usize).copied()
}

#[test]
fn proposed_unit_stays_inactive_across_peers_until_said_on_and_contests_on_disagreement() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let (ann, bob) = (desk.join(1), desk.join(2));
    desk.insert(ann, 0, "within 14 days");
    desk.pump();

    let (del_id, entry_id) = desk
        .client(ann)
        .proposed_unit(10, |c| -> Result<(OpId, OpId), SyncError> {
            let del = c.edit_text(BODY, &TextCommand::Delete(7..9), 10)?;
            let entry = c.rga_push(TODO, &42u64)?;
            Ok((del.op_ids().id, entry))
        })
        .expect("proposed unit");

    // Proposed delete and list entry have no effect until Say On, both locally and after sync.
    assert_eq!(desk.text(ann), "within 14 days");
    assert!(!desk.client(ann).doc().is_on(TODO, entry_id));
    assert!(desk.client(ann).doc().is_proposed(entry_id));
    settle(&mut desk);
    let late = desk.join(3);
    for sid in [ann, bob, late] {
        assert_eq!(desk.text(sid), "within 14 days");
        assert!(!desk.client(sid).doc().is_on(TODO, entry_id));
    }
    same(&desk, &[ann, bob, late]);

    // Bob says On (accepts) while Ann concurrently says Off (declines).
    let about_del = nativeview_sync::says::About {
        slot: desk.client(bob).doc().slot_name(BODY),
        ops: vec![nativeview_sync::text::IdSpan::new(del_id, 1)],
        chars: Vec::new(),
    };
    let about_list = nativeview_sync::says::About {
        slot: desk.client(bob).doc().slot_name(TODO),
        ops: vec![nativeview_sync::text::IdSpan::new(entry_id, 1)],
        chars: Vec::new(),
    };
    desk.client(bob)
        .say(true, vec![about_del.clone(), about_list.clone()], 20)
        .expect("accept");
    assert_eq!(desk.text(bob), "within  days");
    assert!(desk.client(bob).doc().is_on(TODO, entry_id));

    desk.client(ann)
        .say(false, vec![about_del.clone(), about_list.clone()], 20)
        .expect("decline");
    settle(&mut desk);

    // Contested proposed unit stays inactive so "14" returns for everyone.
    for sid in [ann, bob, late] {
        assert_eq!(desk.text(sid), "within 14 days");
        assert_eq!(
            desk.client(sid).doc().stand(TODO, entry_id),
            nativeview_sync::says::Stand::Contested
        );
        assert!(!desk.client(sid).doc().is_on(TODO, entry_id));
    }
    same(&desk, &[ann, bob, late]);

    // Late decides On answering both -> "14" disappears cleanly for everyone.
    desk.client(late)
        .say(true, vec![about_del, about_list], 30)
        .expect("decide");
    settle(&mut desk);
    for sid in [ann, bob, late] {
        assert_eq!(desk.text(sid), "within  days");
        assert!(desk.client(sid).doc().is_on(TODO, entry_id));
    }
    same(&desk, &[ann, bob, late]);
}

#[test]
fn nested_mismatched_unit_kinds_are_rejected() {
    let mut desk = Desk::with_policy(AllowAllPolicy, 1);
    let ann = desk.join(1);

    let err_prop_in_normal: Result<(), SyncError> = desk.client(ann).unit(10, |client| {
        client.rga_push(TODO, &1u64)?;
        client.proposed_unit(10, |client| client.rga_push(TODO, &2u64).map(drop))
    });
    assert!(matches!(err_prop_in_normal, Err(SyncError::InvalidValue(_))));
    assert_eq!(items(desk.client(ann).doc(), TODO), []);

    let err_normal_in_prop: Result<(), SyncError> =
        desk.client(ann).proposed_unit(20, |client| {
            client.rga_push(TODO, &3u64)?;
            client.unit(20, |client| client.rga_push(TODO, &4u64).map(drop))
        });
    assert!(matches!(err_normal_in_prop, Err(SyncError::InvalidValue(_))));
    assert_eq!(items(desk.client(ann).doc(), TODO), []);
}
