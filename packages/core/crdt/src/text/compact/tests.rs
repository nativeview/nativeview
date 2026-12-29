use super::*;
use crate::hlc::PeerId;
use crate::text::{TextOp, TextSide};

fn assert_replay_exact(seq: &TextSeq, expected: &str) {
    seq.check_invariants();
    assert_eq!(seq.as_str(), expected);
    let mut replica = TextSeq::new();
    let mut changes = Vec::new();
    for op in seq.full_delta_since(&VersionVector::new()) {
        replica.apply(&op, &mut changes).expect("replay");
    }
    assert_eq!(replica.as_str(), expected);
    assert_eq!(replica.waiting_ops, 0, "no stalled waiting ops on replay");
    replica.check_invariants();
}

#[test]
fn compact_removes_ten_thousand_tombstones_for_both_right_and_left_chains() {
    fn next_op(peer: PeerId, seq: &mut u64) -> OpId {
        let id = OpId::new(peer, *seq);
        *seq += 1;
        id
    }
    for build_left_chain in [false, true] {
        let (p1, p2, p3) = (PeerId::new(1), PeerId::new(2), PeerId::new(3));
        let (mut s1, mut s2, mut s3) = (1u64, 1u64, 1u64);
        let mut seq = TextSeq::new();
        let _ = seq.insert(0, "X", next_op(p1, &mut s1)).expect("anchor");
        // Alternate insertion peers (`p1`/`p2`) and delete via third peer (`p3`) so neither
        // runs nor deletes coalesce: genuinely builds >=10,000 runs AND >=10,000 deletes.
        for i in 1..=10_000usize {
            let id = if i % 2 == 0 {
                next_op(p1, &mut s1)
            } else {
                next_op(p2, &mut s2)
            };
            let pos = if build_left_chain { 0 } else { seq.len() };
            let _ = seq.insert(pos, "a", id).expect("insert");
        }
        for _ in 1..=10_000usize {
            let pos = if build_left_chain { 0 } else { 1 };
            let _ = seq
                .delete(pos..pos + 1, next_op(p3, &mut s3))
                .expect("delete");
        }
        assert!(seq.run_count() >= 10_000, "left={build_left_chain}");
        let mut stable = VersionVector::new();
        stable.set_max(p1, s1 - 1);
        stable.set_max(p2, s2 - 1);
        stable.set_max(p3, s3 - 1);
        let stats = seq.compact(&stable);
        assert!(
            stats.removed_runs >= 10_000
                && stats.removed_chars >= 10_000
                && stats.removed_deletes >= 10_000,
            "left={build_left_chain}: {stats:?}"
        );
        assert_eq!(seq.run_count(), 1);
        let _ = seq
            .insert(1, "!", next_op(p1, &mut s1))
            .expect("after compact");
        assert_replay_exact(&seq, "X!");
    }
}

#[test]
fn compact_partial_once_and_forward_backward_overlap_remain_replayable() {
    let (p1, p2, p3) = (PeerId::new(1), PeerId::new(2), PeerId::new(3));
    let mut seq = TextSeq::new();
    let mut changes = Vec::new();
    let ins = |id, parent, side, s: &str| TextOp::Insert {
        id,
        parent: Some(parent),
        side,
        body: crate::text::TextBody::Text(s.into()),
    };
    let del = |op, steps, span| TextOp::Delete {
        op,
        steps,
        spans: vec![span],
    };

    // 1. `Once` multi-target delete over fork anchor `a` + leaf `b`.
    let _ = seq.insert(0, "a", OpId::new(p1, 1)).expect("a");
    let _ = seq.insert(1, "b", OpId::new(p1, 2)).expect("b");
    seq.apply(
        &ins(OpId::new(p3, 1), OpId::new(p1, 1), TextSide::Right, "R"),
        &mut changes,
    )
    .expect("R");
    seq.apply(
        &ins(OpId::new(p2, 10), OpId::new(p1, 1), TextSide::Left, "L"),
        &mut changes,
    )
    .expect("L");
    seq.apply(
        &del(
            OpId::new(p1, 10),
            DeleteSteps::Once,
            IdSpan::new(OpId::new(p1, 1), 2),
        ),
        &mut changes,
    )
    .expect("del");
    let mut stable = VersionVector::new();
    stable.set_max(p1, 10);
    stable.set_max(p2, 10);
    stable.set_max(p3, 1);
    assert_eq!(seq.compact(&stable).removed_chars, 1);
    assert_replay_exact(&seq, "LR");

    // 2. Merged-run counterexample (`abc`, covers 2,1,1 => `bc` merged) for Forward & Backward.
    for steps in [DeleteSteps::Forward, DeleteSteps::Backward] {
        let mut seq2 = TextSeq::new();
        let _ = seq2.insert(0, "abc", OpId::new(p1, 1)).expect("abc");
        seq2.apply(
            &del(OpId::new(p1, 5), steps, IdSpan::new(OpId::new(p1, 1), 2)),
            &mut changes,
        )
        .expect("d1");
        seq2.apply(
            &del(
                OpId::new(p1, 10),
                DeleteSteps::Once,
                IdSpan::new(OpId::new(p1, 1), 1),
            ),
            &mut changes,
        )
        .expect("d2");
        seq2.apply(
            &del(
                OpId::new(p2, 1),
                DeleteSteps::Once,
                IdSpan::new(OpId::new(p1, 3), 1),
            ),
            &mut changes,
        )
        .expect("d3");
        let mut stable2 = VersionVector::new();
        stable2.set_max(p1, 20);
        assert_eq!(seq2.compact(&stable2).removed_chars, 0);
        assert_replay_exact(&seq2, "");
    }

    // 3. Structural reparenting counterexample: `root -> a -> b -> z` and `root -> y`
    // with `a < b < y < z`, stable Forward/Backward delete `ab` + independent stable delete `b`.
    let (a, b, y, z) = (
        OpId::new(p1, 1),
        OpId::new(p1, 2),
        OpId::new(p2, 3),
        OpId::new(p3, 4),
    );
    assert!(a < b && b < y && y < z);
    for steps in [DeleteSteps::Forward, DeleteSteps::Backward] {
        let mut seq3 = TextSeq::new();
        let _ = seq3.insert(0, "a", a).expect("a");
        let _ = seq3.insert(1, "b", b).expect("b");
        seq3.apply(
            &TextOp::Insert {
                id: y,
                parent: None,
                side: TextSide::Right,
                body: crate::text::TextBody::Text("y".into()),
            },
            &mut changes,
        )
        .expect("y");
        seq3.apply(&ins(z, b, TextSide::Right, "z"), &mut changes)
            .expect("z");
        seq3.apply(&del(OpId::new(p1, 10), steps, IdSpan::new(a, 2)), &mut changes)
            .expect("dab");
        seq3.apply(
            &del(OpId::new(p1, 20), DeleteSteps::Once, IdSpan::new(b, 1)),
            &mut changes,
        )
        .expect("db");
        let mut stable3 = VersionVector::new();
        stable3.set_max(p1, 30);
        stable3.set_max(p2, 10);
        stable3.set_max(p3, 10);
        assert_eq!(
            seq3.compact(&stable3).removed_chars,
            0,
            "reparenting must preserve {steps:?}"
        );
        assert_replay_exact(&seq3, "zy");
    }

    // 4. Fully stable `Forward` and `Backward` multi-op deletes compact cleanly & replay.
    for steps in [DeleteSteps::Forward, DeleteSteps::Backward] {
        let mut seq4 = TextSeq::new();
        let _ = seq4.insert(0, "hello", OpId::new(p1, 1)).expect("hello");
        let _ = seq4.insert(5, "!", OpId::new(p1, 10)).expect("!");
        seq4.apply(
            &del(OpId::new(p1, 20), steps, IdSpan::new(OpId::new(p1, 1), 5)),
            &mut changes,
        )
        .expect("del");
        let mut stable4 = VersionVector::new();
        stable4.set_max(p1, 30);
        let stats4 = seq4.compact(&stable4);
        assert_eq!((stats4.removed_chars, stats4.removed_deletes), (5, 1));
        assert_replay_exact(&seq4, "!");
    }
}
