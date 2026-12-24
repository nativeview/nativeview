use nativeview_crdt::CrdtValue;

use super::harness::{BOLD, COLOR, LINK, Peer, World, for_seeds};

#[test]
fn alone_undo_walks_back_through_every_state_and_redo_forward_again() {
    for_seeds(200, |seed| {
        let mut world = World::new(seed);
        world.undo = false;
        world.peers.truncate(1);
        for _ in 0..25 {
            world.step();
        }
        let mut log = Vec::new();
        let peer = &mut world.peers[0];
        // An edit without a visible effect may or may not take a step of its own.
        let mut expected = peer.states.clone();
        expected.dedup();
        for _round in 0..2 {
            for redo in [false, true] {
                let mut seen = vec![peer.look()];
                loop {
                    let from = log.len();
                    if !peer.undo(redo, &mut log) {
                        break;
                    }
                    peer.text.check_invariants();
                    let state = peer.look();
                    if seen.last() == Some(&state) {
                        continue;
                    }
                    let at = if redo {
                        seen.len()
                    } else {
                        expected.len() - 1 - seen.len()
                    };
                    assert_eq!(state, expected[at], "redo: {redo}, {:#?}", &log[from..]);
                    seen.push(state);
                }
                assert_eq!(seen.len(), expected.len());
            }
        }
    });
}

#[test]
fn undo_step_by_step_visits_the_states_in_reverse() {
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    let mut states = vec![String::new()];
    let mut edit = |p: &mut Peer, f: &dyn Fn(&mut Peer, &mut Vec<_>)| {
        f(p, &mut log);
        states.push(p.text.as_str().to_owned());
    };
    edit(&mut p, &|p, l| p.insert(0, "abc", l));
    edit(&mut p, &|p, l| p.delete(1..2, l));
    edit(&mut p, &|p, l| p.insert(1, "XY", l));
    edit(&mut p, &|p, l| p.delete(0..4, l));
    edit(&mut p, &|p, l| p.insert(0, "z", l));
    let mut log = Vec::new();
    for state in states.iter().rev().skip(1) {
        assert!(p.undo(false, &mut log));
        assert_eq!(p.text.as_str(), state);
    }
    assert!(!p.undo(false, &mut log));
    for state in &states[1..] {
        assert!(p.undo(true, &mut log));
        assert_eq!(p.text.as_str(), state);
    }
    // A new edit ends the redo line.
    p.undo(false, &mut log);
    p.insert(0, "!", &mut log);
    assert!(!p.undo(true, &mut log));
}

#[test]
fn undo_keeps_what_others_typed_and_deleted() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, "hello world", &mut log);
    b.receive(&log[0]);

    // A deletes everything while B types into the middle.
    let mut from_b = Vec::new();
    b.insert(6, "big ", &mut from_b);
    a.delete(0..11, &mut log);
    a.receive(&from_b[0]);
    assert_eq!(a.text.as_str(), "big ");
    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "hello big world");

    // Undoing the insert as well leaves only B's text, although "hello world" has new ids now.
    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "big ");
    a.undo(true, &mut log);
    a.undo(true, &mut log);
    assert_eq!(a.text.as_str(), "big ");
    for op in &log[1..] {
        b.receive(op);
    }
    assert_eq!(a.text, b.text);
}

#[test]
fn undo_does_not_bring_back_what_someone_else_deleted() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, "keep drop", &mut log);
    b.receive(&log[0]);
    let mut from_b = Vec::new();
    b.delete(4..9, &mut from_b);
    a.receive(&from_b[0]);
    a.insert(4, "!", &mut log);
    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "keep");
}

#[test]
fn undoing_a_mark_restores_the_value_below_and_respects_later_marks_of_others() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    let value = |n| Some(CrdtValue::U32(n));
    a.insert(0, "0123456789", &mut log);
    a.mark(0..6, COLOR, value(1), &mut log);
    a.mark(3..9, COLOR, value(2), &mut log);
    log.iter().for_each(|op| b.receive(op));
    let mut from_b = Vec::new();
    b.mark(4..5, COLOR, value(3), &mut from_b);
    a.receive(&from_b[0]);
    a.undo(false, &mut log);
    let colors = |p: &Peer| {
        p.text
            .mark_spans()
            .iter()
            .map(|s| (s.start, s.end, s.value.clone()))
            .collect::<Vec<_>>()
    };
    let v = CrdtValue::U32;
    assert_eq!(colors(&a), [(0, 4, v(1)), (4, 5, v(3)), (5, 6, v(1))]);
    a.undo(false, &mut log);
    assert_eq!(colors(&a), [(4, 5, v(3))]);
    a.undo(true, &mut log);
    a.undo(true, &mut log);
    assert_eq!(
        colors(&a),
        [(0, 3, v(1)), (3, 4, v(2)), (4, 5, v(3)), (5, 9, v(2))]
    );
}

#[test]
fn restored_text_keeps_its_formatting_and_its_surrounding_anchors() {
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    let on = || Some(CrdtValue::Bool(true));
    p.insert(0, "see the link here", &mut log);
    p.mark(8..12, LINK, on(), &mut log);
    p.mark(10..17, BOLD, on(), &mut log);
    let before = p.text.mark_spans();
    let link = p.text.marks().find(|m| m.kind == LINK.id).unwrap().clone();
    p.delete(6..14, &mut log);
    assert!(p.text.resolve(&link.start).unwrap().gone);
    p.undo(false, &mut log);
    assert_eq!(p.text.as_str(), "see the link here");
    assert_eq!(p.text.mark_spans(), before);

    // One character alone has no inside to return to; its formatting is set again.
    let mut p = Peer::new(1);
    p.insert(0, "abc", &mut log);
    p.mark(1..2, LINK, on(), &mut log);
    let before = p.text.mark_spans();
    p.delete(1..2, &mut log);
    p.undo(false, &mut log);
    assert_eq!(p.text.mark_spans(), before);
    // Undoing the link still finds it.
    p.undo(false, &mut log);
    assert_eq!(p.text.mark_spans(), []);
}

#[test]
fn undo_reverts_only_own_edits_in_random_histories() {
    for_seeds(200, |seed| {
        let mut world = World::new(seed);
        world.undo = false;
        world.run(30);
        world.deliver_all();
        // Undo everything of peer 1: none of its characters is left, all others are untouched.
        let others = |w: &World| {
            w.survivors()
                .into_iter()
                .filter(|(id, _)| id.peer.0 != 1)
                .collect::<Vec<_>>()
        };
        let mut log = Vec::new();
        while world.peers[0].undo(false, &mut log) {}
        let deleted_by_one: Vec<_> = world
            .log
            .iter()
            .filter_map(|op| match op {
                nativeview_crdt::text::TextOp::Delete { op, .. } if op.peer.0 == 1 => Some(*op),
                _ => None,
            })
            .collect();
        for op in &log {
            for peer in &mut world.peers[1..] {
                peer.receive(op);
            }
        }
        world.log.extend(log);
        world.assert_converged();
        let text = &world.peers[0].text;
        if deleted_by_one.is_empty() {
            assert!(text.visible_spans().all(|s| s.id.peer.0 != 1));
        }
        let left: Vec<_> = others(&world);
        assert!(left.iter().all(|(id, _)| text.contains_id(*id)));
    });
}

#[test]
fn joined_edits_are_undone_together() {
    use nativeview_crdt::text::{TextHistory, TextSeq};
    use nativeview_crdt::{HlcTimestamp, OpId, PeerId};
    let mut text = TextSeq::new();
    let mut history = TextHistory::<&str>::new();
    let mut seq = 1;
    for (i, c) in "word".chars().enumerate() {
        let id = OpId::new(PeerId(1), seq);
        let insert = text.insert(i, c.encode_utf8(&mut [0; 4]), id).unwrap();
        history.record("body", insert.undo(), i > 0);
        seq += 1;
    }
    let acted = history.undo(|key, undo| {
        assert_eq!(*key, "body");
        let first = OpId::new(PeerId(1), seq);
        text.revert(undo, first, HlcTimestamp::ZERO, &mut Vec::new())
    });
    assert_eq!(acted, Ok(true));
    assert!(text.is_empty());
    assert!(!history.can_undo() && history.can_redo());
}

#[test]
fn undoing_a_mark_on_restored_text_finds_the_value_below() {
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    p.insert(0, "abc", &mut log);
    p.mark(0..3, COLOR, Some(CrdtValue::U32(1)), &mut log);
    p.mark(1..2, COLOR, Some(CrdtValue::U32(2)), &mut log);
    p.delete(0..3, &mut log);
    for _ in 0..2 {
        p.undo(false, &mut log);
        p.undo(false, &mut log);
        let spans = p.text.mark_spans();
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start, spans[0].end), (0, 3));
        assert_eq!(spans[0].value, CrdtValue::U32(1));
        p.undo(true, &mut log);
        assert_eq!(p.text.mark_spans().len(), 3);
        p.undo(true, &mut log);
        assert!(p.text.is_empty());
    }
}

#[test]
fn text_deleted_in_two_steps_returns_in_the_original_order() {
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    p.insert(0, "abcdef", &mut log);
    p.insert(3, "XY", &mut log);
    p.delete(3..5, &mut log);
    p.delete(0..6, &mut log);
    p.undo(false, &mut log);
    assert_eq!(p.text.as_str(), "abcdef");
    p.undo(false, &mut log);
    assert_eq!(p.text.as_str(), "abcXYdef");
}
