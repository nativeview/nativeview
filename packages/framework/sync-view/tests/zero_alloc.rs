#![cfg(not(target_arch = "wasm32"))]
//! Thread-local `CountingAlloc` TRUE 0-allocation steady-state guards for `nativeview-sync-view`:
//! - Quiet & dirty `SyncBridge::flush_dirty_slots` (1 dirty among 256 live slots) = 0 heap allocs
//! - End-to-end incoming LWW scalar delta -> `poll_work` -> `Trigger::notify` ->
//!   `ReactiveSurface::reconcile` updating `NodeStore` = **0 heap allocations**
//! - End-to-end 30 Hz remote cursor ingest -> `poll_work` -> `presence_cursor_trigger.notify` ->
//!   `ReactiveSurface::reconcile` updating cursor `Transform` in `NodeStore` = **0 heap allocs**
//! - Throttled local `presence.set_cursor(x, y)` + `poll_presence_into` = 0 heap allocs
//! - Warm `UseSyncedState::get` + `UseSyncedCounter::value` = 0 heap allocs

use core::cell::RefCell;
use core::task::Waker;
use std::hint::black_box;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_reactive::try_use_context;
use nativeview_sync::{
    encode_single_presence_into, PeerId, PresenceEntryRef, PresenceOp, RoomId, StateKey,
    SyncCounterKey, SyncKey, SyncSlotKind, SyncTextKey, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nativeview_sync_view::{
    use_presence, use_presence_reader, use_synced_counter, use_synced_state, ManualSyncClock,
    RoomHandle, RoomProvider, Shared, SyncBridge, UsePresence, UseSyncedCounter, UseSyncedState,
};
use nativeview_tables::tables::{Transform, Visual};
use nativeview_tables::TestIdExt;
use nativeview_view::{table_effect, Node, ReactiveSurface};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_alloc_positive_probe_observes_heap_alloc() {
    let (v, allocs) = count_allocs(|| black_box(vec![7u8; 64]));
    assert!(allocs >= 1 && v.len() == 64, "positive probe saw {allocs}");
}

#[test]
fn end_to_end_sync_delta_and_30hz_cursor_reconcile_are_true_zero_alloc() {
    let room_id = RoomId::of("zero_alloc.view.bridge");
    let clock = Shared::new(ManualSyncClock::new(10_000));
    let room = RoomHandle::local_client_with_clock(room_id, PeerId::new(1), clock);

    // Pre-create 256 LWW scalar slots so slot slab & hash map are fully warmed.
    let mut keys = Vec::with_capacity(256);
    for i in 0..256u64 {
        let key = SyncKey::<u64>::from_state_key(StateKey::from_raw(0x1000 + i));
        let _ = room.set_lww(key, &i).expect("seed slot");
        keys.push(key);
    }
    let subscribed_key = keys[42];
    let counter_key = SyncCounterKey::of("zero_alloc.view.counter");
    let _ = room
        .pn_increment(counter_key.state_key(), 5)
        .expect("seed counter");

    // Pre-join remote peer #2 so steady-state presence ingest hits an existing PresenceTable slot.
    let mut remote_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let seed_entry =
        PresenceEntryRef::new(PeerId::new(2), 1, Some((1.0, 2.0)), false, b"peer2").expect("entry");
    let seed_len =
        encode_single_presence_into(room_id, PresenceOp::Update, 10_000, seed_entry, &mut remote_buf)
            .expect("encode seed");
    let _ = room
        .ingest_presence_bytes(&remote_buf[..seed_len], 10_000)
        .expect("ingest seed");

    type Captured = (
        SyncBridge,
        UsePresence<()>,
        UseSyncedState<u64>,
        UseSyncedCounter,
    );
    let captured: Rc<RefCell<Option<Captured>>> = Rc::new(RefCell::new(None));
    let cap_mount = Rc::clone(&captured);
    let room_mount = room.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RoomProvider::new(room_mount, {
            let cap_inner = Rc::clone(&cap_mount);
            move || -> Node {
                let presence = use_presence(|| ());
                let reader = use_presence_reader::<()>();
                let state = use_synced_state(subscribed_key, || 0u64);
                let counter = use_synced_counter(counter_key);
                let bridge = try_use_context::<SyncBridge>().expect("SyncBridge context");
                for i in 0..256u64 {
                    let (slot, ver) = bridge
                        .room()
                        .ensure_slot(StateKey::from_raw(0x1000 + i), SyncSlotKind::Lww)
                        .expect("ensure slot");
                    let _ = bridge.acquire_slot_trigger(slot, ver);
                }
                *cap_inner.borrow_mut() = Some((bridge, presence, state, counter));

                Node::new()
                    .child(
                        Node::new()
                            .test_id("synced-scalar")
                            .with(table_effect(
                                move || state.get_copy(),
                                |tx, node, &val: &u64| {
                                    tx.edit::<Visual>(node).opacity((val % 100) as f32 * 0.01);
                                },
                            )),
                    )
                    .child(
                        Node::new()
                            .test_id("synced-counter")
                            .with(table_effect(
                                move || counter.value(),
                                |tx, node, &val: &i64| {
                                    tx.edit::<Visual>(node).opacity((val.rem_euclid(100)) as f32 * 0.01);
                                },
                            )),
                    )
                    .child(
                        Node::new()
                            .test_id("remote-cursor")
                            .with(table_effect(
                                move || {
                                    let mut pos = (0.0f32, 0.0f32);
                                    reader.for_each_cursor(|c| {
                                        pos = (c.x, c.y);
                                    });
                                    pos
                                },
                                |tx, node, &(x, y)| {
                                    tx.edit::<Transform>(node).translate_x(x).translate_y(y);
                                },
                            )),
                    )
            }
        })
    });

    // Frame 1 mount + warm-up cycles so all ChangeSet / effect / trigger buffers have capacity.
    let noop = Waker::noop();
    let _ = surface.reconcile(nativeview_abi::FrameId(1));
    let (bridge, presence, state_handle, counter_handle) = captured
        .borrow()
        .clone()
        .expect("captured bridge and hooks");

    let mut tx_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let mut frame = 2u64;
    for warm in 1..=3u64 {
        room.with_doc_mut(|doc| {
            let _ = doc
                .set_lww(subscribed_key.state_key(), &warm, 15_000 + warm)
                .expect("warm lww");
            let _ = doc.pn_increment(counter_key.state_key(), 1).expect("warm pn");
        });
        let warm_entry = PresenceEntryRef::new(
            PeerId::new(2),
            (warm as u32) + 1,
            Some((warm as f32 * 10.0, warm as f32 * 5.0)),
            false,
            b"peer2",
        )
        .expect("warm entry");
        let wlen = encode_single_presence_into(
            room_id,
            PresenceOp::Update,
            15_000 + warm as u32,
            warm_entry,
            &mut remote_buf,
        )
        .expect("warm encode");
        let _ = room
            .ingest_presence_bytes(&remote_buf[..wlen], 15_000 + warm)
            .expect("warm ingest");
        surface.run_in_runtime(|| {
            presence.set_cursor(warm as f32 * 4.0, warm as f32 * 2.0);
        });
        let _ = room
            .poll_presence_into(15_000 + warm * 33, &mut tx_buf)
            .expect("warm poll");
        let _ = surface.poll_work(noop);
        let _ = surface.reconcile(nativeview_abi::FrameId(frame));
        frame += 1;
    }

    let (_, probe) = count_allocs(|| black_box(vec![1u8; 32]));
    assert!(probe >= 1);

    // 1. Quiet `flush_dirty_slots` across 256 live slots = 0 heap allocations.
    let (quiet_updated, quiet_allocs) = surface.run_in_runtime(|| {
        count_allocs(|| {
            let mut total = 0usize;
            for _ in 0..100 {
                total += bridge.flush_dirty_slots();
            }
            total
        })
    });
    assert_eq!(quiet_updated, 0);
    assert_eq!(
        quiet_allocs, 0,
        "quiet SyncBridge::flush_dirty_slots must do 0 allocs (saw {quiet_allocs})"
    );

    // 2. TRUE 0-alloc end-to-end: incoming LWW scalar delta -> poll_work -> Trigger::notify ->
    //    ReactiveSurface::reconcile updating NodeStore Visual::opacity!
    let (reconciled_lww, lww_allocs) = count_allocs(|| {
        let mut count = 0usize;
        for step in 10..110u64 {
            room.with_doc_mut(|doc| {
                let _ = doc
                    .set_lww(
                        black_box(subscribed_key.state_key()),
                        &black_box(step),
                        20_000 + step,
                    )
                    .expect("lww write");
            });
            if surface.poll_work(noop) {
                let changes = surface.reconcile(nativeview_abi::FrameId(frame));
                frame += 1;
                if !changes.is_empty() {
                    count += 1;
                }
            }
        }
        count
    });
    assert_eq!(reconciled_lww, 100);
    assert_eq!(
        lww_allocs, 0,
        "end-to-end LWW delta -> Trigger::notify -> ReactiveSurface::reconcile must perform 0 heap allocations (saw {lww_allocs})"
    );
    let scalar_node = surface
        .store()
        .get_by_test_id("synced-scalar")
        .expect("synced-scalar node");
    let scalar_vis = surface
        .store()
        .try_row::<Visual>(scalar_node)
        .expect("Visual row on synced-scalar");
    assert!(
        (scalar_vis.opacity() - 0.09).abs() < 1e-6,
        "synced-scalar Visual::opacity must reflect final step=109 (0.09), got {}",
        scalar_vis.opacity()
    );

    // 3. TRUE 0-alloc end-to-end: 30 Hz remote cursor ingest -> poll_work ->
    //    presence_cursor_trigger.notify -> ReactiveSurface::reconcile updating Transform!
    let (reconciled_cursors, cursor_allocs) = count_allocs(|| {
        let mut count = 0usize;
        for step in 100..200u32 {
            let now = 30_000 + u64::from(step) * 33;
            let entry = PresenceEntryRef::new(
                PeerId::new(2),
                step,
                Some((step as f32 * 3.0, step as f32 * 1.5)),
                false,
                b"peer2",
            )
            .expect("cursor entry");
            let rlen = encode_single_presence_into(
                room_id,
                PresenceOp::Update,
                now as u32,
                entry,
                &mut remote_buf,
            )
            .expect("encode remote");
            let _ = room
                .ingest_presence_bytes(black_box(&remote_buf[..rlen]), now)
                .expect("ingest remote");
            if surface.poll_work(noop) {
                let changes = surface.reconcile(nativeview_abi::FrameId(frame));
                frame += 1;
                if !changes.is_empty() {
                    count += 1;
                }
            }
        }
        count
    });
    assert_eq!(reconciled_cursors, 100);
    assert_eq!(
        cursor_allocs, 0,
        "end-to-end 30 Hz cursor ingest -> Trigger::notify -> ReactiveSurface::reconcile must perform 0 heap allocations (saw {cursor_allocs})"
    );

    // Verify the cursor node in NodeStore actually received the last reconciled coordinates!
    let cursor_node = surface
        .store()
        .get_by_test_id("remote-cursor")
        .expect("cursor node");
    let tf = surface
        .store()
        .try_row::<Transform>(cursor_node)
        .expect("Transform row");
    assert_eq!(tf.translate_x(), 199.0 * 3.0);
    assert_eq!(tf.translate_y(), 199.0 * 1.5);

    // 4. Local 60 Hz `presence.set_cursor` + 30 Hz throttled `poll_presence_into` = 0 allocs.
    let (emitted, local_cursor_allocs) = surface.run_in_runtime(|| {
        count_allocs(|| {
            let mut bytes = 0usize;
            for step in 1..=120u32 {
                let now = 40_000 + u64::from(step) * 16;
                presence.set_cursor(black_box(step as f32 * 2.0), black_box(step as f32));
                if let Some(n) = room
                    .poll_presence_into(now, &mut tx_buf)
                    .expect("poll presence")
                {
                    bytes += n;
                }
            }
            bytes
        })
    });
    assert!(emitted > 0);
    assert_eq!(
        local_cursor_allocs, 0,
        "throttled local set_cursor + poll_presence_into must do 0 allocs (saw {local_cursor_allocs})"
    );

    // 5. Warm `UseSyncedState::get` + `UseSyncedCounter::value` = 0 allocs.
    surface.run_in_runtime(|| {
        let _ = state_handle.get();
        let (acc, read_allocs) = count_allocs(|| {
            let mut sum = 0u64;
            for _ in 0..200 {
                sum = sum.wrapping_add(*state_handle.get());
                sum = sum.wrapping_add(counter_handle.value() as u64);
            }
            sum
        });
        black_box(acc);
        assert_eq!(
            read_allocs, 0,
            "warm UseSyncedState::get + UseSyncedCounter::value must do 0 allocs (saw {read_allocs})"
        );
    });
}

#[test]
fn warm_text_reads_and_polls_for_changes_are_zero_alloc() {
    let room = RoomHandle::local_client(RoomId::of("zero_alloc.view.text"), PeerId::new(1));
    let key = SyncTextKey::of("body");
    let (slot, _) = room
        .ensure_slot(key.state_key(), SyncSlotKind::Text)
        .expect("slot");
    room.edit_text(key, false, |text| text.insert(0, "some text"))
        .expect("edit");
    let mut seen = room.text_revision_slot(slot);
    let mut changes = Vec::with_capacity(4);
    black_box(room.read_text_slot(slot));
    let (_, allocs) = count_allocs(|| {
        for _ in 0..100 {
            black_box(room.read_text_slot(slot).len());
            black_box(room.text_changes_slot(slot, &mut seen, &mut changes));
        }
    });
    assert_eq!(allocs, 0, "an editor that polls must not allocate (saw {allocs})");
}
