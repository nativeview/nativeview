use nativeview_crdt::text::{TextBody, TextOp, TextSeq};
use nativeview_crdt::says::Effects;
use nativeview_crdt::CrdtRecord;

use super::harness::{BOLD, Peer, World, for_seeds, replay_changes, text_op};

/// Reference: a replica that never received the refused operations, only their placeholders.
fn without(log: &[CrdtRecord], refused: &[usize]) -> TextSeq {
    let mut text = TextSeq::new();
    for (ix, op) in log.iter().map(text_op).enumerate() {
        let op = match op {
            TextOp::Insert {
                id,
                parent,
                side,
                body,
            } if refused.contains(&ix) => TextOp::Insert {
                id: *id,
                parent: *parent,
                side: *side,
                body: TextBody::Refused(op.op_ids().len),
            },
            _ if refused.contains(&ix) => continue,
            op => op.clone(),
        };
        text.apply(&op, &mut Vec::new()).expect("apply");
    }
    text
}

#[test]
fn a_retracted_operation_leaves_no_trace_and_costs_nothing_else() {
    for_seeds(300, |seed| {
        let mut world = World::new(seed);
        world.undo = false;
        world.run(30);
        world.deliver_all();
        let log = world.log.clone();
        let World { rng, peers, .. } = &mut world;
        let peer = &mut peers[0];
        let own: Vec<usize> = (0..log.len())
            .filter(|&ix| log[ix].op_ids().id.peer == peer.id)
            .collect();
        let mut refused = Vec::new();
        let mut order: Vec<usize> = (0..own.len()).collect();
        rng.shuffle(&mut order);
        for n in order.into_iter().take(rng.below(own.len() + 1)) {
            refused.push(own[n]);
            let before = peer.text.as_str().to_owned();
            let mut changes = Vec::new();
            peer.text.retract(text_op(&log[own[n]]), Effects::default(), &mut changes);
            peer.text.check_invariants();
            replay_changes(&before, peer.text.as_str(), &changes);
            assert_eq!(peer.text, without(&log, &refused));
        }
    });
}

#[test]
fn retracting_everything_forgets_every_id() {
    for_seeds(100, |seed| {
        let mut world = World::new(seed);
        world.peers.truncate(1);
        world.undo = false;
        world.run(20);
        let log = world.log.clone();
        let peer = &mut world.peers[0];
        for op in &log {
            peer.retract(op);
        }
        assert_eq!(peer.text.as_str(), "");
        assert_eq!(peer.text.run_count(), 0);
        assert!(!peer.text.has_placeholders());
    });
}

#[test]
fn a_refused_word_goes_and_the_typing_after_it_stays() {
    let mut p = Peer::new(1);
    let mut log = Vec::new();
    p.insert(0, "good ", &mut log);
    p.insert(5, "bad ", &mut log);
    p.insert(9, "fine", &mut log);
    p.mark(5..13, BOLD, None, &mut log);
    p.retract(&log[1]);
    assert_eq!(p.text.as_str(), "good fine");
    assert!(p.text.has_placeholders());
    // Once the rest is refused as well, the placeholder goes too.
    p.retract(&log[3]);
    p.retract(&log[2]);
    assert!(!p.text.has_placeholders());
    p.insert(5, "end", &mut log);
    assert_eq!(p.text.as_str(), "good end");
    match log.last().map(text_op) {
        Some(TextOp::Insert { parent, .. }) => assert_eq!(parent.unwrap().seq, 5),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_refused_delete_does_not_bring_back_what_someone_else_deleted() {
    let (mut a, mut b) = (Peer::new(1), Peer::new(2));
    let mut log = Vec::new();
    a.insert(0, "abcdef", &mut log);
    b.receive(&log[0]);
    a.delete(1..5, &mut log);
    let mut from_b = Vec::new();
    b.delete(2..4, &mut from_b);
    a.receive(&from_b[0]);
    a.retract(&log[1]);
    assert_eq!(a.text.as_str(), "abef");
    assert_eq!(a.text, b.text);
}

#[test]
fn missing_references_are_reported() {
    let mut a = Peer::new(1);
    let mut log = Vec::new();
    a.insert(0, "abc", &mut log);
    a.insert(3, "d", &mut log);
    a.delete(1..4, &mut log);
    let missing = |text: &TextSeq, op: &TextOp| -> Vec<(u64, u32)> {
        let spans = text.missing_references(op);
        spans
            .iter()
            .map(|r| (r.id.seq, r.len))
            .collect()
    };
    let mut b = TextSeq::new();
    assert_eq!(missing(&b, text_op(&log[0])), []);
    assert_eq!(missing(&b, text_op(&log[1])), [(3, 1)]);
    assert_eq!(missing(&b, text_op(&log[2])), [(2, 3)]);
    // An insert that waits itself is on its way in.
    b.apply(text_op(&log[1]), &mut Vec::new()).unwrap();
    assert_eq!(missing(&b, text_op(&log[2])), [(2, 2)]);
    b.apply(text_op(&log[0]), &mut Vec::new()).unwrap();
    assert_eq!(missing(&b, text_op(&log[2])), []);
}

#[test]
fn an_operation_that_still_waits_is_retracted_as_well() {
    let mut a = Peer::new(1);
    let mut log = Vec::new();
    a.insert(0, "base", &mut log);
    a.insert(4, "waits", &mut log);
    a.mark(4..6, BOLD, None, &mut log);
    let mut b = TextSeq::new();
    b.apply(text_op(&log[1]), &mut Vec::new()).unwrap();
    b.apply(text_op(&log[2]), &mut Vec::new()).unwrap();
    assert_eq!(b.waiting_ops(), 2);
    b.retract(text_op(&log[2]), Effects::default(), &mut Vec::new());
    let part = text_op(&log[1]).slice(2, 2);
    b.retract(&part, Effects::default(), &mut Vec::new());
    b.check_invariants();
    b.apply(text_op(&log[0]), &mut Vec::new()).unwrap();
    assert_eq!(b.as_str(), "basewa");
    assert_eq!(b.marks().count(), 0);
    b.check_invariants();
}
