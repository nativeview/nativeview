//! Taking operations back: what returns is what was there, whoever did what in between.

use nativeview_crdt::text::{
    AnchorBias, DeleteSteps, IdSpan, PassageState, TextAnchor, TextApply, TextBody, TextError,
    TextFill, TextOp, TextSeq,
};
use nativeview_crdt::{CrdtValue, OpId, PeerId, VersionVector};

use super::harness::{LINK, Peer, World, for_seeds, ids, seen};

fn pair(text: &str) -> (Peer, Peer) {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, text, &mut log);
    b.receive(&log[0]);
    (a, b)
}

fn send(ops: &[TextOp], to: &mut Peer) {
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
    b.restore(&[two], &mut from_b);
    match &from_b[0] {
        TextOp::TakeBack {
            taken: true,
            targets,
            chars,
            fill,
            ..
        } => {
            assert_eq!(targets, &[from_a[0].op_ids()]);
            assert_eq!(chars, &[two]);
            assert!(fill.is_empty());
        }
        other => panic!("{other:?}"),
    }
    a.receive(&from_b[0]);
    assert_eq!(a.text.as_str(), "two");
    assert_eq!(a.text, b.text);
    let left = a.text.deletions();
    assert_eq!(a.text.text_of(&left[0].chars), "one  three");
    // Nothing is deleted there any more, so there is nothing to restore.
    assert_eq!(
        b.text.restore(&[two], b.next_id(), &mut Vec::new()),
        Ok(None)
    );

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
    let sealed = a.text.seal(&log[0]).expect("something to keep back");
    assert!(!format!("{sealed:?}").contains("secret"), "{sealed:?}");
    a.text.check_invariants();
    let delta = a.text.full_delta_since(&b.version());
    assert!(!format!("{delta:?}").contains("secret"), "{delta:?}");
    send(&delta, &mut b);
    assert_eq!(a.text, b.text);
    // Nobody else can bring it back, and its author's text cannot be made up by others.
    assert!(b.text.deletions().is_empty());
    let forged = TextOp::TakeBack {
        op: b.next_id(),
        taken: true,
        targets: vec![log[1].op_ids()],
        chars: vec![log[0].op_ids()],
        fill: vec![TextFill {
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
    b.receive(&log[2]);
    assert_eq!(b.text.as_str(), "sent. secret");
    // Whoever catches up later gets it either way.
    let mut late = TextSeq::new();
    for op in b.text.delta_since(&VersionVector::new()) {
        late.apply(&op, &mut Vec::new()).unwrap();
    }
    let mut behind = TextSeq::new();
    let known = |op: &TextOp| op.op_ids().last().seq <= log[1].op_ids().id.seq;
    for op in delta
        .iter()
        .chain(&b.text.delta_since(&VersionVector::new())[1..])
    {
        if known(op) || matches!(op, TextOp::TakeBack { .. }) {
            behind.apply(op, &mut Vec::new()).unwrap();
        }
    }
    assert_eq!(late, a.text);
    assert_eq!(late.as_str(), "sent. secret");

    // Refused by the room: it is private again, here and there.
    a.text.retract(&log[2], &mut Vec::new());
    a.text.check_invariants();
    assert_eq!(a.text.as_str(), "sent.");
    let delta = a.text.full_delta_since(&VersionVector::new());
    assert!(!format!("{delta:?}").contains("secret"), "{delta:?}");

    // Starting over from what the others have keeps it, and nothing else.
    a.text.reset();
    assert_eq!((a.text.as_str(), a.text.run_count()), ("", 0));
    for op in &delta {
        a.text.apply(op, &mut Vec::new()).unwrap();
    }
    a.text.check_invariants();
    let undo = a
        .text
        .restore(&[log[0].op_ids()], a.next_id(), &mut Vec::new());
    assert!(undo.unwrap().is_some());
    assert_eq!(a.text.as_str(), "sent. secret");

    // What the others got to know in the meantime is taken from them.
    a.text.reset();
    for op in b.text.delta_since(&VersionVector::new()) {
        a.text.apply(&op, &mut Vec::new()).unwrap();
    }
    a.text.check_invariants();
    assert_eq!(a.text, b.text);
}

#[test]
fn a_refused_undo_restores_what_its_author_said_before() {
    let (mut a, _) = pair("abcdef");
    let mut log = Vec::new();
    a.delete(1..5, &mut log);
    for redo in [false, true, false] {
        a.undo(redo, &mut log);
    }
    assert_eq!(a.text.as_str(), "abcdef");
    for expected in ["af", "abcdef", "af"] {
        let last = log.pop().unwrap();
        a.text.retract(&last, &mut Vec::new());
        a.text.check_invariants();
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
        a.text.retract(op, &mut Vec::new());
        a.text.check_invariants();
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
    a.text.retract(&log[0], &mut Vec::new());
    a.text.check_invariants();
    assert_eq!(a.text.text_of(&[log[0].op_ids()]), "");
    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "x");
}

#[test]
fn impossible_statements_are_refused() {
    let id = |peer, seq| OpId::new(PeerId(peer), seq);
    let span = |peer, seq, len| IdSpan::new(id(peer, seq), len);
    let mut seq = TextSeq::new();
    seq.insert(0, "abcdef", id(1, 1)).unwrap();
    let take_back = |targets, chars| TextOp::TakeBack {
        op: id(2, 5),
        taken: true,
        targets,
        chars,
        fill: Vec::new(),
    };
    let delete = |spans| TextOp::Delete {
        op: id(2, 1),
        steps: DeleteSteps::Once,
        spans,
    };
    for op in [
        delete(vec![span(1, 1, 3), span(1, 3, 1)]),
        delete(vec![span(1, 1, 3), span(2, 1, 1)]),
        take_back(vec![span(2, 4, 2)], vec![]),
        take_back(vec![span(2, 1, 1), span(2, 1, 1)], vec![]),
        take_back(vec![span(2, 1, 1)], vec![span(1, 0, 1)]),
    ] {
        let refused = seq.apply(&op, &mut Vec::new());
        assert!(matches!(refused, Err(TextError::InvalidOp(_))), "{op:?}");
    }
    // A statement about characters the delete does not cover, or about something that is no
    // delete, has no effect.
    seq.apply(&delete(vec![span(1, 2, 2)]), &mut Vec::new())
        .unwrap();
    let outside = take_back(vec![span(2, 1, 1)], vec![span(1, 1, 1), span(1, 3, 4)]);
    seq.apply(&outside, &mut Vec::new()).unwrap();
    assert_eq!(seq.as_str(), "acdef");
    let about_itself = TextOp::TakeBack {
        op: id(3, 1),
        taken: true,
        targets: vec![span(2, 5, 1)],
        chars: vec![span(1, 1, 6)],
        fill: Vec::new(),
    };
    assert_eq!(
        seq.apply(&about_itself, &mut Vec::new()),
        Ok(TextApply::Applied)
    );
    assert_eq!(seq.as_str(), "acdef");
    seq.check_invariants();
}

/// Statements of three peers about deletes of any shape, limited to any characters, in any order.
#[test]
fn random_statements_agree_with_the_rule_applied_character_by_character() {
    for_seeds(300, |seed| {
        let mut world = World::new(seed);
        world.run(12);
        world.deliver_all();
        let World {
            rng, peers, log, ..
        } = &mut world;
        let deletes: Vec<IdSpan> = log
            .iter()
            .filter(|op| matches!(op, TextOp::Delete { .. }))
            .map(TextOp::op_ids)
            .collect();
        let chars: Vec<IdSpan> = log
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    TextOp::Insert {
                        body: TextBody::Text(_),
                        ..
                    }
                )
            })
            .map(TextOp::op_ids)
            .collect();
        if deletes.is_empty() {
            return;
        }
        let mut words = Vec::new();
        for n in 0..12 {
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
            let (targets, about) = (some(&deletes), some(&chars));
            words.push(TextOp::TakeBack {
                op: OpId::new(PeerId(70 + rng.below(3) as u64), 1 + n),
                taken: rng.below(3) > 0,
                targets,
                chars: about,
                fill: Vec::new(),
            });
        }
        for peer in peers.iter_mut() {
            rng.shuffle(&mut words);
            words.iter().for_each(|op| peer.receive(op));
        }
        log.extend(words);
        world.assert_converged();
    });
}
