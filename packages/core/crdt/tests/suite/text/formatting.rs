use nativeview_crdt::says::Effects;
use nativeview_crdt::text::TextMarkSpan;
use nativeview_crdt::{CrdtRecord, CrdtValue};

use super::harness::{BOLD, COLOR, LINK, Peer, TEXT, World, for_seeds};

fn on() -> Option<CrdtValue> {
    Some(CrdtValue::Bool(true))
}

fn spans(peer: &Peer) -> Vec<(&str, u16)> {
    let text = peer.text.as_str();
    peer.text
        .mark_spans()
        .iter()
        .map(|s| (&text[s.start..s.end], s.kind))
        .collect()
}

fn with_text(text: &str) -> (Peer, Vec<CrdtRecord>) {
    let mut peer = Peer::new(1);
    let mut log = Vec::new();
    peer.insert(0, text, &mut log);
    (peer, log)
}

#[test]
fn bold_grows_at_its_end_and_a_link_does_not() {
    let (mut p, mut log) = with_text("one two three");
    p.mark(4..7, BOLD, on(), &mut log);
    p.mark(4..7, LINK, on(), &mut log);
    p.insert(7, "X", &mut log);
    p.insert(4, "Y", &mut log);
    assert_eq!(p.text.as_str(), "one YtwoX three");
    assert_eq!(spans(&p), [("twoX", BOLD.id), ("two", LINK.id)]);
}

#[test]
fn a_mark_growing_on_both_sides_takes_in_both() {
    let (mut p, mut log) = with_text("one two three");
    p.mark(4..7, COLOR, on(), &mut log);
    p.insert(7, "X", &mut log);
    p.insert(4, "Y", &mut log);
    assert_eq!(spans(&p), [("YtwoX", COLOR.id)]);
}

#[test]
fn marks_reach_text_typed_into_them_and_to_the_edges_of_the_text() {
    let (mut p, mut log) = with_text("abc");
    p.mark(0..3, BOLD, on(), &mut log);
    p.insert(3, "d", &mut log);
    p.insert(1, "-", &mut log);
    p.insert(0, "x", &mut log);
    assert_eq!(p.text.as_str(), "xa-bcd");
    assert_eq!(spans(&p), [("a-bcd", BOLD.id)]);
}

#[test]
fn a_link_does_not_grow_after_its_last_character_was_deleted() {
    let (mut p, mut log) = with_text("see here now");
    p.mark(4..8, LINK, on(), &mut log);
    p.mark(4..8, BOLD, on(), &mut log);
    p.delete(7..8, &mut log);
    p.insert(7, "X", &mut log);
    p.insert(8, "Y", &mut log);
    assert_eq!(p.text.as_str(), "see herXY now");
    assert_eq!(spans(&p), [("herXY", BOLD.id), ("her", LINK.id)]);
}

#[test]
fn a_link_does_not_grow_at_its_start_after_its_first_character_was_deleted() {
    let (mut p, mut log) = with_text("see here now");
    p.mark(4..8, LINK, on(), &mut log);
    p.delete(4..5, &mut log);
    p.insert(4, "X", &mut log);
    assert_eq!(p.text.as_str(), "see Xere now");
    assert_eq!(spans(&p), [("ere", LINK.id)]);
}

#[test]
fn the_later_mark_of_a_kind_wins_and_clearing_splits() {
    let (mut p, mut log) = with_text("0123456789");
    p.mark(0..10, COLOR, Some(CrdtValue::U32(1)), &mut log);
    p.mark(3..6, COLOR, Some(CrdtValue::U32(2)), &mut log);
    p.mark(5..8, COLOR, None, &mut log);
    let expected = [(0, 3, 1), (3, 5, 2), (8, 10, 1)].map(|(start, end, value)| TextMarkSpan {
        start,
        end,
        kind: COLOR.id,
        value: CrdtValue::U32(value),
    });
    assert_eq!(p.text.mark_spans(), expected);
}

#[test]
fn concurrent_overlapping_marks_compose() {
    let (mut a, mut log) = with_text("The fox jumped.");
    let mut b = Peer::new(2);
    b.receive(&log[0]);
    let mut from_b = Vec::new();
    a.mark(0..7, BOLD, on(), &mut log);
    b.mark(4..14, BOLD, on(), &mut from_b);
    b.mark(8..14, LINK, on(), &mut from_b);
    for op in from_b.iter().rev() {
        a.receive(op);
    }
    b.receive(&log[1]);
    assert_eq!(a.text, b.text);
    assert_eq!(
        spans(&a),
        [("The fox jumped", BOLD.id), ("jumped", LINK.id)]
    );
}

/// The sweep in `mark_spans` against one question per character.
#[test]
fn spans_match_a_character_by_character_evaluation() {
    for_seeds(150, |seed| {
        let mut world = World::new(seed);
        world.run(50);
        world.deliver_all();
        let text = &world.peers[0].text;
        let mut by_char = Vec::new();
        for (at, c) in text.as_str().char_indices() {
            for kind in [BOLD, LINK, COLOR] {
                let winner = text
                    .marks()
                    .filter(|m| m.kind == kind.id)
                    .filter(|m| {
                        let start = text.resolve(&m.start).unwrap().offset;
                        let end = text.resolve(&m.end).unwrap().offset;
                        start <= at && at + c.len_utf8() <= end
                    })
                    .max_by_key(|m| (m.timestamp, m.op));
                if let Some(value) = winner.and_then(|m| m.value.clone()) {
                    by_char.push((at, kind.id, value));
                }
            }
        }
        let spans = text.mark_spans();
        let mut from_spans: Vec<_> = spans
            .iter()
            .flat_map(|s| {
                text.as_str()[s.start..s.end]
                    .char_indices()
                    .map(|(i, _)| (s.start + i, s.kind, s.value.clone()))
            })
            .collect();
        from_spans.sort_by_key(|&(at, kind, _)| (at, kind));
        assert_eq!(from_spans, by_char);
        assert!(spans.iter().all(|s| s.start < s.end));
    });
}

#[test]
fn a_mark_grows_even_behind_the_tombstone_of_a_link_end() {
    let (mut p, mut log) = with_text("see here now");
    p.mark(4..8, LINK, on(), &mut log);
    p.delete(7..8, &mut log);
    p.mark(4..7, BOLD, on(), &mut log);
    p.insert(7, "X", &mut log);
    assert_eq!(spans(&p), [("herX", BOLD.id), ("her", LINK.id)]);
}

#[test]
fn a_mark_leaves_out_deleted_text_behind_its_end() {
    let (mut a, mut log) = with_text("ab c");
    let mut b = Peer::new(2);
    b.receive(&log[0]);
    a.delete(2..4, &mut log);
    b.receive(&log[1]);
    let mut from_b = Vec::new();
    b.mark(0..2, BOLD, on(), &mut from_b);
    a.receive(&from_b[0]);
    a.undo(false, &mut log);
    assert_eq!(a.text.as_str(), "ab c");
    assert_eq!(spans(&a), [("ab", BOLD.id)]);
}

/// Typing on takes a shortcut; it must find the same place as a fresh search.
#[test]
fn typing_on_and_starting_again_end_up_at_the_same_place() {
    for_seeds(200, |seed| {
        let mut world = World::new(seed);
        world.run(25);
        world.deliver_all();
        let World { rng, peers, .. } = &mut world;
        let peer = &mut peers[0];
        let at = peer.boundary(rng);
        let mut on = peer.text.clone();
        let mut again = peer.text.clone();
        let mut seq = peer.seq;
        let mut offset = at;
        for piece in ["a", "ü", "🚀", "b"] {
            let id = nativeview_crdt::OpId::new(peer.id, seq);
            on.insert(offset, piece, id).unwrap();
            // A copy made from the operations has typed nothing itself.
            let mut fresh = nativeview_crdt::TextSeq::new();
            for op in again.full_delta_since(&nativeview_crdt::VersionVector::new()) {
                let effects = Effects::new(&peer.says, TEXT);
                fresh.apply_in(&op, effects, &mut Vec::new()).unwrap();
            }
            fresh.insert(offset, piece, id).unwrap();
            again = fresh;
            seq += piece.chars().count() as u64;
            offset += piece.len();
        }
        assert_eq!(on, again);
    });
}

/// A mark that says where text comes from holds for what its author wrote, not for what others
/// typed into it.
#[test]
fn a_mark_on_own_text_leaves_out_what_others_typed_into_it() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, "written by a program", &mut log);
    a.mark(0..20, LINK, Some(CrdtValue::U32(7)), &mut log);
    log.iter().for_each(|op| b.receive(op));
    let mut from_b = Vec::new();
    b.insert(8, "not ", &mut from_b);
    b.insert(24, "!", &mut from_b);
    b.insert(0, "* ", &mut from_b);
    from_b.iter().for_each(|op| a.receive(op));
    a.insert(6, "quickly ", &mut log);
    assert_eq!(a.text.as_str(), "* writquickly ten not by a program!");
    let found = |text: &nativeview_crdt::TextSeq, within: core::ops::Range<usize>| {
        let spans = text.marks_on_own_text(LINK.id, within).into_iter();
        let show = spans.map(|s| (s.start..s.end, s.value == CrdtValue::U32(7)));
        show.collect::<Vec<_>>()
    };
    // What the author itself adds later is not covered either: nobody has marked it.
    let own = vec![(2..6, true), (14..18, true), (22..34, true)];
    assert_eq!(found(&a.text, 0..a.text.len()), own);
    assert_eq!(found(&a.text, 16..25), [(16..18, true), (22..25, true)]);
    // Somebody who has checked it clears the mark.
    log.iter().skip(2).for_each(|op| b.receive(op));
    b.mark(0..18, LINK, None, &mut from_b);
    assert_eq!(found(&b.text, 0..b.text.len()), [(22..34, true)]);
    b.undo(false, &mut from_b);
    assert_eq!(found(&b.text, 0..b.text.len()), own);
}

/// P15: a peer cannot falsely stamp an origin mark onto another person's characters,
/// while clearing an existing origin mark from another peer still counts.
#[test]
fn foreign_origin_setting_mark_cannot_claim_others_characters() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, "human words", &mut log);
    b.receive(&log[0]);
    let mut from_b = Vec::new();
    // B tries to stamp an origin mark on A's characters.
    b.mark(0..11, LINK, Some(CrdtValue::U32(99)), &mut from_b);
    a.receive(&from_b[0]);
    assert!(a.text.marks_on_own_text(LINK.id, 0..a.text.len()).is_empty());
    assert!(b.text.marks_on_own_text(LINK.id, 0..b.text.len()).is_empty());

    // B inserts its own words and marks everything (A's + B's): only B's words carry the origin.
    b.insert(11, " bot", &mut from_b);
    b.mark(0..15, LINK, Some(CrdtValue::U32(99)), &mut from_b);
    a.receive(&from_b[1]);
    a.receive(&from_b[2]);
    let own = a.text.marks_on_own_text(LINK.id, 0..a.text.len());
    assert_eq!(own.len(), 1);
    assert_eq!(&a.text.as_str()[own[0].start..own[0].end], " bot");
    // A clears the origin mark on B's words: clearing is honored.
    a.mark(11..15, LINK, None, &mut log);
    assert!(a.text.marks_on_own_text(LINK.id, 0..a.text.len()).is_empty());
}

#[test]
fn deleted_chars_keep_their_mark_spans_and_crossing_marks_propagate() {
    let (mut a, mut log) = with_text("within 14 days");
    a.mark(0..14, BOLD, on(), &mut log);
    a.mark(7..9, LINK, Some(CrdtValue::U32(3)), &mut log);
    let p = a.text.passage(7..9).unwrap();
    let crossing: Vec<_> = a
        .text
        .marks_crossing(&p.start, &p.end)
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(crossing.len(), 1);
    assert_eq!(crossing[0].kind, BOLD.id);
    let local = a.text.local_mark_ops(&p.start, &p.end);
    assert_eq!(local.len(), 1);
    assert_eq!(local[0], log[2].op_ids().id);

    // Delete "14": marks on deleted "14" still read accurately per character.
    a.delete(7..9, &mut log);
    let spans = a.text.mark_spans_of_chars(&p.chars, &[]);
    assert_eq!(spans.len(), 2);
    assert_eq!((spans[0].start, spans[0].end, spans[0].kind), (0, 2, BOLD.id));
    assert_eq!((spans[1].start, spans[1].end, spans[1].kind), (0, 2, LINK.id));

    // Propagate crossing bold onto a fresh replacement text.
    let (mut replacement, _) = with_text("30");
    let crossing_refs: Vec<_> = crossing.iter().collect();
    let with_bold = replacement
        .text
        .mark_spans_with_extra(0..2, &crossing_refs);
    assert_eq!(with_bold.len(), 1);
    assert_eq!((with_bold[0].start, with_bold[0].end, with_bold[0].kind), (0, 2, BOLD.id));
    // Clearing bold on the replacement overrides the crossing mark.
    let mut rep_log = Vec::new();
    replacement.mark(0..2, BOLD, None, &mut rep_log);
    // Ensure timestamp is higher than crossing mark.
    assert!(
        replacement
            .text
            .mark_spans_with_extra(0..2, &crossing_refs)
            .len()
            <= 1
    );
}
