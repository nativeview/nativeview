use nativeview_crdt::text::{
    AnchorBias, IdSpan, TextAnchor, TextApply, TextBody, TextChange, TextError, TextOp, TextSeq,
    TextSide,
};
use nativeview_crdt::{OpId, PeerId};

use super::harness::{Peer, World, for_seeds};

fn id(peer: u64, seq: u64) -> OpId {
    OpId::new(PeerId(peer), seq)
}

#[test]
fn offsets_inside_a_character_are_refused_and_change_nothing() {
    let text = "e\u{301}👩‍👩‍👧שָׁ字";
    let mut seq = TextSeq::new();
    seq.insert(0, text, id(1, 1)).expect("insert");
    for at in 0..=text.len() + 2 {
        let expected = if at > text.len() {
            Err(TextError::OutOfBounds {
                offset: at,
                len: text.len(),
            })
        } else if text.is_char_boundary(at) {
            Ok(())
        } else {
            Err(TextError::NotCharBoundary(at))
        };
        assert_eq!(
            seq.anchor(at, AnchorBias::Left).map(|_| ()),
            expected,
            "anchor at {at}"
        );
        if let Err(error) = expected {
            assert_eq!(seq.insert(at, "x", id(1, 100)), Err(error));
            assert_eq!(seq.delete(0..at, id(1, 100)), Err(error));
            assert_eq!(seq.as_str(), text);
        }
    }
    assert_eq!(seq.insert(0, "", id(1, 100)), Err(TextError::Empty));
    assert_eq!(seq.delete(3..3, id(1, 100)), Err(TextError::Empty));
    assert!(matches!(
        seq.insert(0, "x", id(1, 1)),
        Err(TextError::InvalidOp(_))
    ));
    assert!(matches!(
        seq.insert(0, "x", id(1, 0)),
        Err(TextError::InvalidOp(_))
    ));
    seq.check_invariants();
}

#[test]
fn local_edits_match_a_plain_string() {
    for_seeds(200, |seed| {
        let mut world = World::new(seed);
        world.peers.truncate(1);
        let mut model = String::new();
        let mut log = Vec::new();
        for _ in 0..80 {
            let World { rng, peers, .. } = &mut world;
            let peer = &mut peers[0];
            if rng.below(3) > 0 {
                let at = peer.boundary(rng);
                let piece = ["x", "yz", "é", "👍🏽", "אב"][rng.below(5)];
                peer.insert(at, piece, &mut log);
                model.insert_str(at, piece);
            } else if let Some(range) = peer.range(rng) {
                peer.delete(range.clone(), &mut log);
                model.replace_range(range, "");
            }
            assert_eq!(peer.text.as_str(), model);
            peer.text.check_invariants();
        }
    });
}

#[test]
fn anchors_follow_their_neighbour() {
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    p.insert(0, "ab", &mut log);
    let left = p.text.anchor(1, AnchorBias::Left).unwrap();
    let right = p.text.anchor(1, AnchorBias::Right).unwrap();
    p.insert(1, "XY", &mut log);
    assert_eq!(p.text.resolve(&left).unwrap().offset, 1);
    assert_eq!(p.text.resolve(&right).unwrap().offset, 3);

    let start = p.text.anchor(0, AnchorBias::Left).unwrap();
    let end = p.text.anchor(p.text.len(), AnchorBias::Right).unwrap();
    assert_eq!((start, end), (TextAnchor::START, TextAnchor::END));
    p.insert(0, "<", &mut log);
    p.insert(5, ">", &mut log);
    assert_eq!(p.text.resolve(&start).unwrap().offset, 0);
    assert_eq!(p.text.resolve(&end).unwrap().offset, 6);

    // "<aXYb>": delete "XYb"; both anchors report it and stay where the text was.
    let y = p.text.anchor(4, AnchorBias::Left).unwrap();
    p.delete(2..5, &mut log);
    let at = p.text.resolve(&y).unwrap();
    assert!(at.gone);
    assert_eq!(at.offset, 2);
    assert_eq!(p.text.resolve(&TextAnchor::after(id(9, 9))), None);
}

#[test]
fn anchors_agree_on_all_replicas() {
    for_seeds(100, |seed| {
        let mut world = World::new(seed);
        world.run(30);
        let World { rng, peers, .. } = &mut world;
        let anchors: Vec<_> = (0..20)
            .map(|_| {
                let peer = &peers[rng.below(peers.len())];
                let bias = [AnchorBias::Left, AnchorBias::Right][rng.below(2)];
                peer.text.anchor(peer.boundary(rng), bias).unwrap()
            })
            .collect();
        world.run(20);
        world.deliver_all();
        for anchor in &anchors {
            let at = world.peers[0].text.resolve(anchor).expect("arrived");
            assert!(world.peers[0].text.as_str().is_char_boundary(at.offset));
            for peer in &world.peers {
                assert_eq!(peer.text.resolve(anchor), Some(at));
            }
        }
    });
}

#[test]
fn changed_since_sees_exactly_foreign_and_later_changes_in_the_range() {
    let mut a = Peer::new(1);
    let mut b = Peer::new(2);
    let mut log = Vec::new();
    a.insert(0, "Payment is due within 14 days.", &mut log);
    b.receive(&log[0]);
    let sent = log.len();

    let start = a.text.anchor(8, AnchorBias::Right).unwrap();
    let end = a.text.anchor(29, AnchorBias::Left).unwrap();
    let base = a.version();
    assert!(!a.text.changed_since(&start, &end, &base));

    // Directly outside the range on both sides, and far away.
    b.insert(8, "now ", &mut log);
    b.insert(33, "!", &mut log);
    b.insert(0, "* ", &mut log);
    // Typed and deleted again inside the range.
    b.insert(20, "zz", &mut log);
    b.delete(20..22, &mut log);
    for op in &log[sent..] {
        a.receive(op);
    }
    assert_eq!(a.text.as_str(), "* Payment now is due within 14 days!.");
    assert!(!a.text.changed_since(&start, &end, &base));

    for edit in 0..3 {
        let mut a = Peer {
            text: a.text.clone(),
            ..Peer::new(1)
        };
        let mut b = Peer {
            text: b.text.clone(),
            seq: b.seq,
            ..Peer::new(2)
        };
        let mut log = Vec::new();
        match edit {
            0 => b.insert(20, "x", &mut log),
            1 => b.delete(28..30, &mut log),
            _ => b.mark(16..18, super::harness::BOLD, None, &mut log),
        }
        a.receive(&log[0]);
        assert!(a.text.changed_since(&start, &end, &base), "edit {edit}");
        // Relative to a version that contains the change, nothing happened.
        let mut later = base.clone();
        later.set_max(PeerId(2), b.seq);
        assert!(!a.text.changed_since(&start, &end, &later));
    }
}

#[test]
fn a_second_delete_of_hidden_text_is_not_a_change() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, "abcdef", &mut log);
    b.receive(&log[0]);
    a.delete(2..4, &mut log);
    let (start, end) = (TextAnchor::START, TextAnchor::END);
    let base = a.version();
    let mut from_b = Vec::new();
    b.delete(2..4, &mut from_b);
    a.receive(&from_b[0]);
    assert!(!a.text.changed_since(&start, &end, &base));
    let mut from_b = Vec::new();
    b.delete(1..2, &mut from_b);
    a.receive(&from_b[0]);
    assert!(a.text.changed_since(&start, &end, &base));
}

#[test]
fn hostile_operations_are_bounded_and_do_not_corrupt() {
    let mut seq = TextSeq::new();
    let mut out = Vec::new();
    let bad = [
        TextOp::Insert {
            id: id(1, 5),
            parent: Some(id(1, 6)),
            side: TextSide::Right,
            body: TextBody::Text("abc".into()),
        },
        TextOp::Insert {
            id: id(1, u64::MAX - 1),
            parent: None,
            side: TextSide::Right,
            body: TextBody::Text("abc".into()),
        },
        TextOp::Insert {
            id: id(1, 1),
            parent: None,
            side: TextSide::Left,
            body: TextBody::Deleted(3),
        },
        TextOp::Insert {
            id: id(1, 1),
            parent: None,
            side: TextSide::Right,
            body: TextBody::Refused(0),
        },
        TextOp::Delete {
            op: id(1, 1),
            steps: nativeview_crdt::text::DeleteSteps::Once,
            spans: vec![],
        },
        TextOp::Delete {
            op: id(1, 1),
            steps: nativeview_crdt::text::DeleteSteps::Backward,
            spans: vec![IdSpan::new(id(2, 1), 1), IdSpan::new(id(2, 5), 1)],
        },
    ];
    for op in &bad {
        assert!(
            matches!(seq.apply(op, &mut out), Err(TextError::InvalidOp(_))),
            "{op:?}"
        );
    }
    // Two versions of one id: the first one stays, nothing panics.
    let insert = |seqno, parent, text: &str| TextOp::Insert {
        id: id(1, seqno),
        parent,
        side: TextSide::Right,
        body: TextBody::Text(text.into()),
    };
    seq.apply(&insert(3, None, "cd"), &mut out).unwrap();
    seq.apply(&insert(1, None, "xyzuvw"), &mut out).unwrap();
    seq.check_invariants();
    assert_eq!(seq.as_str().chars().count(), 6);

    // Orphans are kept up to a limit.
    let mut refused = 0;
    for i in 0..6_000u64 {
        let orphan = insert(1_000 + i * 2, Some(id(9, 1 + i)), "o");
        match seq.apply(&orphan, &mut out) {
            Ok(TextApply::Waiting) => {}
            Err(TextError::TooManyWaiting) => refused += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(refused, 6_000 - nativeview_crdt::text::MAX_WAITING_OPS);

    // Huge id ranges cost nothing.
    let mut seq = TextSeq::new();
    let huge = TextOp::Insert {
        id: id(1, 1),
        parent: None,
        side: TextSide::Right,
        body: TextBody::Deleted(u32::MAX),
    };
    seq.apply(&huge, &mut out).unwrap();
    let wipe = TextOp::Delete {
        op: id(2, 1),
        steps: nativeview_crdt::text::DeleteSteps::Forward,
        spans: vec![IdSpan::new(id(1, 1), u32::MAX)],
    };
    seq.apply(&wipe, &mut out).unwrap();
    assert!(!seq.changed_since(
        &TextAnchor::START,
        &TextAnchor::END,
        &nativeview_crdt::VersionVector::new()
    ));
    seq.insert(0, "ok", id(3, 1)).unwrap();
    assert_eq!(seq.as_str(), "ok");
}

#[test]
fn changes_describe_the_edit_as_ranges() {
    let mut a = Peer::new(1);
    let mut log = Vec::new();
    a.insert(0, "one two three", &mut log);
    a.insert(3, " and", &mut log);
    a.delete(0..4, &mut log);
    let mut b = TextSeq::new();
    let mut changes = Vec::new();
    b.apply(&log[0], &mut changes).unwrap();
    changes.clear();
    b.apply(&log[1], &mut changes).unwrap();
    let splice = |at, removed, inserted| TextChange::Splice {
        at,
        removed,
        inserted,
    };
    assert_eq!(changes, [splice(3, 0, 4)]);
    changes.clear();
    // "one" and " " come from two inserts and are still one range.
    b.apply(&log[2], &mut changes).unwrap();
    assert_eq!(changes, [splice(0, 4, 0)]);
    assert_eq!(b.as_str(), "and two three");
}

#[test]
fn offsets_move_with_a_change() {
    let change = TextChange::Splice {
        at: 4,
        removed: 3,
        inserted: 5,
    };
    let left = |offset| change.map_offset(offset, AnchorBias::Left);
    let right = |offset| change.map_offset(offset, AnchorBias::Right);
    assert_eq!(
        [left(3), left(4), left(6), left(7), left(9)],
        [3, 4, 4, 9, 11]
    );
    let insert = TextChange::Splice {
        at: 4,
        removed: 0,
        inserted: 2,
    };
    assert_eq!(insert.map_offset(4, AnchorBias::Left), 4);
    assert_eq!(insert.map_offset(4, AnchorBias::Right), 6);
    assert_eq!(right(4), 4);
}
