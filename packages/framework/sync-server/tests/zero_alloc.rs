//! `CountingAlloc` zero-allocation steady-state guards for `nve-sync-server`.
//!
//! Run with `cargo test --locked -p nve-sync-server --test zero_alloc -- --test-threads=1`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use nve_backend_web::WebBackend;
use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_sync::{
    encode_single_presence_into, PeerId, PeerRole, PresenceEntryHeader, PresenceEntryRef,
    PresenceOp, RoomConfig, RoomId, SessionId, SyncBody, SyncFrame, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nve_sync_server::{
    HtmlDsdConfig, HtmlDsdProjection, RoomRegistry, SyncPresenceTickScratch, UiProjection,
};
use nve_tables::tables::{StreamBoundary, StreamSlotRole, TextContent};

struct CountingAlloc;

thread_local! {
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `std::alloc::System` while incrementing a per-thread counter so
// parallel test threads never interfere with each other's zero-allocation assertions.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().saturating_add(1)));
        // SAFETY: Forwarded straight to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwarded straight to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().saturating_add(1)));
        // SAFETY: Forwarded straight to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = THREAD_ALLOCS.with(Cell::get);
    let out = f();
    let after = THREAD_ALLOCS.with(Cell::get);
    (out, after.saturating_sub(before))
}

#[test]
fn counting_alloc_detects_heap_allocations() {
    let (_, allocs) = count_allocs(|| {
        let mut v = Vec::with_capacity(64);
        v.push(42u64);
        std::hint::black_box(v)
    });
    assert!(
        allocs >= 1,
        "CountingAlloc positive probe must observe heap allocations"
    );
}

#[test]
fn room_registry_presence_tick_64_peers_is_zero_alloc() {
    let room_id = RoomId::of("zero-alloc-presence-64");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id).with_max_peers(128));

    let mut outbound = Vec::with_capacity(256);
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let peer_count = 64usize;

    for i in 1..=peer_count {
        let sid = SessionId::new(i as u32).expect("nonzero sid");
        let pid = PeerId::new(i as u64);
        let join = SyncFrame::new(
            room_id,
            SyncBody::JoinRoom {
                peer_id: pid,
                role: PeerRole::CrdtPeer,
                token: String::new(),
                version_vector: Default::default(),
            },
        )
        .encode_bytes()
        .expect("encode join");
        outbound.clear();
        registry
            .handle_sync_frame_bytes(sid, &join, 1_000, &mut outbound)
            .expect("join room");
    }

    let mut scratch = SyncPresenceTickScratch::with_capacity(peer_count);

    // Warm pass: ingest 64 cursor updates and flush once so all Vec capacities are warmed.
    for round in 1..=2u32 {
        let ts = 2_000 + u64::from(round) * 33;
        for i in 1..=peer_count {
            let sid = SessionId::new(i as u32).expect("nonzero sid");
            let pid = PeerId::new(i as u64);
            let entry = PresenceEntryRef {
                header: PresenceEntryHeader {
                    peer_id: pid,
                    seq: round,
                    cursor_x_bits: (i as f32 + round as f32).to_bits(),
                    cursor_y_bits: (i as f32 * 2.0).to_bits(),
                    flags: 0,
                    meta_len: 0,
                },
                meta: &[],
            };
            let len = encode_single_presence_into(
                room_id,
                PresenceOp::Update,
                ts as u32,
                entry,
                &mut stack,
            )
            .expect("encode presence");
            outbound.clear();
            registry
                .handle_presence_bytes(sid, &stack[..len], ts, &mut outbound)
                .expect("ingest presence");
        }
        let _ = registry
            .tick_presence_into(ts, &mut scratch, |_rid, _sids, _bytes| {})
            .expect("warm tick");
    }

    // Queue steady-state cursor moves for all 64 peers.
    let tick_ts = 3_000u64;
    for i in 1..=peer_count {
        let sid = SessionId::new(i as u32).expect("nonzero sid");
        let pid = PeerId::new(i as u64);
        let entry = PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id: pid,
                seq: 10,
                cursor_x_bits: (i as f32 + 100.0).to_bits(),
                cursor_y_bits: (i as f32 + 200.0).to_bits(),
                flags: 0,
                meta_len: 0,
            },
            meta: &[],
        };
        let len = encode_single_presence_into(
            room_id,
            PresenceOp::Update,
            tick_ts as u32,
            entry,
            &mut stack,
        )
        .expect("encode presence");
        outbound.clear();
        registry
            .handle_presence_bytes(sid, &stack[..len], tick_ts, &mut outbound)
            .expect("ingest presence");
    }

    let mut frame_bytes_seen = 0usize;
    let mut peer_targets_seen = 0usize;
    let (res, allocs) = count_allocs(|| {
        registry.tick_presence_into(tick_ts, &mut scratch, |_rid, sids, raw| {
            frame_bytes_seen += raw.len();
            peer_targets_seen += sids.len();
        })
    });
    let (frames, any_expired) = res.expect("steady-state tick");
    assert!(frames >= 1, "expected packed presence frame(s) for 64 peers");
    assert!(!any_expired);
    assert!(frame_bytes_seen > 0);
    assert_eq!(peer_targets_seen, frames * peer_count);
    assert_eq!(
        allocs, 0,
        "steady-state 64-peer RoomRegistry::tick_presence_into must perform 0 heap allocations"
    );
}

#[test]
fn html_dsd_projection_clean_frame_and_dirty_slot_scan_are_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let output_child;
    let input_child;

    {
        let mut tx = store.tx();
        let out_slot = tx.create();
        tx.edit::<StreamBoundary>(out_slot)
            .stream_slot("board-output")
            .slot_role(Some(StreamSlotRole::Output));

        let in_slot = tx.create();
        tx.edit::<StreamBoundary>(in_slot)
            .stream_slot("title-input")
            .slot_role(Some(StreamSlotRole::Input));
        tx.set_children(NodeId::ROOT, &[out_slot, in_slot]);

        output_child = tx.create();
        tx.set_children(out_slot, &[output_child]);
        tx.edit::<TextContent>(output_child).text("Initial");

        input_child = tx.create();
        tx.set_children(in_slot, &[input_child]);
        tx.edit::<TextContent>(input_child).text("Draft");

        tx.commit_into(&mut changes);
    }

    let mut proj = HtmlDsdProjection::new(WebBackend::new(), HtmlDsdConfig::default());
    let init = proj.emit_initial(&store).expect("emit_initial");
    assert!(init.is_some());

    // 1. Clean ChangeSet: both scan and emit_commit must be 0 heap allocations.
    let empty_changes = ChangeSet::default();
    let (clean_res, clean_allocs) = count_allocs(|| proj.emit_commit(&store, &empty_changes));
    assert!(clean_res.expect("clean commit").is_none());
    assert_eq!(
        clean_allocs, 0,
        "HtmlDsdProjection::emit_commit on a clean ChangeSet must perform 0 heap allocations"
    );

    // 2. Mutate ONLY inside StreamSlotRole::Input: scan + emit_commit must skip with 0 allocs!
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(input_child).text("Draft v2");
        tx.commit_into(&mut changes);
    }
    let (input_res, input_allocs) = count_allocs(|| proj.emit_commit(&store, &changes));
    assert!(
        input_res.expect("input-only commit").is_none(),
        "StreamSlotRole::Input mutations must never emit output chunks"
    );
    assert_eq!(
        input_allocs, 0,
        "HtmlDsdProjection::emit_commit on input-only changes must perform 0 heap allocations"
    );

    // 3. Mutate inside StreamSlotRole::Output: scan_dirty_output_slots itself must be 0 allocs.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(output_child).text("Updated");
        tx.commit_into(&mut changes);
    }
    let (dirty_len, scan_allocs) =
        count_allocs(|| proj.scan_dirty_output_slots(&store, &changes).len());
    assert_eq!(dirty_len, 1);
    assert_eq!(
        scan_allocs, 0,
        "HtmlDsdProjection::scan_dirty_output_slots must perform 0 heap allocations"
    );
}
