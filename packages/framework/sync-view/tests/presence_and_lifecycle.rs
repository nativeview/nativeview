#![cfg(not(target_arch = "wasm32"))]
//! Presence cursor isolation, detached trigger recycling, panic safety in `default()` / `rebind`,
//! and unmounted-bridge `acquire_slot_trigger` tests for `nativeview-sync-view`.

use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::Waker;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{Signal, create_effect, try_use_context};
use nativeview_sync::{
    CrdtValue, PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerId, PresenceEntryRef, PresenceOp, RoomId,
    SyncError, SyncKey, SyncSlotId, SyncValue, encode_single_presence_into, impl_sync_value_cbor,
};
use nativeview_sync_view::prelude::*;
use nativeview_view::{KeyedRemount, Node, ReactiveSurface, Show, Text};

#[derive(Debug, Clone, Default, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct PeerProfile {
    #[n(0)]
    name: String,
    #[n(1)]
    color: String,
}

impl_sync_value_cbor!(PeerProfile);

fn pump_surface(surface: &mut ReactiveSurface, frame: &mut u64) {
    let noop = Waker::noop();
    for _ in 0..8 {
        let ready = surface.poll_work(noop);
        *frame += 1;
        let _ = surface.reconcile(nativeview_abi::FrameId(*frame));
        if !ready && !surface.has_dirty_work() {
            break;
        }
    }
}

#[test]
fn cursor_30hz_updates_trigger_zero_meta_effect_runs_and_zero_meta_decodes() {
    let room_id = RoomId::of("test.view.cursor_isolation");
    let room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        room_id,
        PeerId::new(1),
    ));

    let meta_runs = Rc::new(Cell::new(0usize));
    let cursor_runs = Rc::new(Cell::new(0usize));
    let last_online = Rc::new(Cell::new(0usize));
    let last_names: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let last_cursors: Rc<RefCell<Vec<(PeerId, f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let presence_box: Rc<RefCell<Option<UsePresence<PeerProfile>>>> = Rc::new(RefCell::new(None));

    let mr = Rc::clone(&meta_runs);
    let cr = Rc::clone(&cursor_runs);
    let lo = Rc::clone(&last_online);
    let ln = Rc::clone(&last_names);
    let lc = Rc::clone(&last_cursors);
    let pb = Rc::clone(&presence_box);
    let room_mount = room.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RoomProvider::new(room_mount, move || {
            let p = use_presence(|| PeerProfile {
                name: "Alice".to_owned(),
                color: "blue".to_owned(),
            });
            *pb.borrow_mut() = Some(p);

            let reader_meta = use_presence_reader::<PeerProfile>();
            create_effect(move || {
                mr.set(mr.get() + 1);
                lo.set(reader_meta.online_count());
                let names: Vec<String> = reader_meta
                    .peers_meta()
                    .iter()
                    .filter_map(|pm| pm.meta.as_ref().map(|m| m.name.clone()))
                    .collect();
                *ln.borrow_mut() = names;
            });

            let reader_cur = use_presence_reader::<PeerProfile>();
            create_effect(move || {
                cr.set(cr.get() + 1);
                let cursors: Vec<(PeerId, f32, f32)> = reader_cur
                    .others()
                    .iter()
                    .filter_map(|peer| peer.cursor.map(|(x, y)| (peer.peer_id, x, y)))
                    .collect();
                *lc.borrow_mut() = cursors;
            });

            Node::new()
        })
    });

    let mut frame = 0u64;
    pump_surface(&mut surface, &mut frame);
    assert_eq!(last_online.get(), 1);
    assert_eq!(*last_names.borrow(), vec!["Alice"]);

    let bob = PeerProfile {
        name: "Bob".to_owned(),
        color: "green".to_owned(),
    };
    let bob_bytes = match SyncValue::to_crdt_value(&bob).expect("encode bob") {
        CrdtValue::Bytes(b) => b,
        _ => unreachable!(),
    };
    let mut buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let join_entry =
        PresenceEntryRef::new(PeerId::new(2), 1, Some((10.0, 20.0)), false, &bob_bytes)
            .expect("join entry");
    let len = encode_single_presence_into(room_id, PresenceOp::Update, 1_000, join_entry, &mut buf)
        .expect("encode join");
    let _ = room
        .ingest_presence_bytes(&buf[..len], 1_000)
        .expect("ingest join");
    pump_surface(&mut surface, &mut frame);

    assert_eq!(last_online.get(), 2);
    assert_eq!(*last_names.borrow(), vec!["Alice", "Bob"]);
    assert_eq!(*last_cursors.borrow(), vec![(PeerId::new(2), 10.0, 20.0)]);

    let meta_before = meta_runs.get();
    let cursor_before = cursor_runs.get();

    for seq in 2..=61u32 {
        let now = 1_000 + u64::from(seq) * 33;
        let entry = PresenceEntryRef::new(
            PeerId::new(2),
            seq,
            Some((seq as f32 * 5.0, seq as f32 * 2.5)),
            false,
            &bob_bytes,
        )
        .expect("cursor entry");
        let n =
            encode_single_presence_into(room_id, PresenceOp::Update, now as u32, entry, &mut buf)
                .expect("encode move");
        let _ = room
            .ingest_presence_bytes(&buf[..n], now)
            .expect("ingest move");
        pump_surface(&mut surface, &mut frame);
    }

    assert_eq!(meta_runs.get(), meta_before);
    assert_eq!(cursor_runs.get(), cursor_before + 60);
    assert_eq!(
        *last_cursors.borrow(),
        vec![(PeerId::new(2), 61.0 * 5.0, 61.0 * 2.5)]
    );

    surface.run_in_runtime(|| {
        presence_box
            .borrow()
            .expect("presence")
            .set_cursor(100.0, 200.0);
    });
    pump_surface(&mut surface, &mut frame);
    assert_eq!(meta_runs.get(), meta_before);

    surface.run_in_runtime(|| {
        presence_box
            .borrow()
            .expect("presence")
            .update_meta(|m| m.name = "Alice (Editing)".to_owned());
    });
    pump_surface(&mut surface, &mut frame);
    assert_eq!(meta_runs.get(), meta_before + 1);
    assert_eq!(*last_names.borrow(), vec!["Alice (Editing)", "Bob"]);

    // Verify 0 metadata decodes on 30 Hz cursor moves.
    static DECODE_COUNT: AtomicUsize = AtomicUsize::new(0);
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    struct CountedMeta(String);
    impl SyncValue for CountedMeta {
        fn to_crdt_value(&self) -> Result<CrdtValue, SyncError> {
            Ok(CrdtValue::Utf8(self.0.clone()))
        }
        fn from_crdt_value(v: &CrdtValue) -> Result<Self, SyncError> {
            DECODE_COUNT.fetch_add(1, Ordering::Relaxed);
            match v {
                CrdtValue::Utf8(s) => Ok(Self(s.clone())),
                _ => Err(SyncError::InvalidValue("expected utf8")),
            }
        }
    }

    let cbor_room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        room_id,
        PeerId::new(1),
    ));
    cbor_room
        .set_local_meta(&CountedMeta("self".to_owned()))
        .expect("local meta");
    let seed =
        PresenceEntryRef::new(PeerId::new(2), 1, Some((1.0, 2.0)), false, b"bob").expect("seed");
    let slen = encode_single_presence_into(room_id, PresenceOp::Update, 100, seed, &mut buf)
        .expect("encode");
    let _ = cbor_room
        .ingest_presence_bytes(&buf[..slen], 100)
        .expect("ingest");
    assert_eq!(
        cbor_room.others_presence::<CountedMeta>()[0].meta,
        Some(CountedMeta("bob".to_owned()))
    );
    let decodes_after_seed = DECODE_COUNT.load(Ordering::Relaxed);
    for seq in 2..=31u32 {
        let now = 100 + u64::from(seq) * 33;
        let entry = PresenceEntryRef::new(
            PeerId::new(2),
            seq,
            Some((seq as f32 * 5.0, seq as f32 * 2.0)),
            false,
            b"bob",
        )
        .expect("entry");
        let n =
            encode_single_presence_into(room_id, PresenceOp::Update, now as u32, entry, &mut buf)
                .expect("encode");
        let _ = cbor_room
            .ingest_presence_bytes(&buf[..n], now)
            .expect("ingest");
        let _ = cbor_room.others_presence::<CountedMeta>();
        let _ = cbor_room.all_presence::<CountedMeta>();
    }
    assert_eq!(DECODE_COUNT.load(Ordering::Relaxed), decodes_after_seed);
}

#[test]
fn key_switch_and_unmount_recycle_detached_triggers_with_zero_leaks() {
    let room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        RoomId::of("test.view.recycle"),
        PeerId::new(1),
    ));
    let bridge_box: Rc<RefCell<Option<SyncBridge>>> = Rc::new(RefCell::new(None));
    type CtrlSignals = (Signal<bool>, Signal<u64>);
    let ctrl_box: Rc<RefCell<Option<CtrlSignals>>> = Rc::new(RefCell::new(None));

    let bb = Rc::clone(&bridge_box);
    let cb = Rc::clone(&ctrl_box);
    let room_mount = room.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RoomProvider::new(room_mount, move || {
            let show = Signal::new(true);
            let idx = Signal::new(1u64);
            let bridge = try_use_context::<SyncBridge>().expect("SyncBridge");
            *bb.borrow_mut() = Some(bridge);
            *cb.borrow_mut() = Some((show, idx));

            Show::new(show, move || {
                KeyedRemount::new(idx, |&k: &u64| {
                    let key = SyncKey::<u64>::from_state_key(StateKey::from_raw(500 + k));
                    let st = use_synced_state(key, move || k * 10);
                    Text(move || format!("{}", st.get_copy()))
                })
            })
        })
    });

    let mut frame = 0u64;
    pump_surface(&mut surface, &mut frame);

    let bridge = bridge_box.borrow().clone().expect("bridge");
    let (show_sig, idx_sig) = ctrl_box.borrow().expect("ctrl");
    assert_eq!(bridge.live_trigger_count(), 1);
    let initial_trigger_slots = surface.runtime().trigger_slot_count();

    for next in 2..=41u64 {
        surface.run_in_runtime(|| idx_sig.set(next));
        pump_surface(&mut surface, &mut frame);
        assert_eq!(bridge.live_trigger_count(), 1);
    }
    assert!(
        surface.runtime().trigger_slot_count() <= initial_trigger_slots + 2,
        "detached triggers must recycle in ReactiveRuntime free_triggers without growing (initial={initial_trigger_slots}, now={})",
        surface.runtime().trigger_slot_count()
    );

    surface.run_in_runtime(|| show_sig.set(false));
    pump_surface(&mut surface, &mut frame);
    assert_eq!(bridge.live_trigger_count(), 0);
    room.with_doc(|doc| {
        for meta in doc.meta_slice() {
            assert_eq!(meta.subscriber_count, 0);
        }
    });
}

#[test]
fn panic_in_default_during_use_synced_state_and_rebind_does_not_leak_or_double_release() {
    let room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        RoomId::of("test.view.panic_safety"),
        PeerId::new(1),
    ));
    let k1 = SyncKey::<u64>::from_state_key(StateKey::from_raw(901));
    let k2 = SyncKey::<u64>::from_state_key(StateKey::from_raw(902));
    let k3 = SyncKey::<u64>::from_state_key(StateKey::from_raw(903));

    let bridge_box: Rc<RefCell<Option<SyncBridge>>> = Rc::new(RefCell::new(None));
    let state_box: Rc<RefCell<Option<UseSyncedState<u64>>>> = Rc::new(RefCell::new(None));
    let show_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let bb = Rc::clone(&bridge_box);
    let sb = Rc::clone(&state_box);
    let shb = Rc::clone(&show_box);
    let room_mount = room.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RoomProvider::new(room_mount, move || {
            let show = Signal::new(true);
            *shb.borrow_mut() = Some(show);
            *bb.borrow_mut() = try_use_context::<SyncBridge>();

            // 1. Panic inside `use_synced_state`'s `default()` must NOT leak a slot or trigger!
            let panicking = catch_unwind(AssertUnwindSafe(|| {
                let _ = use_synced_state(k1, || -> u64 { panic!("boom in init default") });
            }));
            assert!(panicking.is_err());

            Show::new(show, move || {
                let st = use_synced_state(k2, || 22u64);
                *sb.borrow_mut() = Some(st);
                Text(move || format!("{}", st.get_copy()))
            })
        })
    });

    let mut frame = 0u64;
    pump_surface(&mut surface, &mut frame);

    let bridge = bridge_box.borrow().clone().expect("bridge");
    let st = state_box.borrow().expect("state");
    // Only k2 is retained; k1 never leaked a slot or trigger.
    assert_eq!(bridge.live_trigger_count(), 1);
    room.with_doc(|doc| {
        let total_subs: u32 = doc.meta_slice().iter().map(|m| m.subscriber_count).sum();
        assert_eq!(total_subs, 1);
    });

    // 2. Panic inside `rebind`'s `default()` must keep k2 intact without releasing k2 or leaking k3!
    let rebind_panic = surface.run_in_runtime(|| {
        catch_unwind(AssertUnwindSafe(|| {
            st.rebind(k3, || -> u64 { panic!("boom in rebind default") });
        }))
    });
    assert!(rebind_panic.is_err());
    assert_eq!(bridge.live_trigger_count(), 1);
    assert_eq!(surface.run_in_runtime(|| st.get_copy()), 22);
    room.with_doc(|doc| {
        let total_subs: u32 = doc.meta_slice().iter().map(|m| m.subscriber_count).sum();
        assert_eq!(total_subs, 1);
    });

    // Unmounting releases k2 cleanly once -> 0 triggers and 0 subscribers.
    surface.run_in_runtime(|| show_box.borrow().expect("show").set(false));
    pump_surface(&mut surface, &mut frame);
    assert_eq!(bridge.live_trigger_count(), 0);
    room.with_doc(|doc| {
        for meta in doc.meta_slice() {
            assert_eq!(meta.subscriber_count, 0);
        }
    });
}

#[test]
fn unmounted_sync_bridge_acquire_slot_trigger_returns_dead_trigger_without_leaking() {
    let room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        RoomId::of("test.view.unmounted_bridge"),
        PeerId::new(1),
    ));
    let bridge_box: Rc<RefCell<Option<SyncBridge>>> = Rc::new(RefCell::new(None));
    let show_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let bb = Rc::clone(&bridge_box);
    let sb = Rc::clone(&show_box);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sb.borrow_mut() = Some(show);
        Show::new(show, move || {
            let bb_inner = Rc::clone(&bb);
            RoomProvider::new(room.clone(), move || {
                *bb_inner.borrow_mut() = try_use_context::<SyncBridge>();
                Text("mounted")
            })
        })
    });

    let mut frame = 0u64;
    pump_surface(&mut surface, &mut frame);
    let bridge = bridge_box.borrow().clone().expect("bridge");

    surface.run_in_runtime(|| show_box.borrow().expect("show").set(false));
    pump_surface(&mut surface, &mut frame);
    assert!(!bridge.is_alive());
    let slots_before = surface.runtime().trigger_slot_count();

    let trig = surface.run_in_runtime(|| bridge.acquire_slot_trigger(SyncSlotId(7), 1));
    assert!(!surface.run_in_runtime(|| trig.is_alive()));
    assert_eq!(bridge.live_trigger_count(), 0);
    assert_eq!(surface.runtime().trigger_slot_count(), slots_before);
}
