//! Thread-local `CountingAlloc` zero-allocation steady-state guards for `nve-sync`:
//! - Warm `PresenceFrame` encode (`SliceWriter`) & zero-alloc decode (`PresenceFrameView`)
//! - `PresenceTable::ingest_update` & `PresenceTable::flush_dirty_frames_into`
//! - `PresenceThrottler::set_cursor` & `poll_flush_into`
//! - `SyncDoc::read_lww_scalar` & `SyncDoc::drain_dirty_slots`
//! - Warm `RgaList` reads (`SyncDoc::read_rga_visible_ids` & `RgaList::visible_ids_slice`)

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use nve_interop::crdt::RgaList;
use nve_sync::{
    encode_presence_frame_into, encode_single_presence_into, OpId, PeerId, PresenceEntryHeader,
    PresenceEntryRef, PresenceFrameHeader, PresenceFrameView, PresenceOp, PresenceTable,
    PresenceThrottler, PresenceTickScratch, RoomId, SessionId, StateKey, SyncDoc, SyncSlotId,
    MAX_PRESENCE_FRAME_BYTES, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};

struct CountingAlloc;

thread_local! {
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

// SAFETY: Delegates directly to `System` while tracking per-thread allocation counts via
// `try_with` so thread teardown or concurrent threads never panic or race.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
        // SAFETY: Forwards exact `layout` to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwards exact `(ptr, layout)` previously allocated by `System`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
        // SAFETY: Forwards exact realloc parameters to `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (usize, R) {
    THREAD_ALLOCS.with(|c| c.set(0));
    let out = f();
    let count = THREAD_ALLOCS.with(Cell::get);
    (count, out)
}

#[test]
fn counting_alloc_positive_probe_observes_heap_alloc() {
    let (allocs, v) = measure_allocs(|| black_box(vec![42u8; 64]));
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
    let (probe, _) = measure_allocs(|| black_box(vec![1u8; 16]));
    assert!(probe >= 1);

    let (allocs, acc) = measure_allocs(|| {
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

    let (allocs, total_frames) = measure_allocs(|| {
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

    let (allocs, acc) = measure_allocs(|| {
        let mut sum = 0u64;
        for step in 0..200u64 {
            let _ = doc
                .set_lww(black_box(k_num), &black_box(step), 2_000 + step)
                .expect("lww scalar overwrite");
            if let Some(val) = doc.read_lww_scalar(black_box(k_num)) {
                sum = sum.wrapping_add(u64::from(matches!(val, nve_sync::CrdtValue::U64(_))));
            }
            sum = sum.wrapping_add(doc.read_lww_u64(black_box(k_num)).unwrap_or(0));
            doc.drain_dirty_slots(&mut dirty_scratch);
            sum = sum.wrapping_add(dirty_scratch.len() as u64);

            if let Some(vis) = doc.read_rga_visible_ids(black_box(k_list)) {
                sum = sum.wrapping_add(vis.len() as u64);
            }
            sum = sum.wrapping_add(black_box(rga.visible_ids_slice()).len() as u64);
            sum = sum.wrapping_add(black_box(rga.visible_ids()).len() as u64);
        }
        sum
    });
    black_box(acc);
    assert_eq!(
        allocs, 0,
        "warm SyncDoc LWW scalar read/write, drain_dirty_slots, and RgaList visible_ids_slice must do 0 allocs (saw {allocs})"
    );
}
