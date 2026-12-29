//! Statements about deletes and formatting: what returns is what was there, whoever did what in
//! between.

use nativeview_crdt::says::{About, Slot};
use nativeview_crdt::text::{
    AnchorBias, DeleteSteps, IdSpan, PassageState, TextAnchor, TextApply, TextBody, TextError,
    TextFill, TextOp,
};
use nativeview_crdt::{CrdtRecord, CrdtValue, OpId, PeerId, Say, Unsay, VersionVector};

use super::harness::{LINK, Peer, TEXT, World, for_seeds, record, text_op};
use super::reference::{ids, seen};

fn pair(text: &str) -> (Peer, Peer) {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, text, &mut log);
    b.receive(&log[0]);
    (a, b)
}

fn send(ops: &[CrdtRecord], to: &mut Peer) {
    ops.iter().for_each(|op| to.receive(op));
}

fn between<'a>(p: &'a Peer, start: &TextAnchor, end: &TextAnchor) -> &'a str {
    &p.text.as_str()[p.text.resolve_range(start, end).expect("known")]
}

#[test]
fn a_sentence_both_deleted_and_both_restored_is_there_once() {
    for in_turn in [false, true] {
        let (mut a, mut b) = pair("Keep. Drop.");
        let (mut from_a, mut from_b) = (Vec::new(), Vec::new());
        a.delete(5..11, &mut from_a);
        b.delete(5..11, &mut from_b);
        send(&from_a, &mut b);
        send(&from_b, &mut a);
        a.undo(false, &mut from_a);
        if in_turn {
            b.receive(&from_a[1]);
        }
        b.undo(false, &mut from_b);
        a.receive(&from_b[1]);
        if !in_turn {
            b.receive(&from_a[1]);
        }
        assert_eq!(a.text, b.text);
        assert_eq!(a.text.as_str(), "Keep. Drop.");
    }
}

#[test]
fn edits_made_offline_inside_a_deleted_and_restored_sentence_keep_their_place() {
    let sentence = "Payment is not due within 14 days.";
    let (mut a, mut b) = pair(sentence);
    let (mut from_a, mut from_b) = (Vec::new(), Vec::new());
    b.insert(29, "working ", &mut from_b);
    b.delete(11..15, &mut from_b);
    b.mark(15..33, LINK, Some(CrdtValue::U32(7)), &mut from_b);
    a.delete(0..sentence.len(), &mut from_a);
    a.undo(false, &mut from_a);
    send(&from_a, &mut b);
    send(&from_b, &mut a);
    assert_eq!(a.text, b.text);
    assert_eq!(a.text.as_str(), "Payment is due within 14 working days.");
    let spans = a.text.mark_spans();
    assert_eq!(spans.len(), 1);
    let (start, end) = (spans[0].start, spans[0].end);
    assert_eq!(&a.text.as_str()[start..end], "within 14 working ");
}

#[test]
fn anchors_and_authorship_survive_a_deletion_that_is_undone() {
    let (mut a, mut b) = pair("Payment is due within 14 days.");
    let anchors = |p: &Peer| {
        let start = p.text.anchor(22, AnchorBias::Right).unwrap();
        (start, p.text.anchor(29, AnchorBias::Left).unwrap())
    };
    let (start, end) = anchors(&a);
    // The whole sentence, exactly the anchored part, and one character of it.
    for range in [0..30, 22..29, 28..29] {
        let mut from_b = Vec::new();
        b.delete(range, &mut from_b);
        b.undo(false, &mut from_b);
        send(&from_b, &mut a);
        for p in [&a, &b] {
            assert_eq!(between(p, &start, &end), "14 days");
            assert_eq!(anchors(p), (start, end));
            assert!(!p.text.resolve(&start).unwrap().gone);
            assert!(p.text.visible_spans().all(|s| s.id.peer == PeerId(1)));
        }
    }
    // So the author's own undo still finds the typing.
    let mut from_a = Vec::new();
    a.undo(false, &mut from_a);
    assert!(a.text.is_empty());
}

#[test]
fn deleting_and_undoing_anything_anywhere_changes_nothing() {
    for_seeds(300, |seed| {
        let mut world = World::new(seed);
        world.run(30);
        let who = world.rng.below(world.peers.len());
        let World { rng, peers, .. } = &mut world;
        let peer = &mut peers[who];
        for _ in 0..5 {
            let Some(range) = peer.range(rng) else {
                return;
            };
            let all = peer
                .text
                .passage_between(TextAnchor::START, TextAnchor::END)
                .unwrap();
            let before = seen(&peer.text, &all);
            let anchors: Vec<_> = (0..10)
                .map(|_| {
                    let bias = [AnchorBias::Left, AnchorBias::Right][rng.below(2)];
                    let anchor = peer.text.anchor(peer.boundary(rng), bias).unwrap();
                    (anchor, peer.text.resolve(&anchor))
                })
                .collect();
            let mut log = Vec::new();
            peer.delete(range, &mut log);
            assert_ne!(seen(&peer.text, &all), before);
            assert_eq!(peer.text.passage_state(&all), PassageState::Changed);
            peer.undo(false, &mut log);
            peer.text.check_invariants();
            assert_eq!(seen(&peer.text, &all), before);
            assert_eq!(peer.text.passage_state(&all), PassageState::Same);
            for (anchor, place) in &anchors {
                assert_eq!(peer.text.resolve(anchor), *place);
            }
        }
    });
}

#[test]
fn someone_else_restores_a_part_and_the_room_can_see_whose_delete_it_is() {
    let (mut a, mut b) = pair("one two three");
    let (mut from_a, mut from_b) = (Vec::new(), Vec::new());
    a.delete(0..13, &mut from_a);
    b.receive(&from_a[0]);
    let deletions = b.text.deletions();
    assert_eq!(deletions.len(), 1);
    assert_eq!(deletions[0].ops, from_a[0].op_ids());
    assert_eq!(b.text.text_of(&deletions[0].chars), "one two three");

    let two = IdSpan::new(OpId::new(PeerId(1), 5), 3);
    assert!(b.restore(&[two], &mut from_b));
    match &from_b[0] {
        CrdtRecord::Say(say) => {
            assert!(!say.on && say.answers.is_empty());
            assert_eq!(say.about[0].ops, [from_a[0].op_ids()]);
            assert_eq!(say.about[0].chars, [two]);
        }
        other => panic!("{other:?}"),
    }
    a.receive(&from_b[0]);
    assert_eq!(a.text.as_str(), "two");
    assert_eq!(a.text, b.text);
    let left = a.text.deletions();
    assert_eq!(a.text.text_of(&left[0].chars), "one  three");
    // Nothing is deleted there any more, so there is nothing to restore.
    assert!(!b.restore(&[two], &mut from_b));

    // Its own undo withdraws what B said, and A's undo is not affected by that.
    b.undo(false, &mut from_b);
    a.receive(&from_b[1]);
    assert_eq!(a.text.as_str(), "");
    a.undo(false, &mut from_a);
    b.receive(&from_a[1]);
    assert_eq!(a.text.as_str(), "one two three");
    assert_eq!(a.text, b.text);
}

#[test]
fn statements_count_in_the_order_they_were_made_not_received() {
    let mut a = Peer::new(1);
    let mut log = Vec::new();
    a.insert(0, "abcdef", &mut log);
    a.delete(1..4, &mut log);
    for redo in [false, true, false, true, false] {
        a.undo(redo, &mut log);
    }
    assert_eq!(a.text.as_str(), "abcdef");
    // Every rotation and its reverse, each operation twice.
    for turn in 0..log.len() {
        for reverse in [false, true] {
            let mut order = log.clone();
            order.rotate_left(turn);
            if reverse {
                order.reverse();
            }
            let mut b = Peer::new(2);
            for op in order.iter().chain(&order) {
                b.receive(op);
            }
            b.text.check_invariants();
            assert_eq!(b.text, a.text);
            assert_eq!(b.text.waiting_ops(), 0);
        }
    }
}

#[test]
fn a_delete_waits_for_its_characters_and_reaches_no_later_ones() {
    let (mut a, mut b) = pair("text");
    let wipe = TextOp::Delete {
        op: OpId::new(PeerId(3), 1),
        steps: DeleteSteps::Once,
        spans: vec![IdSpan::new(OpId::new(PeerId(2), 1), u32::MAX)],
    };
    assert_eq!(a.text.apply(&wipe, &mut Vec::new()), Ok(TextApply::Waiting));
    let mut log = Vec::new();
    b.insert(4, " typed later", &mut log);
    a.receive(&log[0]);
    assert_eq!(a.text.as_str(), "text typed later");
    a.text.check_invariants();
}

#[test]
fn text_deleted_before_it_was_sent_stays_private_until_its_author_wants_it_back() {
    let (mut a, mut b) = pair("sent.");
    let mut log = Vec::new();
    a.insert(5, " secret", &mut log);
    a.delete(5..12, &mut log);
    let sealed = a.text.seal(text_op(&log[0])).expect("something to keep back");
    assert!(!format!("{sealed:?}").contains("secret"), "{sealed:?}");
    a.text.check_invariants();
    let delta = a.delta(&b.version());
    assert!(!format!("{delta:?}").contains("secret"), "{delta:?}");
    send(&delta, &mut b);
    assert_eq!(a.text, b.text);
    // Nobody else can bring it back, and its author's text cannot be made up by others.
    assert!(b.text.deletions().is_empty());
    let forged = TextOp::Fill {
        op: b.next_id(),
        parts: vec![TextFill {
            span: log[0].op_ids(),
            text: " forged".into(),
        }],
    };
    assert!(matches!(
        b.text.apply(&forged, &mut Vec::new()),
        Err(TextError::InvalidOp(_))
    ));

    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "sent. secret");
    // What brings it back, and the words.
    assert_eq!(log.len(), 4);
    send(&log[2..], &mut b);
    assert_eq!(b.text.as_str(), "sent. secret");
    // Whoever catches up later gets it either way: from the start, or knowing it as deleted.
    let mut late = Peer::new(3);
    let mut behind = Peer::new(4);
    send(&delta, &mut behind);
    send(&b.delta(&VersionVector::new()), &mut late);
    let for_others = |peer: &Peer, version: &VersionVector| -> Vec<CrdtRecord> {
        peer.text.delta_since(version).into_iter().map(record).collect()
    };
    send(&for_others(&b, &VersionVector::new()), &mut behind);
    send(&log[2..3], &mut behind);
    assert_eq!(late.text, a.text);
    assert_eq!(behind.text, a.text);

    // Undone and redone before it is sent: the words stay here, and come along when they return.
    a.undo(true, &mut log);
    let sealed = a.text.seal(text_op(&log[3])).expect("something to keep back");
    assert!(!format!("{sealed:?}").contains("secret"), "{sealed:?}");
    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "sent. secret");
    assert!(format!("{:?}", log.last()).contains("secret"), "{log:?}");
    // Refused by the room: it is private again, here and there.
    while log.len() > 2 {
        a.retract(&log.pop().unwrap());
    }
    assert_eq!(a.text.as_str(), "sent.");
    let delta = a.delta(&VersionVector::new());
    assert!(!format!("{delta:?}").contains("secret"), "{delta:?}");

    // Starting over from what the others have keeps it, and nothing else.
    a.text.reset();
    a.says.clear();
    assert_eq!((a.text.as_str(), a.text.run_count()), ("", 0));
    send(&delta, &mut a);
    a.text.check_invariants();
    assert!(a.restore(&[log[0].op_ids()], &mut log));
    assert_eq!(a.text.as_str(), "sent. secret");

    // What the others got to know in the meantime is taken from them.
    a.text.reset();
    a.says.clear();
    send(&b.delta(&VersionVector::new()), &mut a);
    a.text.check_invariants();
    assert_eq!(a.text, b.text);
}

#[test]
fn a_refused_undo_restores_what_held_before() {
    let (mut a, _) = pair("abcdef");
    let mut log = Vec::new();
    a.delete(1..5, &mut log);
    for redo in [false, true, false] {
        a.undo(redo, &mut log);
    }
    assert_eq!(a.text.as_str(), "abcdef");
    for expected in ["af", "abcdef", "af"] {
        a.retract(&log.pop().unwrap());
        assert_eq!(a.text.as_str(), expected);
    }
}

#[test]
fn refusing_a_delete_that_was_undone_changes_nothing() {
    let (mut a, _) = pair("Keep this.");
    let mut log = Vec::new();
    a.delete(0..10, &mut log);
    a.undo(false, &mut log);
    for op in &log {
        a.retract(op);
        assert_eq!(a.text.as_str(), "Keep this.");
        assert_eq!(a.text.run_count(), 1);
    }
}

#[test]
fn a_refused_insert_loses_its_text_even_while_it_is_deleted() {
    let (mut a, _) = pair("x");
    let mut log = Vec::new();
    a.insert(1, "refused", &mut log);
    a.delete(2..5, &mut log);
    a.retract(&log[0]);
    assert_eq!(a.text.text_of(&[log[0].op_ids()]), "");
    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "x");
}

fn id(peer: u64, seq: u64) -> OpId {
    OpId::new(PeerId(peer), seq)
}

fn span(peer: u64, seq: u64, len: u32) -> IdSpan {
    IdSpan::new(id(peer, seq), len)
}

fn say(op: OpId, on: bool, ops: Vec<IdSpan>, chars: Vec<IdSpan>, answers: Vec<IdSpan>) -> Say {
    let slot = TEXT;
    Say {
        op,
        on,
        about: vec![About { slot, ops, chars }],
        answers,
    }
}

#[test]
fn impossible_statements_are_refused() {
    let off = |ops, chars, answers| say(id(2, 5), false, ops, chars, answers).validate();
    let ok = || vec![span(2, 1, 1)];
    assert_eq!(off(ok(), vec![], vec![]), Ok(()));
    // About itself, about something twice, about nothing, about what is still to come.
    for (ops, chars, answers) in [
        (vec![span(2, 4, 2)], vec![], vec![]),
        (vec![span(2, 6, 1)], vec![], vec![]),
        (vec![span(2, 1, 1), span(2, 1, 1)], vec![], vec![]),
        (vec![], vec![], vec![]),
        (ok(), vec![span(1, 0, 1)], vec![]),
        (ok(), vec![], vec![span(2, 5, 1)]),
        (ok(), vec![], vec![span(2, 9, 1)]),
        (ok(), vec![], vec![span(3, 1, 4), span(3, 2, 1)]),
    ] {
        let refused = off(ops, chars, answers);
        assert!(matches!(refused, Err(TextError::InvalidOp(_))));
    }
    let mut twice = say(id(2, 5), false, ok(), vec![], vec![]);
    twice.about.push(twice.about[0].clone());
    assert!(twice.validate().is_err());
    // Nobody takes back what somebody else said, or what was not said yet.
    let unsay = |say| Unsay {
        op: id(2, 5),
        say,
        taken: true,
    };
    assert_eq!(unsay(id(2, 4)).validate(), Ok(()));
    assert!(unsay(id(3, 4)).validate().is_err());
    assert!(unsay(id(2, 5)).validate().is_err());
    assert!(unsay(id(2, 6)).validate().is_err());
}

#[test]
fn a_statement_reaches_only_what_it_names() {
    let mut p = Peer::new(1);
    p.insert(0, "abcdef", &mut Vec::new());
    p.receive(&record(TextOp::Delete {
        op: id(2, 1),
        steps: DeleteSteps::Once,
        spans: vec![span(1, 2, 2)],
    }));
    // Characters outside the delete stay as they are.
    let outside = vec![span(1, 1, 1), span(1, 3, 4)];
    p.receive(&CrdtRecord::Say(say(
        id(2, 5),
        false,
        vec![span(2, 1, 1)],
        outside,
        vec![],
    )));
    assert_eq!(p.text.as_str(), "acdef");
    // A statement about a statement has no effect, and neither has one about another slot.
    let other = Slot {
        namespace: 0,
        entity: TEXT.entity + 1,
    };
    let mut elsewhere = say(id(3, 2), false, vec![span(2, 1, 1)], vec![], vec![]);
    elsewhere.about[0].slot = other;
    let about_it = say(id(3, 1), false, vec![span(2, 5, 1)], vec![], vec![]);
    for say in [about_it, elsewhere] {
        p.receive(&CrdtRecord::Say(say));
        assert_eq!(p.text.as_str(), "acdef");
    }
    p.text.check_invariants();
}

/// B restores what A deleted, undid, and wants to delete again.
#[test]
fn a_redo_answers_what_its_author_sees_and_nothing_else() {
    for is_known in [true, false] {
        let (mut a, mut b) = pair("Keep. Drop.");
        let (mut from_a, mut from_b) = (Vec::new(), Vec::new());
        a.delete(5..11, &mut from_a);
        b.receive(&from_a[0]);
        // Neither knows of the other.
        a.undo(false, &mut from_a);
        let drop = [IdSpan::new(id(1, 6), 6)];
        assert!(b.restore(&drop, &mut from_b));
        if is_known {
            a.receive(&from_b[0]);
        }
        a.undo(true, &mut from_a);
        assert_eq!(a.text.as_str(), "Keep.");
        if !is_known {
            a.receive(&from_b[0]);
        }
        send(&from_a[1..], &mut b);
        let expected = if is_known { "Keep." } else { "Keep. Drop." };
        assert_eq!(a.text.as_str(), expected);
        assert_eq!(a.text, b.text);
        // Taking the redo back leaves what B said.
        let before = from_a.len();
        a.undo(false, &mut from_a);
        send(&from_a[before..], &mut b);
        assert_eq!(a.text.as_str(), "Keep. Drop.");
        assert_eq!(a.text, b.text);
        let standing: Vec<PeerId> = {
            let effects = a.says.standing(TEXT, from_a[0].op_ids().id);
            effects.map(|say| say.op.peer).collect()
        };
        assert!(standing.contains(&PeerId(2)));
    }
}

#[test]
fn two_who_decide_differently_at_once_leave_the_text_visible_until_a_third_decides() {
    let (mut a, mut b) = pair("Keep. Drop.");
    let mut c = Peer::new(3);
    let mut log = Vec::new();
    a.delete(5..11, &mut log);
    b.receive(&log[0]);
    for op in a.text.full_delta_since(&VersionVector::new()) {
        c.receive(&record(op));
    }
    let delete = log[0].op_ids();
    let on = CrdtRecord::Say(say(id(1, 20), true, vec![delete], vec![], vec![]));
    let off = CrdtRecord::Say(say(id(2, 20), false, vec![delete], vec![], vec![]));
    for p in [&mut a, &mut b, &mut c] {
        p.receive(&on);
        assert_eq!(p.text.as_str(), "Keep.");
        p.receive(&off);
        assert_eq!(p.text.as_str(), "Keep. Drop.");
    }
    let both = vec![span(1, 20, 1), span(2, 20, 1)];
    let decided = CrdtRecord::Say(say(id(3, 1), true, vec![delete], vec![], both));
    let back = |taken, op| {
        let say = id(3, 1);
        CrdtRecord::Unsay(Unsay { op, say, taken })
    };
    for p in [&mut a, &mut b, &mut c] {
        p.receive(&decided);
        assert_eq!(p.text.as_str(), "Keep.");
        // Whoever decided and takes it back restores the disagreement, not a value.
        p.receive(&back(true, id(3, 2)));
        assert_eq!(p.text.as_str(), "Keep. Drop.");
        assert_eq!(p.says.standing(TEXT, delete.id).count(), 2);
        p.receive(&back(false, id(3, 3)));
        assert_eq!(p.text.as_str(), "Keep.");
        // An older one that arrives late changes nothing.
        p.receive(&back(true, id(3, 2)));
        assert_eq!(p.text.as_str(), "Keep.");
    }
}

/// Statements of three peers about deletes of any shape, limited to any characters, answering any
/// others, taken back at random, in any order.
#[test]
fn random_statements_agree_with_the_rule_applied_character_by_character() {
    for_seeds(300, |seed| {
        let mut world = World::new(seed);
        world.run(12);
        world.deliver_all();
        let World {
            rng, peers, log, ..
        } = &mut world;
        let of_text = |rec: &&CrdtRecord| matches!(rec, CrdtRecord::Text { .. });
        let spans = |want: fn(&TextOp) -> bool| -> Vec<IdSpan> {
            let ops = log.iter().filter(of_text).map(text_op);
            ops.filter(|op| want(op)).map(TextOp::op_ids).collect()
        };
        let deletes = spans(|op| matches!(op, TextOp::Delete { .. }));
        let chars = spans(|op| {
            let body = match op {
                TextOp::Insert { body, .. } => body,
                _ => return false,
            };
            matches!(body, TextBody::Text(_))
        });
        if deletes.is_empty() {
            return;
        }
        let mut words: Vec<CrdtRecord> = Vec::new();
        let mut said: Vec<OpId> = Vec::new();
        for n in 0..12 {
            let op = id(70 + rng.below(3) as u64, 1 + n);
            let own = said.iter().copied().filter(|say| say.peer == op.peer);
            let own: Vec<OpId> = own.collect();
            if !own.is_empty() && rng.below(4) == 0 {
                let say = own[rng.below(own.len())];
                let taken = rng.below(3) > 0;
                words.push(CrdtRecord::Unsay(Unsay { op, say, taken }));
                continue;
            }
            let mut some = |from: &[IdSpan]| {
                let mut spans: Vec<IdSpan> = from.to_vec();
                rng.shuffle(&mut spans);
                spans.truncate(1 + rng.below(4));
                for span in &mut spans {
                    let skip = rng.below(span.len as usize) as u32;
                    let len = 1 + rng.below((span.len - skip) as usize) as u32;
                    let first = ids(*span).nth(skip as usize).unwrap();
                    *span = IdSpan::new(first, len);
                }
                spans
            };
            let (ops, mut about) = (some(&deletes), some(&chars));
            if rng.below(3) == 0 {
                about.clear();
            }
            let answers = said.iter().filter(|_| rng.below(3) == 0);
            let answers = answers.map(|&op| IdSpan::new(op, 1)).collect();
            words.push(CrdtRecord::Say(say(op, rng.below(2) == 0, ops, about, answers)));
            said.push(op);
        }
        for peer in peers.iter_mut() {
            rng.shuffle(&mut words);
            words.iter().for_each(|op| peer.receive(op));
        }
        log.extend(words);
        world.assert_converged();
    });
}

#[test]
fn proposed_unit_stays_inactive_until_said_on_and_roundtrips_on_wire() {
    let (mut a, mut b) = pair("Keep 14 days.");
    let del_id = id(2, 1);
    let del_span = IdSpan::new(del_id, 1);
    let proposed_unit = nativeview_crdt::Unit::proposed(del_span);
    assert!(proposed_unit.proposed);
    let delta = nativeview_crdt::NvCrdtDelta::new(
        PeerId(2),
        VersionVector::new(),
        vec![],
    )
    .with_units(vec![nativeview_crdt::Unit::new(span(1, 1, 2)), proposed_unit]);
    let bytes = delta.encode().expect("encode v5");
    let decoded = nativeview_crdt::NvCrdtDelta::decode(&bytes).expect("decode v5");
    assert_eq!(decoded.units, delta.units);

    // Mark delete as proposed before applying: text stays unchanged until Say On.
    for p in [&mut a, &mut b] {
        p.says.propose(del_span);
    }
    let del = record(TextOp::Delete {
        op: del_id,
        steps: DeleteSteps::Once,
        spans: vec![span(1, 6, 2)],
    });
    a.receive(&del);
    b.receive(&del);
    assert_eq!(a.text.as_str(), "Keep 14 days.");
    assert!(!a.says.is_on(TEXT, del_id));

    // Say On activates it.
    let on = CrdtRecord::Say(say(id(1, 50), true, vec![del_span], vec![], vec![]));
    a.receive(&on);
    b.receive(&on);
    assert_eq!(a.text.as_str(), "Keep  days.");
    assert_eq!(a.text, b.text);
    assert!(a.says.is_on(TEXT, del_id));

    // Concurrent Say Off makes it Contested -> inactive (text returns).
    let off = CrdtRecord::Say(say(id(2, 50), false, vec![del_span], vec![], vec![]));
    a.receive(&off);
    b.receive(&off);
    assert_eq!(a.text.as_str(), "Keep 14 days.");
    assert_eq!(a.text, b.text);
}
