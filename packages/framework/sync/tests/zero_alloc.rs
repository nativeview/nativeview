//! Thread-local `CountingAlloc` zero-allocation steady-state guards for `nativeview-sync`:
//! - Warm `PresenceFrame` encode (`SliceWriter`) & zero-alloc decode (`PresenceFrameView`)
//! - `PresenceTable::ingest_update` & `PresenceTable::flush_dirty_frames_into`
//! - `PresenceThrottler::set_cursor` & `poll_flush_into`
//! - `SyncDoc::read_lww_scalar` & `SyncDoc::drain_dirty_slots`
//! - Warm `RgaList` reads (`SyncDoc::read_rga_visible_ids` & `RgaList::visible_ids`)

use std::hint::black_box;

use nativeview_crdt::RgaList;
use nativeview_sync::{
    encode_presence_frame_into, encode_single_presence_into, impl_sync_value_cbor, CrdtRecord,
    CrdtValue, HlcTimestamp, OpId, PeerId, PresenceEntryHeader, PresenceEntryRef,
    PresenceFrameHeader, PresenceFrameView, PresenceOp, PresenceTable, PresenceThrottler,
    PresenceTickScratch, RoomId, SessionId, StateKey, SyncDoc, SyncSlotId,
    MAX_PRESENCE_FRAME_BYTES, MAX_PRESENCE_PAYLOAD_BYTES, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};

#[derive(Debug, Clone, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct CachedCard {
    #[n(0)]
    title: String,
    #[n(1)]
    rank: u32,
}

impl_sync_value_cbor!(CachedCard);

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_alloc_positive_probe_observes_heap_alloc() {
    let (v, allocs) = count_allocs(|| black_box(vec![42u8; 64]));
    assert!(
        allocs >= 1 && v.len() == 64,
        "positive probe must observe >= 1 allocation (saw {allocs})"
    );
}

#[test]
fn presence_frame_encode_and_decode_zero_alloc() {
    let room = RoomId::of("bench.zero_alloc.presence");
    let meta = b"cursor-meta-payload";
    let entries: Vec<PresenceEntryRef<'_>> = (1..=16u64)
        .map(|i| {
            PresenceEntryRef::new(
                PeerId::new(i),
                i as u32,
                Some((i as f32 * 10.5, i as f32 * 4.25)),
                false,
                meta,
            )
            .expect("valid presence entry")
        })
        .collect();
    let header = PresenceFrameHeader::new(PresenceOp::Update, entries.len() as u16, room, 42_000);
    let mut stack_buf = [0u8; MAX_PRESENCE_FRAME_BYTES];
    let mut single_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];

    // Positive probe in this test too so running single test proves allocator is wired.
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 16]));
    assert!(probe >= 1);

    let (acc, allocs) = count_allocs(|| {
        let mut checksum = 0usize;
        for _ in 0..200 {
            let n = encode_presence_frame_into(
                black_box(header),
                black_box(&entries),
                &mut stack_buf,
            )
            .expect("encode batch");
            let view = PresenceFrameView::decode(black_box(&stack_buf[..n])).expect("decode batch");
            for entry in view.entries() {
                checksum = checksum.wrapping_add(entry.meta.len() + entry.header.seq as usize);
            }

            let single_n = encode_single_presence_into(
                black_box(room),
                PresenceOp::Update,
                42_001,
                black_box(entries[0]),
                &mut single_buf,
            )
            .expect("encode single");
            let single_view =
                PresenceFrameView::decode(black_box(&single_buf[..single_n])).expect("decode single");
            checksum = checksum.wrapping_add(single_view.entries().len());
        }
        checksum
    });
    black_box(acc);
    assert_eq!(
        allocs, 0,
        "warm PresenceFrame SliceWriter encode + PresenceFrameView decode must do 0 allocs (saw {allocs})"
    );
}

#[test]
fn presence_table_ingest_flush_and_throttler_zero_alloc() {
    let room = RoomId::of("bench.zero_alloc.table");
    let mut table = PresenceTable::new(256, 15_000);
    let mut scratch = PresenceTickScratch::with_capacity(256);
    let meta = b"ada-color-blue";

    // Pre-join 64 peers so the hot path exercises steady-state updates + coalesced tick flush.
    for i in 1..=64u32 {
        let sid = SessionId::new(i).expect("non-zero sid");
        let entry = PresenceEntryRef::new(
            PeerId::new(u64::from(i)),
            1,
            Some((i as f32, i as f32 * 2.0)),
            false,
            meta,
        )
        .expect("entry");
        let _ = table.ingest_update(Some(sid), entry, 1_000).expect("join");
    }
    let _ = table
        .flush_dirty_frames_into(room, 1_000, &mut scratch)
        .expect("warm flush");

    let mut throttler = PresenceThrottler::default();
    throttler.set_meta(meta).expect("set meta");
    let mut out_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    throttler.set_cursor(10.0, 20.0);
    let _ = throttler
        .poll_flush_into(room, PeerId::new(1), 1_000, &mut out_buf)
        .expect("warm throttler");

    let (total_frames, allocs) = count_allocs(|| {
        let mut frames = 0usize;
        for step in 2..=120u32 {
            let now = 1_000 + u64::from(step) * 33;
            for i in 1..=64u32 {
                let sid = SessionId::new(i).expect("non-zero sid");
                let entry = PresenceEntryRef {
                    header: PresenceEntryHeader::new(
                        PeerId::new(u64::from(i)),
                        step,
                        Some((step as f32 + i as f32, step as f32 * 0.5)),
                        false,
                        meta.len() as u16,
                    ),
                    meta,
                };
                let _ = table
                    .ingest_update(Some(sid), black_box(entry), now)
                    .expect("ingest update");
            }
            frames += table
                .flush_dirty_frames_into(black_box(room), now as u32, &mut scratch)
                .expect("flush tick");

            throttler.set_cursor(step as f32 * 3.0, step as f32 * 1.5);
            if let Some(len) = throttler
                .poll_flush_into(room, PeerId::new(1), now, &mut out_buf)
                .expect("poll throttler")
            {
                frames += len;
            }
        }
        frames
    });
    assert!(total_frames > 0);
    assert_eq!(
        allocs, 0,
        "steady-state PresenceTable::ingest_update + flush_dirty_frames_into + PresenceThrottler must do 0 allocs (saw {allocs})"
    );
}

#[test]
fn sync_doc_lww_read_dirty_drain_and_rga_warm_read_zero_alloc() {
    let mut doc = SyncDoc::new(PeerId::new(1));
    let k_num = StateKey::of("counter.lww");
    let k_list = StateKey::of("doc.blocks");

    doc.set_lww(k_num, &100u64, 1_000).expect("seed lww");
    for i in 1..=128u32 {
        let _ = doc.rga_push(k_list, &i).expect("seed rga");
    }

    let mut dirty_scratch: Vec<SyncSlotId> = Vec::with_capacity(64);
    doc.drain_dirty_slots(&mut dirty_scratch);
    assert_eq!(dirty_scratch.len(), 2);

    // Also build a standalone RgaList to verify direct `visible_ids_slice` warm read.
    let mut rga = RgaList::<u32>::new();
    for seq in 1..=128u64 {
        rga.push_back(OpId::new(PeerId::new(1), seq), seq as u32);
    }

    // Warm one more LWW overwrite (scalar U64 has zero heap payload) and drain once to warm capacity.
    let _ = doc.set_lww(k_num, &101u64, 1_001).expect("warm overwrite");
    doc.drain_dirty_slots(&mut dirty_scratch);

    let (acc, allocs) = count_allocs(|| {
        let mut sum = 0u64;
        for step in 0..200u64 {
            let _ = doc
                .set_lww(black_box(k_num), &black_box(step), 2_000 + step)
                .expect("lww scalar overwrite");
            if let Some(val) = doc.read_lww_scalar(black_box(k_num)) {
                sum = sum.wrapping_add(u64::from(matches!(val, nativeview_sync::CrdtValue::U64(_))));
            }
            sum = sum.wrapping_add(doc.read_lww_u64(black_box(k_num)).unwrap_or(0));
            doc.drain_dirty_slots(&mut dirty_scratch);
            sum = sum.wrapping_add(dirty_scratch.len() as u64);

            if let Some(vis) = doc.read_rga_visible_ids(black_box(k_list)) {
                sum = sum.wrapping_add(vis.len() as u64);
            }
            sum = sum.wrapping_add(black_box(rga.visible_ids()).len() as u64);
        }
        sum
    });
    black_box(acc);
    assert_eq!(
        allocs, 0,
        "warm SyncDoc LWW scalar read/write, drain_dirty_slots, and RgaList visible_ids must do 0 allocs (saw {allocs})"
    );
}

#[test]
fn presence_table_256_peers_full_256b_meta_and_sync_doc_cached_shared_and_remote_apply_zero_alloc() {
    // 1. Full `max_peers = 256` × maximum `256 B` metadata steady-state ingest + flush = 0 allocs.
    let room = RoomId::of("bench.zero_alloc.256x256");
    let mut table = PresenceTable::new(256, 15_000);
    let mut scratch = PresenceTickScratch::with_capacity(256);
    let full_meta = [0xABu8; MAX_PRESENCE_PAYLOAD_BYTES];

    for i in 1..=256u32 {
        let sid = SessionId::new(i).expect("non-zero sid");
        let entry = PresenceEntryRef::new(
            PeerId::new(u64::from(i)),
            1,
            Some((i as f32, i as f32 * 0.5)),
            false,
            &full_meta,
        )
        .expect("entry");
        let _ = table.ingest_update(Some(sid), entry, 1_000).expect("join 256");
    }
    let _ = table
        .flush_dirty_frames_into(room, 1_000, &mut scratch)
        .expect("warm 256x256 flush");

    let (total_frames, p_allocs) = count_allocs(|| {
        let mut frames = 0usize;
        for step in 2..=12u32 {
            let now = 1_000 + u64::from(step) * 33;
            for i in 1..=256u32 {
                let sid = SessionId::new(i).expect("sid");
                let entry = PresenceEntryRef {
                    header: PresenceEntryHeader::new(
                        PeerId::new(u64::from(i)),
                        step,
                        Some((step as f32, i as f32)),
                        false,
                        MAX_PRESENCE_PAYLOAD_BYTES as u16,
                    ),
                    meta: &full_meta,
                };
                let _ = table
                    .ingest_update(Some(sid), black_box(entry), now)
                    .expect("ingest 256x256");
            }
            frames += table
                .flush_dirty_frames_into(black_box(room), now as u32, &mut scratch)
                .expect("flush 256x256");
        }
        frames
    });
    assert!(total_frames >= 11 * 64);
    assert_eq!(
        p_allocs, 0,
        "256 peers × 256 B metadata ingest + flush_dirty_frames_into must do 0 allocs (saw {p_allocs})"
    );

    // 2. Warm `SyncDoc::read_lww_typed::<CachedCard>` (`Shared<T>` hit) + steady-state remote
    //    `SyncDoc::apply_record` (in-order scalar LWW overwrite) must perform 0 heap allocations.
    let mut doc = SyncDoc::new(PeerId::new(1));
    let k_card = StateKey::of("card.cached");
    let k_remote = StateKey::of("remote.scalar");
    doc.set_lww(
        k_card,
        &CachedCard {
            title: "Alpha".into(),
            rank: 7,
        },
        1_000,
    )
    .expect("seed card");
    // Prime `Shared<CachedCard>` cache once.
    let first_hit = doc
        .read_lww_typed::<CachedCard>(k_card)
        .expect("decode card")
        .expect("card present");
    assert_eq!(first_hit.rank, 7);

    // Prime remote peer slot & version vector entry once.
    let remote_peer = PeerId::new(2);
    let seed_remote = CrdtRecord::LwwSet {
        namespace: 0,
        entity_id: k_remote.raw(),
        field_id: 0,
        op_id: OpId::new(remote_peer, 1),
        timestamp: HlcTimestamp::new(1_000, 0, remote_peer.as_u64()),
        value: CrdtValue::U64(1),
    };
    let _ = doc.apply_record(&seed_remote, 1_000).expect("seed remote");
    let mut dirty = Vec::with_capacity(8);
    doc.drain_dirty_slots(&mut dirty);

    let (acc, doc_allocs) = count_allocs(|| {
        let mut total = 0u64;
        for seq in 2..=200u64 {
            let cached = doc
                .read_lww_typed::<CachedCard>(black_box(k_card))
                .expect("cached read")
                .expect("present");
            total = total.wrapping_add(u64::from(cached.rank));

            let rec = CrdtRecord::LwwSet {
                namespace: 0,
                entity_id: k_remote.raw(),
                field_id: 0,
                op_id: OpId::new(remote_peer, seq),
                timestamp: HlcTimestamp::new(1_000 + seq, 0, remote_peer.as_u64()),
                value: CrdtValue::U64(seq),
            };
            let _ = doc.apply_record(black_box(&rec), 1_000 + seq).expect("apply remote");
            doc.drain_dirty_slots(&mut dirty);
            total = total.wrapping_add(doc.read_lww_u64(k_remote).unwrap_or(0));
        }
        total
    });
    black_box(acc);
    assert_eq!(
        doc_allocs, 0,
        "warm read_lww_typed::<T> Shared<T> cache hit + in-order remote apply_record must do 0 allocs (saw {doc_allocs})"
    );
}

#[test]
fn cbor_validator_and_presence_lookups_zero_alloc() {
    // 1. Validate nested definite + indefinite CBOR arrays, maps, tags, and text with 0 allocs.
    //    {0: [1, 2, [_ "hi", 3]], 1: {_ "k": tag(0, "v")}}
    let nested_cbor: &[u8] = &[
        0xa2, // map(2)
        0x00, 0x83, 0x01, 0x02, 0x9f, 0x62, b'h', b'i', 0x03, 0xff, // 0: [1, 2, [_ "hi", 3]]
        0x01, 0xbf, 0x61, b'k', 0xc0, 0x61, b'v', 0xff, // 1: {_ "k": tag(0, "v")}
    ];
    let (res, cbor_allocs) = count_allocs(|| {
        for _ in 0..200 {
            nativeview_sync::value::validate_cbor_slice(
                black_box(nested_cbor),
                nativeview_sync::value::MAX_SYNC_CBOR_BYTES,
            )
            .expect("valid nested CBOR");
        }
    });
    black_box(res);
    assert_eq!(
        cbor_allocs, 0,
        "validate_cbor_slice on nested definite/indefinite CBOR must do 0 allocs (saw {cbor_allocs})"
    );

    // 2. PresenceTable::get and get_by_session lookups (hits & misses) must perform 0 allocs.
    let mut table = PresenceTable::new(64, 15_000);
    for i in 1..=32u32 {
        let sid = SessionId::new(i).expect("sid");
        let entry = PresenceEntryRef::new(
            PeerId::new(u64::from(i)),
            1,
            Some((i as f32, i as f32)),
            false,
            b"meta",
        )
        .expect("entry");
        let _ = table.ingest_update(Some(sid), entry, 1_000).expect("join");
    }

    let (hits, lookup_allocs) = count_allocs(|| {
        let mut count = 0usize;
        for i in 1..=40u32 {
            if let Some((slot, _)) = table.get(black_box(PeerId::new(u64::from(i)))) {
                count += usize::from(slot.seq > 0);
            }
            if let Some(sid) = SessionId::new(i)
                && let Some((_, meta)) = table.get_by_session(black_box(sid))
            {
                count += meta.len();
            }
        }
        count
    });
    assert_eq!(hits, 32 * (1 + 4));
    assert_eq!(
        lookup_allocs, 0,
        "PresenceTable::get and get_by_session must perform 0 allocs (saw {lookup_allocs})"
    );
}
