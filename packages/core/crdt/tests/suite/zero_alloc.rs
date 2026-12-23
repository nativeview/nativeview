//! Thread-local `CountingAlloc` zero-allocation steady-state guards for `nativeview-crdt`.

use std::hint::black_box;

use nativeview_crdt::{
    CrdtRecord, CrdtValue, HlcClock, NvCrdtDelta, OpId, PeerId, RgaList, VersionVector,
};
use nativeview_test_support::count_allocs;

#[test]
fn rga_list_warm_reads_zero_alloc() {
    let mut list = RgaList::<u32>::new();
    for seq in 1..=256u64 {
        list.push_back(OpId::new(PeerId(1), seq), seq as u32);
    }
    // Interleave concurrent same-anchor inserts and deletes to exercise rebuild & fast paths.
    let anchor = list.visible_ids()[10];
    list.insert_after(Some(anchor), OpId::new(PeerId(2), 500), 999);
    list.insert_after(Some(anchor), OpId::new(PeerId(3), 500), 1000);
    list.delete(list.visible_ids()[0]);
    list.delete(list.visible_ids()[64]);

    // Positive control probe ensures CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| black_box(vec![0u8; 32]));
    assert!(probe_allocs >= 1, "CountingAlloc positive probe must detect allocation");

    let (sum, read_allocs) = count_allocs(|| {
        let mut acc = 0u64;
        for _ in 0..200 {
            let ids = black_box(list.visible_ids());
            acc += ids.len() as u64;
            acc += black_box(list.all_ids()).len() as u64;
            acc += black_box(list.visible_len()) as u64;
            for node in list.iter_visible() {
                acc = acc.wrapping_add(u64::from(node.value));
            }
        }
        acc
    });
    black_box(sum);
    assert_eq!(
        read_allocs, 0,
        "warm RgaList reads (visible_ids, all_ids, visible_len, iter_visible) must perform 0 heap allocations (saw {read_allocs})"
    );
}

#[test]
fn crdt_delta_encode_into_warm_scratch_zero_alloc() {
    let peer = PeerId(1);
    let mut clock = HlcClock::with_initial(peer, 1_700_000_000_000);
    let mut vv = VersionVector::new();
    let mut records = Vec::with_capacity(64);
    for i in 1..=64u64 {
        let op = OpId::new(peer, i);
        vv.observe(op);
        let ts = clock.tick(1_700_000_000_000 + i);
        records.push(CrdtRecord::LwwSet {
            namespace: 1,
            entity_id: i,
            field_id: 2,
            op_id: op,
            timestamp: ts,
            value: CrdtValue::U64(i * 10),
        });
    }
    let packet = NvCrdtDelta::new(peer, vv, records);
    let mut scratch = Vec::new();
    // Warm scratch buffer once.
    packet.encode_into(&mut scratch).expect("warm encode_into");

    let (total_len, allocs) = count_allocs(|| {
        let mut total = 0usize;
        for _ in 0..100 {
            packet
                .encode_into(&mut scratch)
                .expect("steady-state encode_into");
            total += black_box(scratch.len());
        }
        total
    });
    assert!(total_len > 0);
    assert_eq!(
        allocs, 0,
        "warm NvCrdtDelta::encode_into must perform 0 heap allocations (saw {allocs})"
    );
}

#[test]
fn typing_at_the_caret_zero_alloc() {
    let peer = PeerId(1);
    let mut text = nativeview_crdt::TextSeq::new();
    text.insert(0, "start end", OpId::new(PeerId(2), 1)).unwrap();
    text.mark(
        0..5,
        nativeview_crdt::text::MarkKind::new(1, nativeview_crdt::text::MarkExpand::None),
        Some(CrdtValue::Bool(true)),
        OpId::new(PeerId(2), 10),
        nativeview_crdt::HlcTimestamp::ZERO,
    )
    .unwrap();
    text.delete(4..6, OpId::new(PeerId(2), 11)).unwrap();
    text.reserve(4_096);
    // The first character opens the run; every further one extends it.
    let mut at = 4;
    text.insert(at, "a", OpId::new(peer, 1)).unwrap();
    at += 1;
    let (_, allocs) = count_allocs(|| {
        for i in 0..500u64 {
            let piece = if i % 2 == 0 { "ß" } else { "x" };
            let insert = text.insert(at, piece, OpId::new(peer, 2 + i)).unwrap();
            black_box(insert);
            at += piece.len();
        }
        black_box(text.as_str().len())
    });
    assert_eq!(allocs, 0, "typing must not allocate (saw {allocs})");
    // Receiving the same keystrokes from someone else.
    let ops: Vec<_> = (0..500u64)
        .map(|i| {
            nativeview_crdt::text::TextInsert {
                span: nativeview_crdt::text::IdSpan::new(OpId::new(peer, 502 + i), 1),
                parent: Some(OpId::new(peer, 501 + i)),
                side: nativeview_crdt::text::TextSide::Right,
            }
            .into_op("y")
        })
        .collect();
    let mut changes = Vec::with_capacity(4);
    let (_, allocs) = count_allocs(|| {
        for op in &ops {
            changes.clear();
            text.apply(op, &mut changes).unwrap();
            black_box(changes.len());
        }
    });
    assert_eq!(allocs, 0, "receiving keystrokes must not allocate (saw {allocs})");
}
