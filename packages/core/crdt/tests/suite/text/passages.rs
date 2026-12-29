//! Whether a passage still says what someone saw.

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::{AnchorBias, PassageState, TextAnchor, TextPassage};

use super::harness::{BOLD, LINK, Peer, World, for_seeds};
use super::reference::seen;

fn pair(text: &str) -> (Peer, Peer) {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, text, &mut log);
    b.receive(&log[0]);
    (a, b)
}

fn whole(p: &Peer) -> TextPassage {
    p.text
        .passage_between(TextAnchor::START, TextAnchor::END)
        .expect("the edges are always known")
}

#[test]
fn only_what_happens_inside_or_at_the_edge_counts() {
    let (mut a, mut b) = pair("Payment is due within 14 days.");
    let base = a.text.passage(8..29).unwrap();
    let mut log = Vec::new();
    // Outside separated by characters on both sides.
    b.insert(7, " now", &mut log);
    b.insert(34, "!", &mut log);
    b.insert(0, "* ", &mut log);
    // Typed and deleted again inside.
    b.insert(24, "zz", &mut log);
    b.delete(24..26, &mut log);
    log.iter().for_each(|op| a.receive(op));
    assert_eq!(a.text.as_str(), "* Payment now is due within 14 days.!");
    assert_eq!(a.text.passage_state(&base), PassageState::Same);

    // Whole-paragraph bold crossing both edges is not a local change.
    let mut cross = Vec::new();
    b.mark(0..b.text.len(), BOLD, Some(CrdtValue::Bool(true)), &mut cross);
    a.receive(&cross[0]);
    assert_eq!(a.text.passage_state(&base), PassageState::Same);

    for edit in 0..4 {
        let copy = |p: &Peer| Peer {
            text: p.text.clone(),
            seq: p.seq,
            ..Peer::new(p.id.0)
        };
        let (mut a, mut b) = (copy(&a), copy(&b));
        let mut log = Vec::new();
        match edit {
            0 => b.insert(24, "x", &mut log),
            1 => b.delete(28..30, &mut log),
            2 => b.mark(16..18, LINK, Some(CrdtValue::U32(9)), &mut log),
            // Clearing enclosing bold locally inside the passage IS a change.
            _ => b.mark(16..18, BOLD, None, &mut log),
        }
        a.receive(&log[0]);
        assert_eq!(
            a.text.passage_state(&base),
            PassageState::Changed,
            "edit {edit}"
        );
        // Undone, the passage says the same again.
        b.undo(false, &mut log);
        a.receive(&log[1]);
        assert_eq!(
            a.text.passage_state(&base),
            PassageState::Same,
            "edit {edit}"
        );
    }
}

#[test]
fn a_place_without_text_changes_when_something_is_typed_there() {
    let (mut a, _) = pair("ab");
    let place = a.text.passage(1..1).unwrap();
    let mut log = Vec::new();
    a.insert(0, "x", &mut log);
    a.insert(3, "y", &mut log);
    assert_eq!(a.text.passage_state(&place), PassageState::Same);
    a.insert(2, "!", &mut log);
    assert_eq!(a.text.passage_state(&place), PassageState::Changed);
}

#[test]
fn a_second_delete_of_hidden_text_is_no_change() {
    let (mut a, mut b) = pair("abcdef");
    let mut log = Vec::new();
    a.delete(2..4, &mut log);
    let base = whole(&a);
    let mut from_b = Vec::new();
    b.delete(2..4, &mut from_b);
    b.delete(1..2, &mut from_b);
    a.receive(&from_b[0]);
    assert_eq!(a.text.passage_state(&base), PassageState::Same);
    a.receive(&from_b[1]);
    assert_eq!(a.text.passage_state(&base), PassageState::Changed);
}

/// The word "not" was received before the reader looked, and only became visible afterwards: it
/// hangs below a character that was still missing.
#[test]
fn text_that_arrived_but_waited_is_a_change_once_it_shows() {
    let (mut a, mut b) = pair("is due");
    let mut c = Peer::new(3);
    c.text = a.text.clone();
    let (mut from_c, mut from_b) = (Vec::new(), Vec::new());
    c.insert(3, "X", &mut from_c);
    b.receive(&from_c[0]);
    b.insert(4, "not ", &mut from_b);
    c.delete(3..4, &mut from_c);
    a.receive(&from_c[1]);
    a.receive(&from_b[0]);
    assert_eq!(a.text.as_str(), "is due");
    let base = whole(&a);
    a.receive(&from_c[0]);
    assert_eq!(a.text.as_str(), "is not due");
    assert_eq!(a.text.passage_state(&base), PassageState::Changed);
}

#[test]
fn a_refused_operation_is_a_change() {
    let mut a = Peer::new(1);
    let mut log = Vec::new();
    a.insert(0, "is due", &mut log);
    a.insert(3, "not ", &mut log);
    let base = whole(&a);
    a.retract(&log[1]);
    assert_eq!(a.text.as_str(), "is due");
    assert_eq!(a.text.passage_state(&base), PassageState::Changed);
}

#[test]
fn a_gap_that_closes_directly_at_the_end_is_a_change() {
    let (mut a, mut b) = pair("is due");
    let mut log = Vec::new();
    b.insert(6, "!", &mut log);
    b.insert(3, "not ", &mut log);
    a.receive(&log[1]);
    let base = a.text.passage(0..10).unwrap();
    a.receive(&log[0]);
    assert_eq!(a.text.as_str(), "is not due!");
    assert_eq!(a.text.passage_state(&base), PassageState::Changed);
}

#[test]
fn an_unknown_anchor_has_no_passage() {
    let (mut a, b) = pair("abc");
    let mut log = Vec::new();
    a.insert(3, "d", &mut log);
    // Right outer edge of 1..3 ("bc") is Before('d'), which `b` has not received yet.
    let passage = a.text.passage(1..3).unwrap();
    assert_eq!(b.text.passage_state(&passage), PassageState::Changed);
    assert_eq!(b.text.passage_between(passage.start, passage.end), None);
    // 1..4 ends at TextAnchor::END (known), yet 'd' is missing so passage_state is still Changed.
    let to_end = a.text.passage(1..4).unwrap();
    assert_eq!(b.text.passage_state(&to_end), PassageState::Changed);
    assert!(a.text.passage(1..9).is_err());
    let emoji = Peer::new(1).text.anchor(1, AnchorBias::Left);
    assert!(emoji.is_err());
}

/// "14" with a zero behind it says something else; deleting the neighboring space or word outside
/// does not change "14".
#[test]
fn typing_next_to_passage_changes_it_while_deleting_neighbor_does_not() {
    let (mut a, mut b) = pair("due in 14 days");
    let base = a.text.passage(7..9).unwrap();
    let mut log = Vec::new();
    b.insert(14, " net", &mut log);
    b.insert(6, " only", &mut log);
    b.insert(14, "0", &mut log);
    b.undo(false, &mut log);
    // Deleting the neighboring space leaves the outer edge anchor intact: still Same.
    b.delete(14..15, &mut log);
    b.undo(false, &mut log);
    // Deleting the neighboring word "days" does not change "14" either.
    b.delete(15..19, &mut log);
    b.undo(false, &mut log);
    let states = [
        ("due in 14 days net", PassageState::Same),
        ("due in only 14 days net", PassageState::Same),
        ("due in only 140 days net", PassageState::Changed),
        ("due in only 14 days net", PassageState::Same),
        ("due in only 14days net", PassageState::Same),
        ("due in only 14 days net", PassageState::Same),
        ("due in only 14  net", PassageState::Same),
        ("due in only 14 days net", PassageState::Same),
    ];
    for (op, (text, state)) in log.iter().zip(states) {
        a.receive(op);
        assert_eq!(a.text.as_str(), text);
        assert_eq!(a.text.passage_state(&base), state, "{text}");
    }
    let all = whole(&a);
    b.insert(0, "is ", &mut log);
    a.receive(log.last().unwrap());
    assert_eq!(a.text.passage_state(&all), PassageState::Changed);
}

/// Against the slow answer: compare two stored states character by character.
#[test]
fn the_answer_is_the_comparison_of_two_stored_states() {
    for_seeds(400, |seed| {
        let mut world = World::new(seed);
        world.run(15);
        let who = world.rng.below(world.peers.len());
        let mut bases = Vec::new();
        let (mut same, mut changed) = (0, 0);
        for _ in 0..12 {
            let peer = &world.peers[who];
            let range = peer.range(&mut world.rng).unwrap_or(0..0);
            let passage = peer.text.passage(range).unwrap();
            bases.push((seen(&peer.text, &passage), passage));
            world.run(2);
            world.deliver_some(who);
            let text = &world.peers[who].text;
            for (before, passage) in &bases {
                let is_same = seen(text, passage) == *before;
                let expected = if is_same {
                    PassageState::Same
                } else {
                    PassageState::Changed
                };
                assert_eq!(text.passage_state(passage), expected, "{passage:?}");
                *(if is_same { &mut same } else { &mut changed }) += 1;
            }
        }
        assert_eq!(same + changed, 78);
    });
}

#[test]
fn passage_rejects_inverted_range() {
    let mut seq = nativeview_crdt::TextSeq::new();
    let _ = seq
        .insert(
            0,
            "hello",
            nativeview_crdt::OpId::new(nativeview_crdt::PeerId::new(1), 1),
        )
        .unwrap();
    let (start, end) = (4, 2);
    let err = seq.passage(start..end).expect_err("inverted range must fail");
    assert!(matches!(err, nativeview_crdt::text::TextError::InvalidOp(_)));
}
