use nativeview_crdt::text::{TextOp, TextSeq};
use nativeview_crdt::{CrdtRecord, OpId, PeerId, VersionVector};

use super::harness::{Peer, World, for_seeds, text_op};

#[test]
fn random_histories_converge_under_reordering_duplication_and_partial_delivery() {
    for_seeds(400, |seed| {
        let mut world = World::new(seed);
        world.run(60);
        world.deliver_all();
        world.assert_converged();
    });
}

#[test]
fn a_fresh_replica_is_equal_after_one_delta() {
    for_seeds(150, |seed| {
        let mut world = World::new(seed);
        world.run(40);
        world.deliver_all();
        let source = &world.peers[0].text;
        let mut reader = Peer::new(99);
        for rec in world.peers[0].delta(&VersionVector::new()) {
            reader.receive(&rec);
            assert_eq!(
                reader.text.waiting_ops(),
                0,
                "a delta lists parents before children"
            );
        }
        let fresh = &reader.text;
        fresh.check_invariants();
        assert_eq!(fresh, source);
        assert_eq!(fresh.run_count(), source.run_count());
        assert!(
            world.peers[0]
                .delta(&world.peers[0].version())
                .is_empty()
        );
    });
}

#[test]
fn a_reader_that_never_wrote_sees_every_prefix_consistently() {
    // Delivery in causal order: no operation may ever wait.
    for_seeds(100, |seed| {
        let mut world = World::new(seed);
        world.peers.truncate(1);
        world.run(50);
        let mut reader = Peer::new(99);
        for rec in &world.log {
            reader.receive(rec);
            assert_eq!(reader.text.waiting_ops(), 0);
        }
        assert_eq!(reader.text, world.peers[0].text);
    });
}

fn type_at(peer: &mut Peer, mut at: usize, text: &str, backwards: bool) -> Vec<CrdtRecord> {
    let mut log = Vec::new();
    for c in text.chars() {
        peer.insert(at, c.encode_utf8(&mut [0; 4]), &mut log);
        if !backwards {
            at += c.len_utf8();
        }
    }
    log
}

#[test]
fn concurrent_runs_do_not_interleave_in_either_direction() {
    for (left_backwards, right_backwards) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let (mut a, mut b) = (Peer::new(1), Peer::new(2));
        let base = type_at(&mut a, 0, "[]", false);
        base.iter().for_each(|op| b.receive(op));
        let from_a = type_at(&mut a, 1, "aaaaaa", left_backwards);
        let from_b = type_at(&mut b, 1, "bbbbbb", right_backwards);
        from_b.iter().rev().for_each(|op| a.receive(op));
        from_a.iter().for_each(|op| b.receive(op));
        assert_eq!(a.text, b.text);
        assert!(
            ["[aaaaaabbbbbb]", "[bbbbbbaaaaaa]"].contains(&a.text.as_str()),
            "interleaved: {}",
            a.text.as_str()
        );
    }
}

#[test]
fn typing_is_one_run_and_one_operation_for_late_joiners() {
    let mut peer = Peer::new(1);
    type_at(&mut peer, 0, &"typed one by one. ".repeat(50), false);
    assert_eq!(peer.text.run_count(), 1);
    assert_eq!(peer.text.full_delta_since(&VersionVector::new()).len(), 1);

    // Holding Backspace is one operation as well.
    let mut log = Vec::new();
    for _ in 0..300 {
        let end = peer.text.len();
        peer.delete(end - 1..end, &mut log);
    }
    assert_eq!(peer.text.run_count(), 2);
    assert_eq!(peer.text.full_delta_since(&VersionVector::new()).len(), 3);
    // Half of it is known: only the other half travels.
    let mut half = VersionVector::new();
    half.set_max(PeerId(1), 900 + 150);
    match peer.text.full_delta_since(&half).as_slice() {
        [TextOp::Delete { op, spans, .. }] => {
            assert_eq!(*op, OpId::new(PeerId(1), 1051));
            assert_eq!(spans[0].len, 150);
            assert_eq!(spans[0].id.seq, 601);
        }
        other => panic!("unexpected delta {other:?}"),
    }
}

#[test]
fn deletes_and_marks_may_arrive_before_their_text() {
    let mut a = Peer::new(1);
    let mut log = Vec::new();
    a.insert(0, "abcdef", &mut log);
    a.delete(1..3, &mut log);
    a.mark(
        0..3,
        super::harness::BOLD,
        Some(nativeview_crdt::CrdtValue::Bool(true)),
        &mut log,
    );
    a.insert(4, "!", &mut log);
    let mut b = Peer::new(2);
    for op in log.iter().rev() {
        b.receive(op);
    }
    assert_eq!(b.text, a.text);
    assert_eq!(b.text.as_str(), "adef!");
}

#[test]
fn slices_and_joined_operations_are_the_same_edit() {
    for_seeds(150, |seed| {
        let mut world = World::new(seed);
        world.undo = false;
        world.run(40);
        world.deliver_all();
        let mut joined: Vec<TextOp> = Vec::new();
        for op in world.log.iter().map(text_op) {
            if !joined
                .iter_mut()
                .rev()
                .take(3)
                .any(|last| last.try_append(op))
            {
                joined.push(op.clone());
            }
        }
        let mut whole = TextSeq::new();
        let mut parts = TextSeq::new();
        for op in &joined {
            whole.apply(op, &mut Vec::new()).expect("apply");
            let len = op.op_ids().len;
            let cut = world.rng.below(len as usize) as u32;
            if cut > 0 {
                parts
                    .apply(&op.slice(cut, len), &mut Vec::new())
                    .expect("apply");
            }
            let first = op.slice(0, if cut > 0 { cut } else { len });
            parts.apply(&first, &mut Vec::new()).expect("apply");
        }
        assert_eq!(whole, world.peers[0].text);
        assert_eq!(parts, whole);
    });
}
