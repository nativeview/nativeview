#![cfg(not(target_arch = "wasm32"))]
//! End-to-end `ReactiveSurface` integration tests for `nativeview-sync-view`:
//! 1. Two mounted `ReactiveSurface` peers linked via `MemorySyncHub` exercising optimistic local
//!    updates, `is_pending_ack`, remote CRDT convergence (LWW + RGA + PN-Counter), and
//!    `AuthorityMode::ServerValidated` rejection + automatic UI rollback & `last_rejected()`.
//! 2. 30 Hz remote cursor trigger isolation: 0 effect runs on `use_presence` / `.online_count()` /
//!    `.peers_meta()` while waking cursor overlay every frame + 0 metadata decodes.
//! 3. Key rebind, `KeyedRemount`, and unmount detached `Trigger` recycling (0 leaks, bounded slots).
//! 4. In-process `RoomHandle::from_doc` parity + `LiveSlot` / `LiveInputSlot` `StreamBoundary`
//!    (`Output` / `Input`) emission.
//! 5. `ReactiveRoomProvider` room swap, idle wake suppression, and `JoinAck` `rebind_local_peer`.

use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicUsize, Ordering};
use core::task::Waker;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_reactive::{create_effect, try_use_context, LocalSignal, Signal};
use nativeview_sync::{
    decode_presence_meta, encode_single_presence_into, impl_sync_value_cbor, AuthorityMode,
    CrdtRecord, CrdtValue, MemorySyncHub, OpId, PeerId, PeerPrincipal, PresenceEntryRef,
    PresenceOp, PresenceTable, RoomConfig, RoomId, RoomPolicy, RoomStatus, SessionId, SyncBody,
    SyncClient, SyncCounterKey, SyncDoc, SyncError, SyncFrame, SyncKey, SyncListKey,
    SyncRejectReason, SyncValue, VersionVector, PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nativeview_sync_view::prelude::*;
use nativeview_sync_view::StreamBoundary;
use nativeview_tables::TestIdExt;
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

const ROOM_ID: RoomId = RoomId::of("test.view.multiplayer");
const TITLE_KEY: SyncKey<String> = SyncKey::of("doc.title");
const TASKS_KEY: SyncListKey<String> = SyncListKey::of("doc.tasks");
const VOTES_KEY: SyncCounterKey = SyncCounterKey::of("doc.votes");

fn sync_room_to_hub<P: RoomPolicy>(
    hub: &mut MemorySyncHub<P>,
    sid: SessionId,
    room: &RoomHandle,
    now_ms: u64,
) {
    while let Some(frame) = room.pop_sync_outbound() {
        let bytes = frame.encode_bytes().expect("encode outbound");
        let decoded = SyncFrame::decode(&bytes, hub.room().config().max_delta_bytes)
            .expect("decode outbound");
        let _ = hub.room_mut().handle_sync_frame(sid, decoded, now_ms);
    }
    let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    if let Ok(Some(n)) = room.poll_presence_into(now_ms, &mut pbuf) {
        let _ = hub.room_mut().handle_presence_bytes(sid, &pbuf[..n], now_ms);
    }
}

fn deliver_hub_to_rooms<P: RoomPolicy>(
    hub: &mut MemorySyncHub<P>,
    peers: &[(SessionId, &RoomHandle)],
    now_ms: u64,
) {
    let mut scratch = nativeview_sync::PresenceTickScratch::with_capacity(16);
    let _ = hub.room_mut().flush_presence_tick(now_ms, &mut scratch);

    for _ in 0..8 {
        for &(sid, room) in peers {
            sync_room_to_hub(hub, sid, room, now_ms);
        }
        let mut out = Vec::new();
        let n = hub.room_mut().drain_all_outbound(&mut out);
        if n == 0 {
            break;
        }
        let max_delta = hub.room().config().max_delta_bytes;
        for (sid, pkt) in out {
            let Some(&(_, room)) = peers.iter().find(|&&(s, _)| s == sid) else {
                continue;
            };
            match pkt.channel {
                nativeview_sync::OutboundChannel::ReliableSync => {
                    let frame = SyncFrame::decode(&pkt.payload, max_delta).expect("decode sync");
                    room.ingest_sync_frame(frame, now_ms).expect("ingest sync");
                }
                nativeview_sync::OutboundChannel::ReliablePresence
                | nativeview_sync::OutboundChannel::PresenceDatagram => {
                    let _ = room
                        .ingest_presence_bytes(&pkt.payload, now_ms)
                        .expect("ingest presence");
                }
            }
        }
    }
}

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

struct RejectBannedTitlePolicy;

impl RoomPolicy for RejectBannedTitlePolicy {
    fn validate_record(
        &self,
        principal: &PeerPrincipal,
        record: &CrdtRecord,
    ) -> Result<(), (SyncRejectReason, &'static str)> {
        if principal.role == nativeview_sync::PeerRole::ReadOnly {
            return Err((SyncRejectReason::Unauthorized, "read-only"));
        }
        if let CrdtRecord::LwwSet {
            value: CrdtValue::Utf8(s),
            ..
        } = record
            && s == "BANNED"
        {
            return Err((SyncRejectReason::Unauthorized, "banned title rejected"));
        }
        Ok(())
    }
}

#[derive(Clone)]
struct PeerObserved {
    status: Rc<RefCell<RoomStatus>>,
    title: Rc<RefCell<String>>,
    pending_ack: Rc<Cell<bool>>,
    last_rejected: Rc<Cell<Option<SyncRejectReason>>>,
    tasks: Rc<RefCell<Vec<(OpId, String)>>>,
    votes: Rc<Cell<i64>>,
    state_handle: Rc<RefCell<Option<UseSyncedState<String>>>>,
    list_handle: Rc<RefCell<Option<UseSyncedList<String>>>>,
    counter_handle: Rc<RefCell<Option<UseSyncedCounter>>>,
}

impl Default for PeerObserved {
    fn default() -> Self {
        Self {
            status: Rc::new(RefCell::new(RoomStatus::Offline)),
            title: Rc::new(RefCell::new(String::new())),
            pending_ack: Rc::new(Cell::new(false)),
            last_rejected: Rc::new(Cell::new(None)),
            tasks: Rc::new(RefCell::new(Vec::new())),
            votes: Rc::new(Cell::new(0)),
            state_handle: Rc::new(RefCell::new(None)),
            list_handle: Rc::new(RefCell::new(None)),
            counter_handle: Rc::new(RefCell::new(None)),
        }
    }
}

fn build_collab_surface(room: RoomHandle, obs: PeerObserved) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        RoomProvider::new(room, move || {
            let status = use_room_status();
            let title = use_synced_value(TITLE_KEY, || "Untitled".to_owned());
            let tasks = use_synced_list(TASKS_KEY);
            let votes = use_synced_counter(VOTES_KEY);

            *obs.state_handle.borrow_mut() = Some(title);
            *obs.list_handle.borrow_mut() = Some(tasks);
            *obs.counter_handle.borrow_mut() = Some(votes);

            let obs_s = obs.clone();
            create_effect(move || {
                *obs_s.status.borrow_mut() = status.get();
            });
            let obs_t = obs.clone();
            create_effect(move || {
                *obs_t.title.borrow_mut() = (*title.get()).clone();
                obs_t.pending_ack.set(title.is_pending_ack());
                obs_t.last_rejected.set(title.last_rejected());
            });
            let obs_l = obs.clone();
            create_effect(move || {
                *obs_l.tasks.borrow_mut() = tasks
                    .items()
                    .iter()
                    .map(|it| (it.id, it.value.clone()))
                    .collect();
            });
            let obs_v = obs.clone();
            create_effect(move || {
                obs_v.votes.set(votes.value());
            });

            Text("collab")
        })
    })
}

#[test]
fn two_mounted_surfaces_converge_and_rollback_server_validated_rejects() {
    let clock = Shared::new(ManualSyncClock::new(5_000));
    let mut hub = MemorySyncHub::with_policy(
        RoomConfig::new(ROOM_ID).with_authority_mode(AuthorityMode::ServerValidated),
        RejectBannedTitlePolicy,
        42,
    );

    let mut c1 = SyncClient::new(ROOM_ID, PeerId::new(1));
    let mut c2 = SyncClient::new(ROOM_ID, PeerId::new(2));
    c1.connect();
    c2.connect();
    let r1 = RoomHandle::from_client_with_clock(c1, clock.clone());
    let r2 = RoomHandle::from_client_with_clock(c2, clock.clone());
    let s1 = SessionId::new(1).expect("s1");
    let s2 = SessionId::new(2).expect("s2");

    let obs1 = PeerObserved::default();
    let obs2 = PeerObserved::default();
    let mut surf1 = build_collab_surface(r1.clone(), obs1.clone());
    let mut surf2 = build_collab_surface(r2.clone(), obs2.clone());
    let (mut f1, mut f2) = (0u64, 0u64);
    pump_surface(&mut surf1, &mut f1);
    pump_surface(&mut surf2, &mut f2);

    assert_eq!(*obs1.status.borrow(), RoomStatus::Connecting);
    assert_eq!(*obs1.title.borrow(), "Untitled");
    assert_eq!(*obs2.title.borrow(), "Untitled");

    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_surface(&mut surf1, &mut f1);
    pump_surface(&mut surf2, &mut f2);
    assert_eq!(*obs1.status.borrow(), RoomStatus::Connected);
    assert_eq!(*obs2.status.borrow(), RoomStatus::Connected);

    clock.advance(10);
    let item_a = surf1.run_in_runtime(|| {
        let st = obs1.state_handle.borrow().expect("state");
        let list = obs1.list_handle.borrow().expect("list");
        let cnt = obs1.counter_handle.borrow().expect("counter");
        st.set("Roadmap v1".to_owned());
        let a = list.push("Design".to_owned());
        let _b = list.push("Build".to_owned());
        let _c = list.insert_at(1, "Review".to_owned());
        cnt.increment(10);
        cnt.decrement(3);
        a
    });
    pump_surface(&mut surf1, &mut f1);
    assert_eq!(*obs1.title.borrow(), "Roadmap v1");
    assert!(obs1.pending_ack.get());
    assert_eq!(obs1.votes.get(), 7);
    let p1_labels: Vec<String> = obs1.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    assert_eq!(p1_labels, vec!["Design", "Review", "Build"]);

    clock.advance(15);
    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_surface(&mut surf1, &mut f1);
    pump_surface(&mut surf2, &mut f2);

    assert!(!obs1.pending_ack.get());
    assert_eq!(*obs2.title.borrow(), "Roadmap v1");
    assert_eq!(obs2.votes.get(), 7);
    let p2_labels: Vec<String> = obs2.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    assert_eq!(p2_labels, vec!["Design", "Review", "Build"]);

    clock.advance(20);
    surf2.run_in_runtime(|| {
        let list = obs2.list_handle.borrow().expect("list2");
        let cnt = obs2.counter_handle.borrow().expect("cnt2");
        list.remove(item_a);
        let _ = list.insert_after(None, "Kickoff".to_owned());
        cnt.increment(5);
    });
    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_surface(&mut surf1, &mut f1);
    pump_surface(&mut surf2, &mut f2);

    let p1_after: Vec<String> = obs1.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    let p2_after: Vec<String> = obs2.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    assert_eq!(p1_after, vec!["Kickoff", "Review", "Build"]);
    assert_eq!(p1_after, p2_after);
    assert_eq!(obs1.votes.get(), 12);
    assert_eq!(obs2.votes.get(), 12);

    // ServerValidated rejection -> automatic rollback + last_rejected().
    clock.advance(25);
    surf1.run_in_runtime(|| {
        obs1.state_handle
            .borrow()
            .expect("state")
            .set("BANNED".to_owned());
    });
    pump_surface(&mut surf1, &mut f1);
    assert_eq!(*obs1.title.borrow(), "BANNED");
    assert!(obs1.pending_ack.get());

    clock.advance(10);
    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_surface(&mut surf1, &mut f1);
    pump_surface(&mut surf2, &mut f2);

    assert_eq!(*obs1.title.borrow(), "Roadmap v1");
    assert_eq!(obs1.last_rejected.get(), Some(SyncRejectReason::Unauthorized));
    assert!(!obs1.pending_ack.get());
    assert_eq!(*obs2.title.borrow(), "Roadmap v1");
}

#[test]
fn cursor_30hz_updates_trigger_zero_meta_effect_runs_and_zero_meta_decodes() {
    let room_id = RoomId::of("test.view.cursor_isolation");
    let room = RoomHandle::local_client(room_id, PeerId::new(1));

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
        let n = encode_single_presence_into(room_id, PresenceOp::Update, now as u32, entry, &mut buf)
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

    let cbor_room = RoomHandle::local_client(room_id, PeerId::new(1));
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
        let n = encode_single_presence_into(room_id, PresenceOp::Update, now as u32, entry, &mut buf)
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
    let room = RoomHandle::local_client(RoomId::of("test.view.recycle"), PeerId::new(1));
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

    // Switch across 40 keys -> live_trigger_count stays 1 AND ReactiveRuntime trigger table stays
    // bounded (slots recycled directly via `Trigger::dispose` without any tombstone pool!).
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

    // Unmount child -> 0 live triggers and 0 subscriber_count across all slots!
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
fn in_process_doc_room_handle_and_live_slots_emit_stream_boundary_roles() {
    let room_id = RoomId::of("test.view.in_process_sdui");
    let mut doc = SyncDoc::new(PeerId::new(999));
    let _ = doc.set_lww(TITLE_KEY.state_key(), &"Server SSR Title".to_owned(), 1_000);
    let room = RoomHandle::from_doc(room_id, doc, PresenceTable::new(16, 15_000));
    let room_mount = room.clone();

    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RoomProvider::new(room_mount, || {
            let title = use_synced_state(TITLE_KEY, || "Fallback".to_owned());
            let status = use_room_status();
            Node::new()
                .child(
                    LiveSlot::new("feed")
                        .test_id("live-feed")
                        .child(Text(move || format!("{:?}:{}", status.get(), title.get()))),
                )
                .child(
                    LiveInputSlot::new("composer")
                        .test_id("live-composer")
                        .child(Text("draft")),
                )
        })
    });
    surface
        .commit_to(FrameId(1), &mut web)
        .expect("initial commit");

    let html = web.render_html(surface.store());
    assert!(html.contains("Connected:Server SSR Title"), "{html}");
    assert!(html.contains("data-nv-stream-slot=\"feed\""), "{html}");
    assert!(html.contains("data-nv-slot-role=\"output\""), "{html}");
    assert!(html.contains("data-nv-stream-slot=\"composer\""), "{html}");
    assert!(html.contains("data-nv-slot-role=\"input\""), "{html}");

    let feed_node = surface.store().get_by_test_id("live-feed").expect("feed");
    let feed_b = surface
        .store()
        .try_row::<StreamBoundary>(feed_node)
        .expect("feed StreamBoundary");
    assert_eq!(feed_b.stream_slot(), "feed");
    assert_eq!(feed_b.slot_role(), Some(StreamSlotRole::Output));

    let comp_node = surface
        .store()
        .get_by_test_id("live-composer")
        .expect("composer");
    let comp_b = surface
        .store()
        .try_row::<StreamBoundary>(comp_node)
        .expect("composer StreamBoundary");
    assert_eq!(comp_b.stream_slot(), "composer");
    assert_eq!(comp_b.slot_role(), Some(StreamSlotRole::Input));

    let _ = room
        .set_lww(TITLE_KEY, &"Updated Live".to_owned())
        .expect("in-process write");
    let mut host_records = Vec::new();
    assert_eq!(room.take_host_records(&mut host_records), 1);
    surface
        .commit_to(FrameId(2), &mut web)
        .expect("updated commit");
    assert!(web
        .render_html(surface.store())
        .contains("Connected:Updated Live"));
}

#[test]
fn reactive_room_provider_swap_idle_wakes_and_join_ack_rebind() {
    assert_eq!(decode_presence_meta::<String>(b""), Some(String::new()));
    assert_eq!(decode_presence_meta::<Vec<u8>>(b""), Some(Vec::new()));

    let room_id = RoomId::of("test.view.regressions");
    let room = RoomHandle::local_client(room_id, PeerId::new(1));
    let wakes = Shared::new(AtomicUsize::new(0));
    let wakes_cb = Shared::clone(&wakes);
    let wake_tok = room.set_ui_wake_callback(Shared::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));
    for _ in 0..20 {
        room.with_client_mut(|_c| {});
        room.with_doc_mut(|_d| {});
    }
    assert_eq!(wakes.load(Ordering::Relaxed), 0);

    room.set_local_meta(&"Alice".to_owned()).expect("meta");
    let _ = room.drain_dirty_ui(&mut Vec::new());
    let wakes_before = wakes.load(Ordering::Relaxed);
    room.ingest_sync_frame(
        SyncFrame::new(
            room_id,
            SyncBody::JoinAck {
                assigned_peer_id: PeerId::new(42),
                authority_mode: AuthorityMode::CrdtPeer,
                presence_hz: 30,
                max_presence_bytes: 256,
                room_epoch: 1,
                version_vector: VersionVector::new(),
            },
        ),
        1_000,
    )
    .expect("join ack");
    assert!(wakes.load(Ordering::Relaxed) > wakes_before);
    assert_eq!(room.peers_meta::<String>()[0].peer_id, PeerId::new(42));
    room.clear_ui_wake_callback(wake_tok);

    // ReactiveRoomProvider cleanly swaps rooms and detaches old room wake callback.
    let room_a = RoomHandle::local_client(RoomId::of("swap.a"), PeerId::new(1));
    let room_b = RoomHandle::local_client(RoomId::of("swap.b"), PeerId::new(2));
    let _ = room_a.set_lww(TITLE_KEY, &"Room A".to_owned());
    let _ = room_b.set_lww(TITLE_KEY, &"Room B".to_owned());

    let active_room_sig: Rc<RefCell<Option<LocalSignal<RoomHandle>>>> = Rc::new(RefCell::new(None));
    let observed_title: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    let ars = Rc::clone(&active_room_sig);
    let ot = Rc::clone(&observed_title);
    let ra_init = room_a.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sig = LocalSignal::new(ra_init);
        *ars.borrow_mut() = Some(sig);
        ReactiveRoomProvider::new(sig, move || {
            let title = use_synced_state(TITLE_KEY, || "Empty".to_owned());
            let ot_inner = Rc::clone(&ot);
            create_effect(move || {
                *ot_inner.borrow_mut() = (*title.get()).clone();
            });
            Text("swapped")
        })
    });

    let mut frame = 0u64;
    pump_surface(&mut surface, &mut frame);
    assert_eq!(*observed_title.borrow(), "Room A");

    surface.run_in_runtime(|| {
        active_room_sig
            .borrow()
            .expect("sig")
            .set(room_b.clone());
    });
    pump_surface(&mut surface, &mut frame);
    assert_eq!(*observed_title.borrow(), "Room B");

    // Mutating detached room_a must not overwrite observed_title.
    let _ = room_a.set_lww(TITLE_KEY, &"Stale A".to_owned());
    pump_surface(&mut surface, &mut frame);
    assert_eq!(*observed_title.borrow(), "Room B");
}
