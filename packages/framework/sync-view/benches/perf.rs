//! Criterion micro-benchmarks for `nativeview-sync-view`:
//! - End-to-end LWW delta -> `poll_work` -> `Trigger::notify` -> `ReactiveSurface::reconcile`
//!   (1 dirty slot among 256 live mounted slots)
//! - End-to-end 30 Hz remote cursor ingest + trigger isolation + `ReactiveSurface::reconcile`
//! - Local `set_cursor` + throttled `poll_presence_into` hot path

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use core::cell::RefCell;
    use core::task::Waker;
    use std::hint::black_box;
    use std::rc::Rc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceId;
    use nativeview_reactive::try_use_context;
    use nativeview_sync::{
        encode_single_presence_into, PeerId, PresenceEntryRef, PresenceOp, RoomId, StateKey,
        SyncKey, SyncSlotKind, PRESENCE_SINGLE_UPDATE_BUF_LEN,
    };
    use nativeview_sync_view::{
        use_presence, use_presence_reader, use_synced_state, ManualSyncClock, RoomHandle,
        RoomProvider, Shared, SyncBridge, UsePresence,
    };
    use nativeview_tables::tables::{Transform, Visual};
    use nativeview_view::{table_effect, Node, ReactiveSurface};

    fn bench_sync_view_hot_paths(c: &mut Criterion) {
        let room_id = RoomId::of("bench.sync_view");
        let clock = Shared::new(ManualSyncClock::new(10_000));
        let room = RoomHandle::from_client_with_clock(
        nativeview_sync::SyncClient::with_peer_id(room_id, PeerId::new(1)),
        clock,
    );

        for i in 0..256u64 {
            let k = SyncKey::<u64>::from_state_key(StateKey::from_raw(0x2000 + i));
            let _ = room.set_lww(k, &i).expect("seed 256");
        }
        let hot_key = StateKey::from_raw(0x2000 + 128);

        let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let seed_entry =
            PresenceEntryRef::new(PeerId::new(2), 1, Some((1.0, 2.0)), false, b"meta")
                .expect("entry");
        let seed_len =
            encode_single_presence_into(room_id, PresenceOp::Update, 10_000, seed_entry, &mut pbuf)
                .expect("encode seed");
        let _ = room
            .ingest_presence_bytes(&pbuf[..seed_len], 10_000)
            .expect("seed peer");

        let captured: Rc<RefCell<Option<UsePresence<()>>>> = Rc::new(RefCell::new(None));
        let cap_mount = Rc::clone(&captured);
        let room_mount = room.clone();

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            RoomProvider::new(room_mount, move || {
                let presence = use_presence(|| ());
                let reader_meta = use_presence_reader::<()>();
                let reader_cur = use_presence_reader::<()>();
                let st = use_synced_state(SyncKey::<u64>::from_state_key(hot_key), || 0u64);
                let bridge = try_use_context::<SyncBridge>().expect("SyncBridge");
                for i in 0..256u64 {
                    let (slot, ver) = bridge
                        .room()
                        .ensure_slot(StateKey::from_raw(0x2000 + i), SyncSlotKind::Lww)
                        .expect("slot");
                    let _ = bridge.acquire_slot_trigger(slot, ver);
                }
                *cap_mount.borrow_mut() = Some(presence);

                Node::new()
                    .child(Node::new().with(table_effect(
                        move || reader_meta.online_count(),
                        |tx, node, &cnt: &usize| {
                            tx.edit::<Visual>(node).opacity(cnt as f32);
                        },
                    )))
                    .child(Node::new().with(table_effect(
                        move || {
                            let mut pos = (0.0f32, 0.0f32);
                            reader_cur.for_each_cursor(|cur| pos = (cur.x, cur.y));
                            pos
                        },
                        |tx, node, &(x, y): &(f32, f32)| {
                            tx.edit::<Transform>(node).translate_x(x).translate_y(y);
                        },
                    )))
                    .child(Node::new().with(table_effect(
                        move || st.get_copy(),
                        |tx, node, &v: &u64| {
                            tx.edit::<Visual>(node).opacity((v % 100) as f32 * 0.01);
                        },
                    )))
            })
        });

        let noop = Waker::noop();
        let _ = surface.reconcile(nativeview_abi::FrameId(1));
        let presence = captured.borrow().expect("captured presence");

        let mut step = 1u64;
        let mut frame = 2u64;
        c.bench_function("sync_view_flush_1_dirty_of_256_slots_and_reconcile", |b| {
            b.iter(|| {
                step = step.wrapping_add(1);
                frame = frame.wrapping_add(1);
                room.with_doc_mut(|doc| {
                    let _ = doc
                        .set_lww(black_box(hot_key), &black_box(step), 20_000 + step)
                        .expect("write");
                });
                let _ = surface.poll_work(noop);
                black_box(surface.reconcile(nativeview_abi::FrameId(frame)).is_empty())
            });
        });

        let mut seq = 2u32;
        let mut cursor_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        c.bench_function("sync_view_30hz_cursor_ingest_and_reconcile", |b| {
            b.iter(|| {
                seq = seq.wrapping_add(1);
                frame = frame.wrapping_add(1);
                let now = 20_000 + u64::from(seq) * 33;
                let entry = PresenceEntryRef::new(
                    PeerId::new(2),
                    seq,
                    Some((seq as f32 * 3.0, seq as f32 * 1.5)),
                    false,
                    b"meta",
                )
                .expect("entry");
                let n = encode_single_presence_into(
                    room_id,
                    PresenceOp::Update,
                    now as u32,
                    entry,
                    &mut cursor_buf,
                )
                .expect("encode");
                let _ = room
                    .ingest_presence_bytes(black_box(&cursor_buf[..n]), now)
                    .expect("ingest");
                let _ = surface.poll_work(noop);
                black_box(surface.reconcile(nativeview_abi::FrameId(frame)).is_empty())
            });
        });

        let mut local_step = 1u32;
        let mut tx_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        c.bench_function("sync_view_local_set_cursor_and_poll", |b| {
            b.iter(|| {
                local_step = local_step.wrapping_add(1);
                let now = 30_000 + u64::from(local_step) * 33;
                surface.run_in_runtime(|| {
                    presence.set_cursor(
                        black_box(local_step as f32),
                        black_box(local_step as f32 * 0.5),
                    );
                    black_box(
                        room.poll_presence_into(now, &mut tx_buf)
                            .expect("poll")
                            .unwrap_or(0),
                    )
                })
            });
        });
    }

    criterion_group!(benches, bench_sync_view_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
