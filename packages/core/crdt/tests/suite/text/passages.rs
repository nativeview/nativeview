//! Whether a passage still says what someone saw.

use nativeview_crdt::OpId;
use nativeview_crdt::text::{AnchorBias, PassageState, TextAnchor, TextPassage, TextSeq};

use super::harness::{BOLD, Peer, World, for_seeds, seen};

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
fn only_what_happens_inside_counts() {
    let (mut a, mut b) = pair("Payment is due within 14 days.");
    let base = a.text.passage(8..29).unwrap();
    let mut log = Vec::new();
    // Directly outside on both sides, and far away.
    b.insert(8, "now ", &mut log);
    b.insert(33, "!", &mut log);
    b.insert(0, "* ", &mut log);
    // Typed and deleted again inside.
    b.insert(20, "zz", &mut log);
    b.delete(20..22, &mut log);
    log.iter().for_each(|op| a.receive(op));
    assert_eq!(a.text.as_str(), "* Payment now is due within 14 days!.");
    assert_eq!(a.text.passage_state(&base), PassageState::EdgeChanged);
    let base = a.text.passage(14..35).unwrap();

    for edit in 0..3 {
        let copy = |p: &Peer| Peer {
            text: p.text.clone(),
            seq: p.seq,
            ..Peer::new(p.id.0)
        };
        let (mut a, mut b) = (copy(&a), copy(&b));
        let mut log = Vec::new();
        match edit {
            0 => b.insert(20, "x", &mut log),
            1 => b.delete(28..30, &mut log),
            _ => {
                let bold = Some(nativeview_crdt::CrdtValue::Bool(true));
                b.mark(16..18, BOLD, bold, &mut log);
            }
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
    a.text.retract(&log[1], &mut Vec::new());
    assert_eq!(a.text.as_str(), "is due");
    assert_eq!(a.text.passage_state(&base), PassageState::Changed);
}

#[test]
fn a_gap_that_closes_elsewhere_is_no_change() {
    let (mut a, mut b) = pair("is due");
    let mut log = Vec::new();
    b.insert(6, "!", &mut log);
    b.insert(3, "not ", &mut log);
    a.receive(&log[1]);
    let base = a.text.passage(0..10).unwrap();
    a.receive(&log[0]);
    assert_eq!(a.text.as_str(), "is not due!");
    assert_eq!(a.text.passage_state(&base), PassageState::EdgeChanged);
}

#[test]
fn an_unknown_anchor_has_no_passage() {
    let (mut a, b) = pair("abc");
    let mut log = Vec::new();
    a.insert(3, "d", &mut log);
    let passage = a.text.passage(1..4).unwrap();
    assert_eq!(b.text.passage_state(&passage), PassageState::Changed);
    assert_eq!(b.text.passage_between(passage.start, passage.end), None);
    assert!(a.text.passage(1..9).is_err());
    let emoji = Peer::new(1).text.anchor(1, AnchorBias::Left);
    assert!(emoji.is_err());
}

/// "14" with a zero behind it says something else, although nobody touched the "14".
#[test]
fn text_directly_next_to_a_passage_changes_its_edge() {
    let (mut a, mut b) = pair("due in 14 days");
    let base = a.text.passage(7..9).unwrap();
    let mut log = Vec::new();
    b.insert(14, " net", &mut log);
    b.insert(6, " only", &mut log);
    b.insert(14, "0", &mut log);
    b.undo(false, &mut log);
    b.delete(14..15, &mut log);
    b.undo(false, &mut log);
    let states = [
        ("due in 14 days net", PassageState::Same),
        ("due in only 14 days net", PassageState::Same),
        ("due in only 140 days net", PassageState::EdgeChanged),
        ("due in only 14 days net", PassageState::Same),
        ("due in only 14days net", PassageState::EdgeChanged),
        ("due in only 14 days net", PassageState::Same),
    ];
    for (op, (text, state)) in log.iter().zip(states) {
        a.receive(op);
        assert_eq!(a.text.as_str(), text);
        assert_eq!(a.text.passage_state(&base), state, "{text}");
    }
    let all = whole(&a);
    b.insert(0, "is ", &mut log);
    a.receive(&log[6]);
    assert_eq!(a.text.passage_state(&all), PassageState::Changed);
}

/// Characters next to a passage, one by one.
fn around(text: &TextSeq, passage: &TextPassage) -> Option<(Option<OpId>, Option<OpId>)> {
    let range = text.resolve_range(&passage.start, &passage.end)?;
    let ids: Vec<OpId> = text
        .visible_spans()
        .flat_map(|s| (0..s.len).map(move |i| OpId::new(s.id.peer, s.id.seq + u64::from(i))))
        .collect();
    let chars = |to: usize| text.as_str()[..to].chars().count();
    let before = chars(range.start).checked_sub(1).map(|ix| ids[ix]);
    Some((before, ids.get(chars(range.end)).copied()))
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
            let edges = around(&peer.text, &passage);
            bases.push((seen(&peer.text, &passage), edges, passage));
            world.run(2);
            world.deliver_some(who);
            let text = &world.peers[who].text;
            for (before, edges, passage) in &bases {
                let is_same = seen(text, passage) == *before;
                let expected = match is_same {
                    false => PassageState::Changed,
                    true if around(text, passage) == *edges => PassageState::Same,
                    true => PassageState::EdgeChanged,
                };
                assert_eq!(text.passage_state(passage), expected, "{passage:?}");
                *(if is_same { &mut same } else { &mut changed }) += 1;
            }
        }
        assert_eq!(same + changed, 78);
    });
}
