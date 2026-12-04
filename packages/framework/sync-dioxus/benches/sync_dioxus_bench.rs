//! Criterion micro-benchmarks for `nativeview-sync-dioxus`:
//! - `flush_dirty_slots` (1 dirty slot among 256 live mounted slots)
//! - 30 Hz remote cursor signal isolation (ingest + flush waking ONLY cursor signal, 0 meta wakes)
//! - Local `set_cursor` + throttled `poll_presence_into` hot path

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use core::cell::RefCell;
    use std::hint::black_box;
    use std::rc::Rc;

    use criterion::{criterion_group, Criterion};
    use dioxus_core::{consume_context, use_hook, Element, NoOpMutations, VirtualDom};
    use dioxus_core_macro::component;
    use nativeview_dioxus::prelude::dioxus_elements;
    use nativeview_dioxus::rsx;
    use nativeview_sync::{
        encode_single_presence_into, PeerId, PresenceEntryRef, PresenceOp, RoomId, StateKey,
        SyncKey, SyncSlotKind, PRESENCE_SINGLE_UPDATE_BUF_LEN,
    };
    use nativeview_sync_dioxus::{
        use_presence, use_presence_reader, use_synced_state, DioxusSyncBridge, ManualSyncClock,
        RoomHandle, RoomProvider, Shared, UsePresence,
    };

    fn bench_sync_dioxus_hot_paths(c: &mut Criterion) {
        let room_id = RoomId::of("bench.sync_dioxus");
        let clock = Shared::new(ManualSyncClock::new(10_000));
        let room = RoomHandle::local_client_with_clock(room_id, PeerId::new(1), clock);

        for i in 0..256u64 {
            let k = SyncKey::<u64>::from_state_key(StateKey::from_raw(0x2000 + i));
            let _ = room.set_lww(k, &i).expect("seed 256");
        }
        let hot_key = StateKey::from_raw(0x2000 + 128);

        let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        let seed_entry =
            PresenceEntryRef::new(PeerId::new(2), 1, Some((1.0, 2.0)), false, b"meta").expect("entry");
        let seed_len =
            encode_single_presence_into(room_id, PresenceOp::Update, 10_000, seed_entry, &mut pbuf)
                .expect("encode seed");
        let _ = room.ingest_presence_bytes(&pbuf[..seed_len], 10_000).expect("seed peer");

        type Captured = (DioxusSyncBridge, UsePresence<()>);
        let captured: Rc<RefCell<Option<Captured>>> = Rc::new(RefCell::new(None));

        #[component]
        fn MetaLeaf() -> Element {
            let p = use_presence_reader::<()>();
            let _ = p.online_count();
            rsx! { text { "m" } }
        }

        #[component]
        fn CursorLeaf() -> Element {
            let p = use_presence_reader::<()>();
            let _ = p.cursors();
            rsx! { text { "c" } }
        }

        #[component]
        fn SlotLeaf() -> Element {
            let st = use_synced_state(
                SyncKey::<u64>::from_state_key(StateKey::from_raw(0x2000 + 128)),
                || 0u64,
            );
            let _ = st.get();
            rsx! { text { "s" } }
        }

        #[component]
        fn BenchInner() -> Element {
            let presence = use_presence(|| ());
            let bridge = consume_context::<DioxusSyncBridge>();
            let cap = consume_context::<Rc<RefCell<Option<Captured>>>>();
            use_hook(|| {
                for i in 0..256u64 {
                    let (slot, ver) = bridge
                        .room()
                        .ensure_slot(StateKey::from_raw(0x2000 + i), SyncSlotKind::Lww)
                        .expect("slot");
                    let _ = bridge.acquire_slot_signal(slot, ver);
                }
                *cap.borrow_mut() = Some((bridge.clone(), presence));
            });
            rsx! {
                view {
                    MetaLeaf {}
                    CursorLeaf {}
                    SlotLeaf {}
                }
            }
        }

        #[component]
        fn BenchRoot() -> Element {
            let room = consume_context::<RoomHandle>();
            rsx! {
                RoomProvider {
                    room: room,
                    BenchInner {}
                }
            }
        }

        let mut vdom = VirtualDom::new(BenchRoot);
        vdom.insert_any_root_context(Box::new(room.clone()));
        vdom.insert_any_root_context(Box::new(Rc::clone(&captured)));
        vdom.rebuild_in_place();
        let (bridge, presence) = captured.borrow().clone().expect("captured");
        vdom.in_runtime(|| {
            let _ = bridge.flush_dirty_slots();
        });
        vdom.render_immediate(&mut NoOpMutations);

        let mut step = 1u64;
        c.bench_function("sync_dioxus_flush_1_dirty_of_256_slots", |b| {
            b.iter(|| {
                step = step.wrapping_add(1);
                vdom.in_runtime(|| {
                    room.with_doc_mut(|doc| {
                        let _ = doc
                            .set_lww(black_box(hot_key), &black_box(step), 20_000 + step)
                            .expect("write");
                    });
                    black_box(bridge.flush_dirty_slots())
                })
            });
        });

        let mut seq = 2u32;
        let mut cursor_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        c.bench_function("sync_dioxus_30hz_cursor_signal_isolation", |b| {
            b.iter(|| {
                seq = seq.wrapping_add(1);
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
                vdom.in_runtime(|| {
                    let _ = room
                        .ingest_presence_bytes(black_box(&cursor_buf[..n]), now)
                        .expect("ingest");
                    black_box(bridge.flush_dirty_slots())
                })
            });
        });

        let mut local_step = 1u32;
        let mut tx_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
        c.bench_function("sync_dioxus_local_set_cursor_and_poll", |b| {
            b.iter(|| {
                local_step = local_step.wrapping_add(1);
                let now = 30_000 + u64::from(local_step) * 33;
                vdom.in_runtime(|| {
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

    criterion_group!(benches, bench_sync_dioxus_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
