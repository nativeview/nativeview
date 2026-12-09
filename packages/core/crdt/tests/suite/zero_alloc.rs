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
