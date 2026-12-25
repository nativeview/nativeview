//! Deleted text stays with the room and whoever saw it: it reaches others only when it returns.

mod common;

use common::{BODY, Desk, RANDOM, ROOM};
use nativeview_sync::text::{IdSpan, TextBody, TextFill, TextOp, TextSide, TextUndo};
use nativeview_sync::{
    AllowAllPolicy, CrdtRecord, OpId, OutboundChannel, PeerId, PeerPrincipal, Room, RoomConfig,
    RoomPolicy, SessionId, SyncClient, SyncFrame, SyncRejectReason, TextCommand, VersionVector,
};

fn desk() -> Desk<AllowAllPolicy> {
    Desk::with_policy(AllowAllPolicy, 1)
}

fn span(peer: u64, seq: u64, len: u32) -> IdSpan {
    IdSpan::new(OpId::new(PeerId::new(peer), seq), len)
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

/// Takes the frames `sid` would send now. Returns whether one contains `text`, and delivers them.
fn sends<P: RoomPolicy>(desk: &mut Desk<P>, sid: SessionId, text: &str) -> bool {
    let mut found = false;
    while let Some(frame) = desk.client(sid).pop_sync_outbound() {
        found |= holds(&frame.encode().expect("encode"), text);
        let now = desk.now;
        let handled = desk.hub.room_mut().handle_sync_frame(sid, frame, now);
        handled.expect("handled");
    }
    desk.pump();
    found
}

/// Everything `sid` knows about the words of characters by id.
fn words<P: RoomPolicy>(desk: &Desk<P>, sid: SessionId, chars: IdSpan) -> String {
    let doc = desk.hub.client(sid).expect("client").doc();
    doc.read_text(BODY)
        .map_or_else(String::new, |t| t.text_of(&[chars]))
}

fn deleted(text: &str) -> (Desk<AllowAllPolicy>, SessionId, TextUndo, IdSpan) {
    let mut desk = desk();
    let a = desk.join(1);
    desk.insert(a, 0, text);
    desk.pump();
    let undo = desk.edit(a, &TextCommand::Delete(0..text.len()));
    desk.pump();
    let chars = span(1, 1, text.chars().count() as u32);
    (desk, a, undo.expect("undo"), chars)
}

#[test]
fn whoever_joins_later_learns_that_text_was_deleted_but_not_what_it_said() {
    let (mut desk, a, undo, chars) = deleted("our limit is 5 millión");
    let late = desk.join(7);
    assert_eq!(words(&desk, late, chars), "");
    assert_eq!(desk.room_seq().text_of(&[chars]), "our limit is 5 millión");
    desk.edit(a, &TextCommand::Revert(&undo));
    desk.pump();
    assert_eq!(desk.text(late), "our limit is 5 millión");
    assert_eq!(desk.text(a), desk.room_text());
}

#[test]
fn someone_who_never_saw_the_text_can_bring_it_back() {
    let (mut desk, a, _, chars) = deleted("gone");
    let late = desk.join(7);
    desk.edit(late, &TextCommand::Restore(&[span(1, 2, 2)]));
    assert_eq!(desk.text(late), "", "only the room knows it");
    desk.pump();
    for text in [desk.text(late), desk.text(a), desk.room_text()] {
        assert_eq!(text, "on");
    }
    assert_eq!(words(&desk, late, chars), "on", "the rest stays unsaid");
}

#[test]
fn text_that_returned_while_someone_was_offline_reaches_them() {
    let (mut desk, a, undo, _) = deleted("back again");
    let late = desk.join(7);
    desk.hub.partition(late);
    desk.client(late).on_transport_lost();
    desk.edit(a, &TextCommand::Revert(&undo));
    desk.insert(a, 4, ",");
    desk.pump();
    desk.hub.heal(late);
    desk.client(late).on_reconnect();
    desk.pump();
    assert_eq!(desk.text(late), "back, again");
}

/// Two people deleted it, so the first undo shows nothing yet.
#[test]
fn text_returns_with_the_last_of_several_deletes() {
    let mut desk = desk();
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "twice");
    desk.pump();
    let first = desk.edit(a, &TextCommand::Delete(0..5)).expect("undo");
    let second = desk.edit(b, &TextCommand::Delete(1..4)).expect("undo");
    desk.pump();
    let late = desk.join(7);
    desk.edit(a, &TextCommand::Revert(&first));
    desk.pump();
    assert_eq!(desk.text(late), "te");
    assert_eq!(words(&desk, late, span(1, 1, 5)), "te");
    desk.edit(b, &TextCommand::Revert(&second));
    desk.pump();
    assert_eq!(desk.text(late), "twice");
}

#[test]
fn text_typed_and_deleted_before_it_was_sent_never_leaves() {
    let mut desk = desk();
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "keep secret this");
    let undo = desk.edit(a, &TextCommand::Delete(5..12)).expect("undo");
    assert!(!sends(&mut desk, a, "secret"));
    assert_eq!(desk.text(b), "keep this");
    assert_eq!(desk.room_seq().text_of(&[span(1, 6, 7)]), "");

    // Brought back and deleted again before that was sent: still nobody's business.
    let undo = desk.edit(a, &TextCommand::Revert(&undo)).expect("undo");
    assert_eq!(desk.text(a), "keep secret this");
    let undo = desk.edit(a, &TextCommand::Revert(&undo)).expect("undo");
    assert!(!sends(&mut desk, a, "secret"));

    desk.edit(a, &TextCommand::Revert(&undo));
    assert!(sends(&mut desk, a, "secret"));
    for text in [desk.text(a), desk.text(b), desk.room_text()] {
        assert_eq!(text, "keep secret this");
    }
}

/// The frame gets lost, so the same text is offered again with the next catch-up.
#[test]
fn a_repeated_frame_keeps_unsent_text_back_as_well() {
    let mut desk = desk();
    let (a, b) = (desk.join(1), desk.join(2));
    desk.insert(a, 0, "one ");
    desk.client(a).pop_sync_outbound().expect("a frame");
    desk.insert(a, 4, "secret two");
    desk.edit(a, &TextCommand::Delete(4..11));
    desk.client(a).on_transport_lost();
    desk.client(a).on_reconnect();
    assert!(!sends(&mut desk, a, "secret"));
    desk.pump();
    assert_eq!(
        (desk.text(b), desk.text(a)),
        ("one two".into(), "one two".into())
    );
}

/// Peer 3 may read and remark, not write.
struct NoWriting;

impl RoomPolicy for NoWriting {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        record: &CrdtRecord,
        people: &nativeview_sync::People,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        let CrdtRecord::Text { op, .. } = record else {
            return Ok(());
        };
        let is_mine = |peer| people.is_same_person(peer, principal.peer_id);
        let writes =
            op.added_text().next().is_some() || op.hides_text() || op.concerns_others(is_mine);
        if principal.peer_id == PeerId::new(3) && writes {
            return Err((SyncRejectReason::Unauthorized, "read only"));
        }
        Ok(())
    }
}

fn withheld(peer: u64, seq: u64, len: u32, parent: OpId) -> TextOp {
    TextOp::Insert {
        id: OpId::new(PeerId::new(peer), seq),
        parent: Some(parent),
        side: TextSide::Right,
        body: TextBody::Withheld(len),
    }
}

fn filling(peer: u64, seq: u64, targets: Vec<IdSpan>, chars: IdSpan, text: &str) -> TextOp {
    TextOp::TakeBack {
        op: OpId::new(PeerId::new(peer), seq),
        taken: true,
        targets,
        chars: vec![chars],
        fill: vec![TextFill {
            span: chars,
            text: text.into(),
        }],
    }
}

#[test]
fn a_rule_against_writing_sees_text_that_follows_its_characters() {
    let mut desk = Desk::with_policy(NoWriting, 1);
    let (a, reader) = (desk.join(1), desk.join(3));
    desk.insert(a, 0, "contract");
    desk.pump();
    let end = OpId::new(PeerId::new(1), 8);
    desk.send_raw(reader, BODY, withheld(3, 1, 5, end)).unwrap();
    let own = span(3, 1, 5);
    // A statement about nothing cannot carry it, and one about an operation shows it to the rule.
    assert!(filling(3, 6, vec![], own, " void").validate().is_err());
    let shown = filling(3, 7, vec![span(3, 5, 1)], own, " void");
    desk.send_raw(reader, BODY, shown).unwrap();
    desk.pump();
    assert_eq!(desk.text(a), "contract");
    assert_eq!(desk.room_text(), "contract");
}

#[test]
fn text_comes_along_only_for_characters_the_statement_is_about() {
    let op = TextOp::TakeBack {
        op: OpId::new(PeerId::new(3), 9),
        taken: true,
        targets: vec![span(3, 8, 1)],
        chars: vec![span(3, 1, 4)],
        fill: vec![TextFill {
            span: span(3, 1, 5),
            text: "words".into(),
        }],
    };
    assert!(op.validate().is_err());
}

/// Characters keep the words the room has for them, whatever their author claims later.
#[test]
fn the_room_takes_no_other_words_for_characters_it_knows() {
    let (mut desk, a, _, chars) = deleted("I agree");
    let late = desk.join(7);
    let forged = filling(1, 9, vec![span(1, 8, 1)], chars, "I doubt");
    desk.send_raw(a, BODY, forged).unwrap();
    desk.pump();
    assert_eq!(desk.room_text(), "I agree");
    assert_eq!(desk.text(late), "I agree");
}

#[test]
fn a_stored_room_can_still_bring_deleted_text_back() {
    let (desk, _, undo, chars) = deleted("stored");
    let doc = desk.hub.room().doc();
    let everything = VersionVector::new();
    let public = doc.delta_since(&everything).encode().unwrap();
    assert!(!holds(&public, "stored"));

    let mut again = self::desk();
    let stored = doc.full_delta_since(&everything);
    let restored = again.hub.room_mut().doc_mut();
    restored.apply_delta(&stored, 1).unwrap();
    assert_eq!(again.room_seq().text_of(&[chars]), "stored");
    let b = again.join(2);
    again.edit(b, &TextCommand::Restore(&[chars]));
    again.pump();
    assert_eq!(
        (again.text(b), again.room_text()),
        ("stored".into(), "stored".into())
    );
    drop(undo);
}

/// One room on two servers: `Room::apply_remote_sync_frame` is what a broker calls.
#[test]
fn a_second_server_knows_deleted_text_and_keeps_it_to_itself() {
    let everything = VersionVector::new();
    let mut near = Room::with_policy(RoomConfig::new(ROOM), AllowAllPolicy, &RANDOM).expect("room");
    let mut far = Room::with_policy(RoomConfig::new(ROOM), AllowAllPolicy, &RANDOM).expect("room");
    let (one, two) = (SessionId::new(1).unwrap(), SessionId::new(2).unwrap());
    let mut a = SyncClient::with_peer_id(ROOM, PeerId::new(1));
    let mut b = SyncClient::with_peer_id(ROOM, PeerId::new(2));
    a.connect();
    let mut seen = Vec::new();
    let mut exchange = |a: &mut SyncClient, b: &mut SyncClient, far: &mut Room<_>, now: u64| {
        for _ in 0..4 {
            let mut applied = Vec::new();
            while let Some(frame) = a.pop_sync_outbound() {
                near.handle_sync_frame_with_applied(one, frame, now, &mut applied)
                    .unwrap();
            }
            for bytes in applied {
                let frame = SyncFrame::decode(&bytes, 16 << 20).unwrap();
                far.apply_remote_sync_frame(frame, &bytes, now).unwrap();
            }
            while let Some(frame) = b.pop_sync_outbound() {
                far.handle_sync_frame(two, frame, now).unwrap();
            }
            let mut out = Vec::new();
            near.drain_peer_outbound(one, &mut out);
            for packet in out {
                if packet.channel == OutboundChannel::ReliableSync {
                    a.handle_sync_bytes(&packet.payload, 16 << 20, now)
                        .expect("handled");
                }
            }
            let mut out = Vec::new();
            far.drain_peer_outbound(two, &mut out);
            for packet in out {
                if packet.channel == OutboundChannel::ReliableSync {
                    seen.push(packet.payload.to_vec());
                    b.handle_sync_bytes(&packet.payload, 16 << 20, now)
                        .expect("handled");
                }
            }
        }
        seen.iter().any(|bytes| holds(bytes, "between servers"))
    };
    exchange(&mut a, &mut b, &mut far, 1);
    let typed = TextCommand::Insert {
        at: 0,
        text: "between servers",
    };
    a.edit_text(BODY, &typed, 2).unwrap();
    exchange(&mut a, &mut b, &mut far, 2);
    let wipe = a.edit_text(BODY, &TextCommand::Delete(0..15), 3).unwrap();
    exchange(&mut a, &mut b, &mut far, 3);
    let stored = far.doc().full_delta_since(&everything).encode().unwrap();
    assert!(holds(&stored, "between servers"));

    b.connect();
    assert!(!exchange(&mut a, &mut b, &mut far, 4));
    let undo = TextCommand::Revert(&wipe.as_ref().unwrap().undo);
    a.edit_text(BODY, &undo, 5).unwrap();
    assert!(exchange(&mut a, &mut b, &mut far, 5));
    let read = |c: &SyncClient| c.doc().read_text(BODY).unwrap().as_str().to_owned();
    assert_eq!((read(&a), read(&b)), (read(&b), "between servers".into()));
}

/// The room has an insert and its delete, but not the text in front of them. Neither is applied yet,
/// and still nobody may read what is deleted already.
#[test]
fn deleted_text_that_waits_for_a_lost_frame_stays_in_the_room() {
    for swapped in [false, true] {
        let mut desk = desk();
        let (a, b) = (desk.join(1), desk.join(2));
        let mut frames = Vec::new();
        for edit in [
            TextCommand::Insert { at: 0, text: "ab" },
            TextCommand::Insert {
                at: 2,
                text: "secret, kept",
            },
            TextCommand::Delete(2..8),
        ] {
            desk.edit(a, &edit);
            while let Some(frame) = desk.client(a).pop_sync_outbound() {
                frames.push(frame);
            }
        }
        let first = frames.remove(0);
        if swapped {
            frames.swap(0, 1);
        }
        let now = desk.now;
        for frame in frames {
            let handled = desk.hub.room_mut().handle_sync_frame(a, frame, now);
            handled.expect("handled");
        }
        let late = desk.join(7);
        let knows = |desk: &Desk<AllowAllPolicy>, sid| {
            let doc = desk.hub.client(sid).expect("client").doc();
            let records = doc.full_delta_since(&VersionVector::new()).records;
            format!("{records:?}").contains("secret")
        };
        assert!(!knows(&desk, late), "swapped {swapped}");
        if swapped {
            assert!(!knows(&desk, b), "the delete was there first");
        }
        let handled = desk.hub.room_mut().handle_sync_frame(a, first, now);
        handled.expect("handled");
        desk.pump();
        for text in [
            desk.text(a),
            desk.text(b),
            desk.text(late),
            desk.room_text(),
        ] {
            assert_eq!(text, "ab, kept");
        }
        assert_eq!(words(&desk, late, span(1, 3, 6)), "");
    }
}
