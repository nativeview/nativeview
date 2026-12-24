use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::TextOp;

use super::harness::{BOLD, COLOR, LINK, Peer, World, for_seeds, survivors};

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
        let expected = peer.states.clone();
        for _round in 0..2 {
            for state in expected.iter().rev().skip(1) {
                assert!(peer.undo(false, &mut log));
                peer.text.check_invariants();
                assert_eq!(&peer.look(), state);
            }
            assert!(!peer.undo(false, &mut log));
            for state in &expected[1..] {
                assert!(peer.undo(true, &mut log));
                assert_eq!(&peer.look(), state);
            }
            assert!(!peer.undo(true, &mut log));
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

    // Undoing the insert as well leaves only B's text.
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
    a.insert(0, "keep both drop", &mut log);
    b.receive(&log[0]);
    // The deletes overlap on "both".
    let mut from_b = Vec::new();
    b.delete(5..14, &mut from_b);
    a.delete(0..9, &mut log);
    a.receive(&from_b[0]);
    b.receive(&log[1]);
    assert_eq!(a.text.as_str(), "");
    a.undo(false, &mut log);
    b.receive(&log[2]);
    assert_eq!(a.text.as_str(), "keep ");
    assert_eq!(a.text, b.text);
    b.undo(false, &mut from_b);
    a.receive(&from_b[1]);
    assert_eq!(a.text.as_str(), "keep both drop");
    // Redo lets one's own delete count again, and only that.
    a.undo(true, &mut log);
    b.receive(&log[3]);
    assert_eq!(a.text.as_str(), " drop");
    assert_eq!(a.text, b.text);
}

#[test]
fn an_undone_insert_stays_undone_when_someone_elses_delete_of_it_is_undone() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, "keep", &mut log);
    a.insert(4, " typo", &mut log);
    log.iter().for_each(|op| b.receive(op));
    let mut from_b = Vec::new();
    b.delete(4..9, &mut from_b);
    a.receive(&from_b[0]);
    // Nothing visible happens, and the step is still used up: "keep" must not go instead.
    assert!(a.undo(false, &mut log));
    assert_eq!(a.text.as_str(), "keep");
    b.receive(&log[2]);
    b.undo(false, &mut from_b);
    a.receive(&from_b[1]);
    assert_eq!(b.text.as_str(), "keep");
    assert_eq!(a.text, b.text);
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

    // One character alone: the anchors sit on it.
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
fn undoing_everything_of_one_person_leaves_what_the_others_did() {
    for_seeds(200, |seed| {
        let mut world = World::new(seed);
        world.undo = false;
        world.run(30);
        world.deliver_all();
        let mut log = Vec::new();
        while world.peers[0].undo(false, &mut log) {}
        for op in &log {
            for peer in &mut world.peers[1..] {
                peer.receive(op);
            }
        }
        let others: Vec<TextOp> = world
            .log
            .iter()
            .filter(|op| op.op_ids().id.peer.0 != 1)
            .cloned()
            .collect();
        world.log.extend(log);
        world.assert_converged();
        assert_eq!(world.survivors(), survivors(&others));
        let text = &world.peers[0].text;
        assert!(text.marks().all(|m| m.op.peer.0 != 1));
    });
}

#[test]
fn joined_edits_are_undone_together() {
    use nativeview_crdt::text::{TextHistory, TextSeq};
    use nativeview_crdt::{OpId, PeerId};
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
        text.revert(undo, OpId::new(PeerId(1), seq), &mut Vec::new())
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

#[test]
fn a_held_down_backspace_is_one_undo_operation() {
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    p.insert(0, "typed 🚀e\u{301}", &mut log);
    let mut history = nativeview_crdt::text::TextHistory::<()>::new();
    for i in 0..5 {
        let text = p.text.as_str();
        let last = text.chars().next_back().map_or(0, char::len_utf8);
        let edit = p.text.delete(text.len() - last..text.len(), p.next_id());
        let edit = edit.unwrap();
        history.record((), edit.undo, i > 0);
        p.seq += 1;
    }
    assert_eq!(p.text.as_str(), "type");
    let mut ops = 0;
    let acted = history.undo(|(), undo| {
        ops += 1;
        p.text.revert(undo, p.next_id(), &mut Vec::new())
    });
    assert_eq!((acted, ops), (Ok(true), 1));
    assert_eq!(p.text.as_str(), "typed 🚀e\u{301}");
}

#[test]
fn refused_operations_leave_the_history() {
    use nativeview_crdt::text::{IdSpan, TextHistory};
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    let mut history = TextHistory::<&str>::new();
    p.insert(0, "mine", &mut log);
    history.record(
        "a",
        nativeview_crdt::text::TextUndo::Remove(vec![log[0].op_ids()]),
        false,
    );
    let edit = p.text.delete(0..2, p.next_id()).unwrap();
    history.record("a", edit.undo, false);
    p.text.retract(&edit.op, &mut Vec::new());
    assert_eq!(p.text.as_str(), "mine");
    // Another text with the same ids is not meant.
    history.forget(&"b", edit.op.op_ids());
    let mut left = history.clone();
    left.forget(&"a", edit.op.op_ids());
    let steps = |mut h: TextHistory<&str>| {
        let mut n = 0;
        while h.undo(|_, _| Ok::<_, ()>(None)) == Ok(true) {
            n += 1;
        }
        n
    };
    assert_eq!((steps(history), steps(left.clone())), (2, 1));
    // Half of a run of typing: the other half can still be undone.
    left.forget(&"a", IdSpan::new(log[0].op_ids().id, 2));
    let mut undone = Vec::new();
    let acted = left.undo(|_, undo| {
        undone.push(undo.clone());
        Ok::<_, ()>(None)
    });
    assert_eq!(acted, Ok(true));
    match undone.as_slice() {
        [nativeview_crdt::text::TextUndo::Remove(spans)] => {
            assert_eq!((spans[0].id.seq, spans[0].len), (3, 2));
        }
        other => panic!("{other:?}"),
    }
}
