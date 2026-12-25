use nativeview_crdt::text::{
    AnchorBias, IdSpan, TextAnchor, TextApply, TextBody, TextChange, TextError, TextOp, TextSeq,
    TextSide,
};
use nativeview_crdt::{CrdtRecord, OpId, PeerId};

use super::harness::{Peer, World, for_seeds, text_op};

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
            body: TextBody::Withheld(3),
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
        body: TextBody::Withheld(u32::MAX),
    };
    seq.apply(&huge, &mut out).unwrap();
    let wipe = TextOp::Delete {
        op: id(2, 1),
        steps: nativeview_crdt::text::DeleteSteps::Forward,
        spans: vec![IdSpan::new(id(1, 1), u32::MAX)],
    };
    seq.apply(&wipe, &mut out).unwrap();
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
    b.apply(text_op(&log[0]), &mut changes).unwrap();
    changes.clear();
    b.apply(text_op(&log[1]), &mut changes).unwrap();
    let splice = |at, removed, inserted| TextChange::Splice {
        at,
        removed,
        inserted,
    };
    assert_eq!(changes, [splice(3, 0, 4)]);
    changes.clear();
    // "one" and " " come from two inserts and are still one range.
    b.apply(text_op(&log[2]), &mut changes).unwrap();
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

/// The limit counts bytes as well as operations: text, id lists, and values.
#[test]
fn waiting_operations_are_limited_by_size() {
    let mut seq = TextSeq::new();
    let mut out = Vec::new();
    let missing = |n: u64| Some(id(9, 1 + n));
    let text = "x".repeat(1024 * 1024);
    let limit = nativeview_crdt::text::MAX_WAITING_BYTES / text.len();
    let mut kept = 0;
    for n in 0..=limit as u64 {
        let orphan = TextOp::Insert {
            id: id(1, 1 + n * 2_000_000),
            parent: missing(n),
            side: TextSide::Right,
            body: TextBody::Text(text.clone()),
        };
        match seq.apply(&orphan, &mut out) {
            Ok(TextApply::Waiting) => kept += 1,
            Err(TextError::TooManyWaiting) => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(kept, limit);
    // A long list of ids weighs as much as text does.
    let spans = |from: u64| {
        (0..100_000)
            .map(|i| IdSpan::new(id(9, from + 2 * i), 1))
            .collect()
    };
    let delete = |n: u64| TextOp::Delete {
        op: id(2, n),
        steps: nativeview_crdt::text::DeleteSteps::Once,
        spans: spans(1 + n * 1_000_000),
    };
    assert_eq!(
        seq.apply(&delete(1), &mut out),
        Err(TextError::TooManyWaiting)
    );
    let mut seq = TextSeq::new();
    let kept = (1..20)
        .take_while(|&n| seq.apply(&delete(n), &mut out) == Ok(TextApply::Waiting))
        .count();
    assert!((1..10).contains(&kept), "{kept} lists of 100,000 ids wait");
    // What arrives makes room again.
    let mut seq = TextSeq::new();
    let delete = |n: u64| TextOp::Delete {
        op: id(2, n),
        steps: nativeview_crdt::text::DeleteSteps::Once,
        spans: (0..100).map(|i| IdSpan::new(id(9, 1 + 2 * i), 1)).collect(),
    };
    assert_eq!(seq.apply(&delete(1), &mut out), Ok(TextApply::Waiting));
    let arrived = TextOp::Insert {
        id: id(9, 1),
        parent: None,
        side: TextSide::Right,
        body: TextBody::Text("ab".repeat(100)),
    };
    seq.apply(&arrived, &mut out).unwrap();
    assert_eq!(seq.waiting_ops(), 0);
    assert_eq!(seq.as_str(), "b".repeat(100));
    seq.check_invariants();
}

#[test]
fn occurrences_are_visible_and_positions_include_deleted_characters() {
    for_seeds(150, |seed| {
        let mut world = World::new(seed);
        world.run(25);
        world.deliver_all();
        let text = &world.peers[0].text;
        // Every character ever typed, in the order the text has them.
        let mut all = Vec::new();
        for c in ['a', 'e', '\u{301}', '\u{1F469}', '\u{200D}', 'x', '\n'] {
            let mut found = text.occurrences(c);
            assert_eq!(found.len(), text.as_str().matches(c).count());
            assert!(found.is_sorted_by_key(|o| o.position));
            // Deleted ones can be asked for by id.
            let deleted = text.deletions().into_iter().flat_map(|d| d.chars);
            let deleted =
                deleted.flat_map(|s| (0..s.len).map(move |i| (s.id.peer, s.id.seq + u64::from(i))));
            let deleted: std::collections::BTreeSet<_> = deleted.collect();
            for (peer, seq) in deleted {
                let one = OpId::new(peer, seq);
                if text.text_of(&[IdSpan::new(one, 1)]) == c.to_string() {
                    found.push(text.occurrence(one).unwrap());
                }
            }
            let visible: String = found
                .iter()
                .map(|o| &text.as_str()[o.bytes.clone()])
                .collect();
            assert_eq!(visible.chars().count(), text.as_str().matches(c).count());
            for o in &found {
                assert_eq!(text.position(o.id), Some(o.position));
                assert_eq!(text.text_of(&[IdSpan::new(o.id, 1)]), c.to_string());
                let place = text.resolve(&TextAnchor::before(o.id)).unwrap();
                assert_eq!(
                    (place.offset, place.gone),
                    (o.bytes.start, o.bytes.is_empty())
                );
            }
            all.extend(found);
        }
        let whole = text.chars_between(&TextAnchor::START, &TextAnchor::END);
        let count = whole.iter().map(|s| s.len as usize).sum::<usize>();
        assert!(count >= all.len());
        for nothing in [TextAnchor::START, TextAnchor::END] {
            assert_eq!(text.chars_between(&nothing, &nothing), []);
        }
        assert_eq!(text.chars_between(&TextAnchor::END, &TextAnchor::START), []);
        // Any stretch holds the characters between its ends, deleted or not.
        all.sort_by_key(|o| o.position);
        let (from, to) = (
            world.rng.below(all.len().max(1)),
            world.rng.below(all.len().max(1)),
        );
        if let Some(inside) = all.get(from..to) {
            let end = TextAnchor::before(all[to].id);
            let spans = text.chars_between(&TextAnchor::after(all[from].id), &end);
            let known = inside.iter().skip(1).map(|o| o.id);
            let listed: Vec<_> = spans
                .iter()
                .flat_map(|s| {
                    (0..s.len).map(move |i| OpId::new(s.id.peer, s.id.seq + u64::from(i)))
                })
                .filter(|&id| all.iter().any(|o| o.id == id))
                .collect();
            assert_eq!(listed, known.collect::<Vec<_>>());
            let mut expected: Vec<_> = text.deletions();
            expected.retain_mut(|d| {
                d.chars
                    .retain(|c| spans.iter().any(|s| s.contains(c.id)) && c.len == 1);
                !d.chars.is_empty()
            });
            let found = text.deletes_on(&spans);
            for deletion in expected {
                let hit = |f: &nativeview_crdt::text::TextDeletion| {
                    f.ops.contains(deletion.ops.id) && f.chars[0].contains(deletion.chars[0].id)
                };
                assert!(found.iter().any(hit), "{deletion:?}");
            }
            assert!(found.iter().all(|f| {
                f.chars
                    .iter()
                    .all(|c| spans.iter().any(|s| s.contains(c.id)))
            }));
        }
        let ever: usize = world
            .log
            .iter()
            .map(|rec| match rec {
                CrdtRecord::Text {
                    op:
                        TextOp::Insert {
                            body: TextBody::Text(t),
                            ..
                        },
                    ..
                } => t
                    .chars()
                    .filter(|c| "ae\u{301}\u{1F469}\u{200D}x\n".contains(*c))
                    .count(),
                _ => 0,
            })
            .sum();
        assert_eq!(all.len(), ever);
    });
    assert_eq!(TextSeq::new().position(id(1, 1)), None);
}
