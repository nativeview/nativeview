#![cfg(not(target_arch = "wasm32"))]
//! Thread-local `CountingAlloc` zero-allocation steady-state guards for `nve-sync-dioxus`:
//! - `DioxusSyncBridge::flush_dirty_slots` (1 dirty among 256 live slots) = 0 heap allocations
//! - Throttled `presence.set_cursor(x, y)` hot path + `poll_presence_into` + remote cursor ingest
//!   = 0 heap allocations
//! - Warm `UseSyncedState::get` (`Shared<T>` cache hit) & `UseSyncedCounter::value` = 0 allocs

use core::alloc::{GlobalAlloc, Layout};
use core::cell::{Cell, RefCell};
use std::alloc::System;
use std::hint::black_box;
use std::rc::Rc;

use dioxus_core::{consume_context, current_scope_id, use_hook, Element, VirtualDom};
use dioxus_core_macro::component;
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nve_dioxus::prelude::dioxus_elements;
use nve_dioxus::rsx;
use nve_sync::{
    encode_single_presence_into, PeerId, PresenceEntryRef, PresenceOp, RoomId, StateKey,
    SyncCounterKey, SyncKey, SyncSlotKind, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nve_sync_dioxus::{
    use_presence, use_presence_reader, use_synced_counter, use_synced_state, DioxusSyncBridge,
    ManualSyncClock, RoomHandle, RoomProvider, Shared, UsePresence, UseSyncedCounter,
    UseSyncedState,
};

struct CountingAlloc;

thread_local! {
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

// SAFETY: Delegates directly to `System` while tracking per-thread allocation counts.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
        // SAFETY: Forwards exact `layout` to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
        // SAFETY: Forwards exact `layout` to `System`.
        unsafe { System.alloc_zeroed(layout) }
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
    let (allocs, v) = measure_allocs(|| black_box(vec![7u8; 64]));
    assert!(allocs >= 1 && v.len() == 64, "positive probe saw {allocs}");
}

#[test]
fn flush_dirty_slots_and_throttled_set_cursor_hot_path_are_zero_alloc() {
    let room_id = RoomId::of("zero_alloc.dioxus.bridge");
    let clock = Shared::new(ManualSyncClock::new(10_000));
    let room = RoomHandle::local_client_with_clock(room_id, PeerId::new(1), clock.clone());

    // Pre-create 256 LWW scalar slots so slot slab & hash map are fully warmed.
    let mut keys = Vec::with_capacity(256);
    for i in 0..256u64 {
        let key = SyncKey::<u64>::from_state_key(StateKey::from_raw(0x1000 + i));
        let _ = room.set_lww(key, &i).expect("seed slot");
        keys.push(key);
    }
    let subscribed_key = keys[42];
    let unsubscribed_key = keys[100];
    let counter_key = SyncCounterKey::of("zero_alloc.counter");
    let _ = room.pn_increment(counter_key.state_key(), 5).expect("seed counter");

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
        DioxusSyncBridge,
        UsePresence<()>,
        UseSyncedState<u64>,
        UseSyncedCounter,
        Signal<u32>,
    );
    let captured: Rc<RefCell<Option<Captured>>> = Rc::new(RefCell::new(None));

    #[component]
    fn CursorSubscriber() -> Element {
        let reader = use_presence_reader::<()>();
        let _ = reader.cursors();
        rsx! { text { "cursors" } }
    }

    #[component]
    fn Inner() -> Element {
        let presence = use_presence(|| ());
        let state = use_synced_state(
            SyncKey::<u64>::from_state_key(StateKey::from_raw(0x1000 + 42)),
            || 0u64,
        );
        let counter = use_synced_counter(SyncCounterKey::of("zero_alloc.counter"));
        let raw_sig = use_hook(|| Signal::new_in_scope(0u32, current_scope_id()));
        let _val = state.get();
        let _cnt = counter.value();
        let _raw = *raw_sig.read();
        let cap = consume_context::<Rc<RefCell<Option<Captured>>>>();
        let bridge = consume_context::<DioxusSyncBridge>();
        use_hook(|| {
            // Acquire all 256 dense slot signals in provider scope so flush scans a live 256-slot slab.
            for i in 0..256u64 {
                let (slot, ver) = bridge
                    .room()
                    .ensure_slot(StateKey::from_raw(0x1000 + i), SyncSlotKind::Lww)
                    .expect("ensure slot");
                let _ = bridge.acquire_slot_signal(slot, ver);
            }
            *cap.borrow_mut() = Some((bridge.clone(), presence, state, counter, raw_sig));
        });
        rsx! {
            view {
                text { "ready" }
                CursorSubscriber {}
            }
        }
    }

    #[component]
    fn Root() -> Element {
        let room = consume_context::<RoomHandle>();
        rsx! {
            RoomProvider {
                room: room,
                Inner {}
            }
        }
    }

    let mut vdom = VirtualDom::new(Root);
    vdom.insert_any_root_context(Box::new(room.clone()));
    vdom.insert_any_root_context(Box::new(Rc::clone(&captured)));
    vdom.rebuild_in_place();

    let (bridge, presence, state_handle, counter_handle, mut raw_sig) = captured
        .borrow()
        .clone()
        .expect("Inner must capture bridge and hooks");

    // Warm one full cycle of flush_dirty_slots, raw_sig.set, set_cursor, poll_presence_into,
    // and remote cursor ingest inside `vdom.in_runtime` so Dioxus's dirty scope queue and
    // `SyncDoc`'s `Shared<u64>` cache are warm.
    let mut tx_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    vdom.in_runtime(|| {
        let _ = bridge.flush_dirty_slots();
        let _ = room.set_lww(subscribed_key, &999u64).expect("warm write");
        let _ = room.set_lww(unsubscribed_key, &888u64).expect("warm write 2");
        let _ = bridge.flush_dirty_slots();
        raw_sig.set(1);
        presence.set_cursor(10.0, 20.0);
        let _ = room.poll_presence_into(10_033, &mut tx_buf).expect("warm poll");
        let _ = bridge.flush_dirty_slots();
        let _ = state_handle.get();
        let _ = counter_handle.value();
    });
    vdom.render_immediate(&mut dioxus_core::NoOpMutations);
    // Prime one post-render flush cycle so Dioxus's parked-task waker queue is settled before measurement.
    vdom.in_runtime(|| {
        room.with_doc_mut(|doc| {
            let _ = doc
                .set_lww(unsubscribed_key.state_key(), &777u64, 15_000)
                .expect("post-render warm write");
        });
        let _ = bridge.flush_dirty_slots();
        raw_sig.set(2);
    });

    // Positive probe in this test too.
    let (probe, _) = measure_allocs(|| black_box(vec![1u8; 32]));
    assert!(probe >= 1);

    // 1a. Quiet `flush_dirty_slots` across 256 live slots = 0 total heap allocations!
    let (quiet_allocs, quiet_updated) = vdom.in_runtime(|| {
        measure_allocs(|| {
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
        "quiet DioxusSyncBridge::flush_dirty_slots must do 0 heap allocations (saw {quiet_allocs})"
    );

    // 1b. Dirty `flush_dirty_slots` on an unsubscribed live slot signal (1 dirty among 256 live
    //     slots) = 0 total heap allocations (proves zero bridge/runtime/SyncDoc allocations)!
    let (unsub_flush_allocs, unsub_total) = vdom.in_runtime(|| {
        measure_allocs(|| {
            let mut total = 0usize;
            for step in 1..=100u64 {
                room.with_doc_mut(|doc| {
                    let _ = doc
                        .set_lww(
                            black_box(unsubscribed_key.state_key()),
                            &black_box(step),
                            20_000 + step,
                        )
                        .expect("lww scalar write");
                });
                total += bridge.flush_dirty_slots();
            }
            total
        })
    });
    assert_eq!(unsub_total, 100);
    assert_eq!(
        unsub_flush_allocs, 0,
        "dirty unsubscribed DioxusSyncBridge::flush_dirty_slots must do 0 heap allocations (saw {unsub_flush_allocs})"
    );

    // 1c. Dirty `flush_dirty_slots` on a subscribed live slot signal (1 dirty among 256 live slots)
    //     adds EXACTLY 0 bridge allocations on top of dioxus-signals' own `Signal::set`!
    let (raw_sig_allocs, _) = vdom.in_runtime(|| {
        measure_allocs(|| {
            for step in 3..=102u32 {
                raw_sig.set(black_box(step));
            }
        })
    });
    let (sub_flush_allocs, sub_total) = vdom.in_runtime(|| {
        measure_allocs(|| {
            let mut total = 0usize;
            for step in 1..=100u64 {
                room.with_doc_mut(|doc| {
                    let _ = doc
                        .set_lww(
                            black_box(subscribed_key.state_key()),
                            &black_box(step),
                            21_000 + step,
                        )
                        .expect("lww scalar write");
                });
                total += bridge.flush_dirty_slots();
            }
            total
        })
    });
    assert_eq!(sub_total, 100);
    assert_eq!(
        sub_flush_allocs, raw_sig_allocs,
        "subscribed DioxusSyncBridge::flush_dirty_slots must add 0 bridge allocs over raw Signal::set (flush={sub_flush_allocs}, raw={raw_sig_allocs})"
    );

    // 2a. Throttled `presence.set_cursor(x, y)` + `poll_presence_into` + remote cursor ingest
    //     (without subscriber signal notify) = 0 total heap allocations!
    let (cursor_io_allocs, emitted) = vdom.in_runtime(|| {
        measure_allocs(|| {
            let mut bytes_written = 0usize;
            for step in 2..=120u32 {
                let now = 20_000 + u64::from(step) * 16; // 60 Hz pointer moves, 30 Hz throttled emit
                presence.set_cursor(black_box(step as f32 * 2.5), black_box(step as f32 * 1.25));
                if let Some(n) = room
                    .poll_presence_into(now, &mut tx_buf)
                    .expect("poll presence")
                {
                    bytes_written += n;
                }
                let remote_entry = PresenceEntryRef::new(
                    PeerId::new(2),
                    step,
                    Some((step as f32, step as f32 * 0.5)),
                    false,
                    b"peer2",
                )
                .expect("remote entry");
                let rlen = encode_single_presence_into(
                    room_id,
                    PresenceOp::Update,
                    now as u32,
                    remote_entry,
                    &mut remote_buf,
                )
                .expect("encode remote");
                let _ = room
                    .ingest_presence_bytes(black_box(&remote_buf[..rlen]), now)
                    .expect("ingest remote");
            }
            bytes_written
        })
    });
    assert!(emitted > 0);
    assert_eq!(
        cursor_io_allocs, 0,
        "throttled presence.set_cursor + poll_presence_into + remote cursor ingest must do 0 allocs (saw {cursor_io_allocs})"
    );

    // 2b. Flushing dirty `presence_cursor_signal` WITH active `CursorSubscriber` adds EXACTLY 0
    //     bridge allocations over raw `Signal::set`!
    vdom.in_runtime(|| {
        let _ = bridge.flush_dirty_slots();
    });
    let (cursor_flush_allocs, cursor_flushed) = vdom.in_runtime(|| {
        measure_allocs(|| {
            let mut total = 0usize;
            for step in 200..300u32 {
                let now = 30_000 + u64::from(step) * 33;
                let remote_entry = PresenceEntryRef::new(
                    PeerId::new(2),
                    step,
                    Some((step as f32, step as f32 * 0.25)),
                    false,
                    b"peer2",
                )
                .expect("remote entry");
                let rlen = encode_single_presence_into(
                    room_id,
                    PresenceOp::Update,
                    now as u32,
                    remote_entry,
                    &mut remote_buf,
                )
                .expect("encode remote");
                let _ = room
                    .ingest_presence_bytes(black_box(&remote_buf[..rlen]), now)
                    .expect("ingest remote");
                total += bridge.flush_dirty_slots();
            }
            total
        })
    });
    assert_eq!(cursor_flushed, 100);
    assert_eq!(
        cursor_flush_allocs, raw_sig_allocs,
        "subscribed cursor flush must add 0 bridge allocs over raw Signal::set (flush={cursor_flush_allocs}, raw={raw_sig_allocs})"
    );

    // 3. Warm `UseSyncedState::get` (cached `Shared<u64>`) + `UseSyncedCounter::value` = 0 allocs!
    vdom.in_runtime(|| {
        // Prime cached `Shared<u64>` once after the loop writes above.
        let _ = state_handle.get();
        let (read_allocs, acc) = measure_allocs(|| {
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
