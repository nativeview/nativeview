#![cfg(not(target_arch = "wasm32"))]
//! End-to-end `VirtualDom` & `DioxusSurface` integration tests for `nve-sync-dioxus`:
//! 1. Two mounted `VirtualDom` peers linked via `MemorySyncHub` exercising optimistic local
//!    updates, `is_pending_ack` transitions, and remote CRDT convergence (LWW + RGA + PN-Counter).
//! 2. `AuthorityMode::ServerValidated` rejection + automatic UI rollback & `last_rejected()`.
//! 3. 30 Hz remote cursor signal isolation: 0 re-renders of `use_presence` / `.online_count()` /
//!    `.peers_meta()` components while waking leaf `<RemoteCursorsOverlay>`.
//! 4. Key-switch and unmount dense signal recycling (0 leaked slot signals).
//! 5. In-process `RoomHandle::from_doc` parity (Slice 3 server `UiHostSession` mounting path).
//! 6. `<LiveSlot>` and `<LiveInputSlot>` `StreamBoundary` (`Output` / `Input`) emission.

use core::cell::{Cell, RefCell};
use core::task::Waker;
use std::rc::Rc;

use dioxus_core::{consume_context, use_hook, Element, NoOpMutations, VirtualDom};
use dioxus_core_macro::component;
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nve_abi::{FrameId, NodeId, SurfaceId};
use nve_backend_web::WebBackend;
use nve_dioxus::prelude::*;
use nve_dioxus::DioxusSurface;
use nve_store::NodeStore;
use nve_sync::{
    impl_sync_value_cbor, AuthorityMode, CrdtRecord, CrdtValue, MemorySyncHub, OpId, PeerId,
    PeerPrincipal, PresenceTable, RoomConfig, RoomId, RoomPolicy, RoomStatus, SessionId,
    SyncClient, SyncCounterKey, SyncDoc, SyncKey, SyncListKey, SyncRejectReason,
    PRESENCE_SINGLE_UPDATE_BUF_LEN,
};
use nve_sync_dioxus::prelude::*;
use nve_tables::tables::{DebugId, StreamBoundary};

#[derive(Debug, Clone, Default, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct PeerProfile {
    #[n(0)]
    name: String,
    #[n(1)]
    color: String,
}

impl_sync_value_cbor!(PeerProfile);

const ROOM_ID: RoomId = RoomId::of("test.dioxus.multiplayer");
const TITLE_KEY: SyncKey<String> = SyncKey::of("doc.title");
const TASKS_KEY: SyncListKey<String> = SyncListKey::of("doc.tasks");
const VOTES_KEY: SyncCounterKey = SyncCounterKey::of("doc.votes");

/// Helper moving state/presence frames between a `RoomHandle` and its `MemorySyncHub` slot.
fn sync_room_to_hub<P: RoomPolicy>(
    hub: &mut MemorySyncHub<P>,
    sid: SessionId,
    room: &RoomHandle,
    now_ms: u64,
) {
    // Push outbound sync frames from `room`'s SyncClient into `hub`'s room directly via swap-in.
    while let Some(frame) = room.pop_sync_outbound() {
        let bytes = frame.encode_bytes().expect("encode outbound");
        let decoded = nve_sync::SyncFrame::decode(&bytes, hub.room().config().max_delta_bytes)
            .expect("decode outbound");
        let _ = hub.room_mut().handle_sync_frame(sid, decoded, now_ms);
    }
    let mut pbuf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    if let Ok(Some(n)) = room.poll_presence_into(now_ms, &mut pbuf) {
        let _ = hub
            .room_mut()
            .handle_presence_bytes(sid, &pbuf[..n], now_ms);
    }
}

fn deliver_hub_to_rooms<P: RoomPolicy>(
    hub: &mut MemorySyncHub<P>,
    peers: &[(SessionId, &RoomHandle)],
    now_ms: u64,
) {
    let mut scratch = nve_sync::PresenceTickScratch::with_capacity(16);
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
                nve_sync::OutboundChannel::ReliableSync => {
                    let frame = nve_sync::SyncFrame::decode(&pkt.payload, max_delta)
                        .expect("decode reliable sync");
                    room.ingest_sync_frame(frame, now_ms)
                        .expect("ingest sync frame");
                }
                nve_sync::OutboundChannel::ReliablePresence
                | nve_sync::OutboundChannel::PresenceDatagram => {
                    let _ = room
                        .ingest_presence_bytes(&pkt.payload, now_ms)
                        .expect("ingest presence");
                }
            }
        }
    }
}

fn pump_vdom(vdom: &mut VirtualDom) {
    let noop = Waker::noop();
    let mut cx = core::task::Context::from_waker(noop);
    for _ in 0..8 {
        let ready = {
            let fut = core::pin::pin!(vdom.wait_for_work());
            matches!(core::future::Future::poll(fut, &mut cx), core::task::Poll::Ready(()))
        };
        vdom.render_immediate(&mut NoOpMutations);
        if !ready {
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
        if principal.role == nve_sync::PeerRole::ReadOnly {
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

#[component]
fn CollabEditor() -> Element {
    let obs = consume_context::<PeerObserved>();
    let status = use_room_status();
    let title = use_synced_state(TITLE_KEY, || "Untitled".to_owned());
    let tasks = use_synced_list(TASKS_KEY);
    let votes = use_synced_counter(VOTES_KEY);

    *obs.status.borrow_mut() = status;
    *obs.title.borrow_mut() = (*title.get()).clone();
    obs.pending_ack.set(title.is_pending_ack());
    obs.last_rejected.set(title.last_rejected());
    *obs.tasks.borrow_mut() = tasks
        .items()
        .iter()
        .map(|it| (it.id, it.value.clone()))
        .collect();
    obs.votes.set(votes.value());

    use_hook(|| {
        *obs.state_handle.borrow_mut() = Some(title);
        *obs.list_handle.borrow_mut() = Some(tasks);
        *obs.counter_handle.borrow_mut() = Some(votes);
    });

    rsx! {
        text { "collab" }
    }
}

#[component]
fn CollabRoot() -> Element {
    let room = consume_context::<RoomHandle>();
    rsx! {
        RoomProvider {
            room: room,
            CollabEditor {}
        }
    }
}

#[test]
fn two_mounted_vdom_peers_converge_and_rollback_server_validated_rejects() {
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

    let mut vdom1 = VirtualDom::new(CollabRoot);
    vdom1.insert_any_root_context(Box::new(r1.clone()));
    vdom1.insert_any_root_context(Box::new(obs1.clone()));
    vdom1.rebuild_in_place();

    let mut vdom2 = VirtualDom::new(CollabRoot);
    vdom2.insert_any_root_context(Box::new(r2.clone()));
    vdom2.insert_any_root_context(Box::new(obs2.clone()));
    vdom2.rebuild_in_place();

    // Before handshake both render fallback defaults & Connecting status.
    assert_eq!(*obs1.status.borrow(), RoomStatus::Connecting);
    assert_eq!(*obs1.title.borrow(), "Untitled");
    assert_eq!(*obs2.title.borrow(), "Untitled");

    // Complete handshake across hub.
    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_vdom(&mut vdom1);
    pump_vdom(&mut vdom2);
    assert_eq!(*obs1.status.borrow(), RoomStatus::Connected);
    assert_eq!(*obs2.status.borrow(), RoomStatus::Connected);

    // 1. Optimistic local mutations on peer 1 (LWW + RGA list + PN-Counter).
    clock.advance(10);
    let item_a = vdom1.in_runtime(|| {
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
    pump_vdom(&mut vdom1);
    assert_eq!(*obs1.title.borrow(), "Roadmap v1");
    assert!(obs1.pending_ack.get(), "optimistic local write must report pending ack before SyncAck");
    assert_eq!(obs1.votes.get(), 7);
    let p1_labels: Vec<String> = obs1.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    assert_eq!(p1_labels, vec!["Design", "Review", "Build"]);

    // Deliver over MemorySyncHub -> peer 1 ack clears `is_pending_ack`, peer 2 converges!
    clock.advance(15);
    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_vdom(&mut vdom1);
    pump_vdom(&mut vdom2);

    assert!(!obs1.pending_ack.get(), "SyncAck must wake UI and clear is_pending_ack");
    assert_eq!(*obs2.title.borrow(), "Roadmap v1");
    assert_eq!(obs2.votes.get(), 7);
    let p2_labels: Vec<String> = obs2.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    assert_eq!(p2_labels, vec!["Design", "Review", "Build"]);

    // Peer 2 removes item_a and increments counter; peer 1 sees removal & counter sum.
    clock.advance(20);
    vdom2.in_runtime(|| {
        let list = obs2.list_handle.borrow().expect("list2");
        let cnt = obs2.counter_handle.borrow().expect("cnt2");
        list.remove(item_a);
        let _ = list.insert_after(None, "Kickoff".to_owned());
        cnt.increment(5);
    });
    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_vdom(&mut vdom1);
    pump_vdom(&mut vdom2);

    let p1_after: Vec<String> = obs1.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    let p2_after: Vec<String> = obs2.tasks.borrow().iter().map(|(_, s)| s.clone()).collect();
    assert_eq!(p1_after, vec!["Kickoff", "Review", "Build"]);
    assert_eq!(p1_after, p2_after);
    assert_eq!(obs1.votes.get(), 12);
    assert_eq!(obs2.votes.get(), 12);

    // 2. AuthorityMode::ServerValidated rejection + automatic UI rollback!
    clock.advance(25);
    vdom1.in_runtime(|| {
        obs1.state_handle.borrow().expect("state").set("BANNED".to_owned());
    });
    pump_vdom(&mut vdom1);
    assert_eq!(*obs1.title.borrow(), "BANNED", "optimistic write applies immediately");
    assert!(obs1.pending_ack.get());

    clock.advance(10);
    deliver_hub_to_rooms(&mut hub, &[(s1, &r1), (s2, &r2)], clock.now_ms());
    pump_vdom(&mut vdom1);
    pump_vdom(&mut vdom2);

    assert_eq!(
        *obs1.title.borrow(),
        "Roadmap v1",
        "rejected ServerValidated op must roll back peer 1 UI to confirmed value"
    );
    assert_eq!(
        obs1.last_rejected.get(),
        Some(SyncRejectReason::Unauthorized),
        "last_rejected() must surface server SyncRejectReason"
    );
    assert!(!obs1.pending_ack.get());
    assert_eq!(*obs2.title.borrow(), "Roadmap v1");
}

#[derive(Clone, Default)]
struct IsolationCounters {
    owner_renders: Rc<Cell<usize>>,
    meta_renders: Rc<Cell<usize>>,
    cursor_renders: Rc<Cell<usize>>,
    last_online_count: Rc<Cell<usize>>,
    last_peer_names: Rc<RefCell<Vec<String>>>,
    last_cursors: Rc<RefCell<Vec<(PeerId, f32, f32)>>>,
    presence_handle: Rc<RefCell<Option<UsePresence<PeerProfile>>>>,
}

#[component]
fn PresenceOwner() -> Element {
    let c = consume_context::<IsolationCounters>();
    c.owner_renders.set(c.owner_renders.get() + 1);
    // Calling `use_presence` MUST NOT subscribe `PresenceOwner` to cursor or meta signals!
    let p = use_presence(|| PeerProfile {
        name: "Alice".to_owned(),
        color: "blue".to_owned(),
    });
    use_hook(|| {
        *c.presence_handle.borrow_mut() = Some(p);
    });
    rsx! {
        view {
            OnlineMetaBadge {}
            RemoteCursorsOverlay {}
        }
    }
}

#[component]
fn OnlineMetaBadge() -> Element {
    let c = consume_context::<IsolationCounters>();
    c.meta_renders.set(c.meta_renders.get() + 1);
    let p = use_presence_reader::<PeerProfile>();
    c.last_online_count.set(p.online_count());
    let names: Vec<String> = p
        .peers_meta()
        .iter()
        .filter_map(|pm| pm.meta.as_ref().map(|m| m.name.clone()))
        .collect();
    *c.last_peer_names.borrow_mut() = names;
    rsx! { text { "meta" } }
}

#[component]
fn RemoteCursorsOverlay() -> Element {
    let c = consume_context::<IsolationCounters>();
    c.cursor_renders.set(c.cursor_renders.get() + 1);
    let p = use_presence_reader::<PeerProfile>();
    let cursors: Vec<(PeerId, f32, f32)> = p
        .others()
        .iter()
        .filter_map(|peer| peer.cursor.map(|(x, y)| (peer.peer_id, x, y)))
        .collect();
    *c.last_cursors.borrow_mut() = cursors;
    rsx! { text { "cursors" } }
}

#[component]
fn IsolationRoot() -> Element {
    let room = consume_context::<RoomHandle>();
    rsx! {
        RoomProvider {
            room: room,
            PresenceOwner {}
        }
    }
}

#[test]
fn cursor_30hz_updates_trigger_zero_rerenders_of_owner_and_meta_components() {
    let room_id = RoomId::of("test.dioxus.cursor_isolation");
    let room = RoomHandle::local_client(room_id, PeerId::new(1));
    let counters = IsolationCounters::default();

    let mut vdom = VirtualDom::new(IsolationRoot);
    vdom.insert_any_root_context(Box::new(room.clone()));
    vdom.insert_any_root_context(Box::new(counters.clone()));
    vdom.rebuild_in_place();
    pump_vdom(&mut vdom);

    assert_eq!(counters.last_online_count.get(), 1);
    assert_eq!(*counters.last_peer_names.borrow(), vec!["Alice"]);

    // Peer 2 joins with metadata "Bob".
    let bob = PeerProfile {
        name: "Bob".to_owned(),
        color: "green".to_owned(),
    };
    let bob_bytes = match nve_sync::SyncValue::to_crdt_value(&bob).expect("encode bob") {
        CrdtValue::Bytes(b) => b,
        _ => unreachable!(),
    };
    let mut buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let join_entry = nve_sync::PresenceEntryRef::new(
        PeerId::new(2),
        1,
        Some((10.0, 20.0)),
        false,
        &bob_bytes,
    )
    .expect("bob join");
    let len = nve_sync::encode_single_presence_into(
        room_id,
        nve_sync::PresenceOp::Update,
        1_000,
        join_entry,
        &mut buf,
    )
    .expect("encode join");
    let _ = room.ingest_presence_bytes(&buf[..len], 1_000).expect("ingest join");
    pump_vdom(&mut vdom);

    assert_eq!(counters.last_online_count.get(), 2);
    assert_eq!(*counters.last_peer_names.borrow(), vec!["Alice", "Bob"]);
    assert_eq!(*counters.last_cursors.borrow(), vec![(PeerId::new(2), 10.0, 20.0)]);

    // Snapshot render counts BEFORE 60 consecutive 30 Hz remote cursor moves!
    let owner_before = counters.owner_renders.get();
    let meta_before = counters.meta_renders.get();
    let cursor_before = counters.cursor_renders.get();

    for seq in 2..=61u32 {
        let now = 1_000 + u64::from(seq) * 33;
        let x = seq as f32 * 5.0;
        let y = seq as f32 * 2.5;
        let entry = nve_sync::PresenceEntryRef::new(
            PeerId::new(2),
            seq,
            Some((x, y)),
            false,
            &bob_bytes,
        )
        .expect("cursor entry");
        let n = nve_sync::encode_single_presence_into(
            room_id,
            nve_sync::PresenceOp::Update,
            now as u32,
            entry,
            &mut buf,
        )
        .expect("encode move");
        let _ = room.ingest_presence_bytes(&buf[..n], now).expect("ingest move");
        pump_vdom(&mut vdom);
    }

    assert_eq!(
        counters.owner_renders.get(),
        owner_before,
        "use_presence() caller MUST incur 0 re-renders on 30 Hz cursor moves"
    );
    assert_eq!(
        counters.meta_renders.get(),
        meta_before,
        ".online_count() / .peers_meta() component MUST incur 0 re-renders on 30 Hz cursor moves"
    );
    assert_eq!(
        counters.cursor_renders.get(),
        cursor_before + 60,
        "leaf RemoteCursorsOverlay MUST render every 30 Hz cursor frame"
    );
    assert_eq!(
        *counters.last_cursors.borrow(),
        vec![(PeerId::new(2), 61.0 * 5.0, 61.0 * 2.5)]
    );

    // Local cursor moves also trigger 0 re-renders of owner and meta!
    vdom.in_runtime(|| {
        let p = counters.presence_handle.borrow().expect("presence");
        p.set_cursor(100.0, 200.0);
    });
    pump_vdom(&mut vdom);
    assert_eq!(counters.owner_renders.get(), owner_before);
    assert_eq!(counters.meta_renders.get(), meta_before);

    // Changing metadata DOES wake OnlineMetaBadge (still 0 re-renders for PresenceOwner!).
    vdom.in_runtime(|| {
        let p = counters.presence_handle.borrow().expect("presence");
        p.update_meta(|m| m.name = "Alice (Editing)".to_owned());
    });
    pump_vdom(&mut vdom);
    assert_eq!(counters.owner_renders.get(), owner_before);
    assert_eq!(counters.meta_renders.get(), meta_before + 1);
    assert_eq!(
        *counters.last_peer_names.borrow(),
        vec!["Alice (Editing)", "Bob"]
    );
}

#[test]
fn key_switch_and_unmount_recycle_slot_signals_without_leaks() {
    let room = RoomHandle::local_client(RoomId::of("test.dioxus.recycle"), PeerId::new(1));
    type CtrlSignals = Rc<RefCell<Option<(Signal<bool>, Signal<u64>)>>>;
    let bridge_box: Rc<RefCell<Option<DioxusSyncBridge>>> = Rc::new(RefCell::new(None));
    let ctrl_box: CtrlSignals = Rc::new(RefCell::new(None));

    #[component]
    fn Child(idx: u64) -> Element {
        let key = SyncKey::<u64>::from_state_key(nve_sync::StateKey::from_raw(500 + idx));
        let st = use_synced_state(key, move || idx * 10);
        let _ = st.get();
        rsx! { text { "child" } }
    }

    #[component]
    fn Host() -> Element {
        let show = use_signal(|| true);
        let idx = use_signal(|| 1u64);
        let bridge = consume_context::<DioxusSyncBridge>();
        let b_box = consume_context::<Rc<RefCell<Option<DioxusSyncBridge>>>>();
        let c_box = consume_context::<CtrlSignals>();
        use_hook(|| {
            *b_box.borrow_mut() = Some(bridge.clone());
            *c_box.borrow_mut() = Some((show, idx));
        });
        rsx! {
            if *show.read() {
                Child { idx: *idx.read() }
            }
        }
    }

    #[component]
    fn Root() -> Element {
        let room = consume_context::<RoomHandle>();
        rsx! {
            RoomProvider {
                room: room,
                Host {}
            }
        }
    }

    let mut vdom = VirtualDom::new(Root);
    vdom.insert_any_root_context(Box::new(room.clone()));
    vdom.insert_any_root_context(Box::new(Rc::clone(&bridge_box)));
    vdom.insert_any_root_context(Box::new(Rc::clone(&ctrl_box)));
    vdom.rebuild_in_place();

    let bridge = bridge_box.borrow().clone().expect("bridge");
    let (mut show_sig, mut idx_sig) = ctrl_box.borrow().expect("ctrl");
    assert_eq!(bridge.live_signal_count(), 1);

    // Switch across 25 keys -> live signal count stays pinned at 1!
    for next in 2..=26u64 {
        vdom.in_runtime(|| idx_sig.set(next));
        pump_vdom(&mut vdom);
        assert_eq!(bridge.live_signal_count(), 1, "key switch {next} must recycle prior signal");
    }

    // Unmount Child -> 0 live signals and 0 subscriber_count across all slots!
    vdom.in_runtime(|| show_sig.set(false));
    pump_vdom(&mut vdom);
    assert_eq!(bridge.live_signal_count(), 0);
    room.with_doc(|doc| {
        for meta in doc.meta_slice() {
            assert_eq!(meta.subscriber_count, 0, "unmounted slot must have 0 subscribers");
        }
    });
}

#[test]
fn in_process_doc_room_handle_and_live_slots_emit_stream_boundary_roles() {
    let room_id = RoomId::of("test.dioxus.in_process_sdui");
    let mut doc = SyncDoc::new(PeerId::new(999));
    let _ = doc.set_lww(TITLE_KEY.state_key(), &"Server SSR Title".to_owned(), 1_000);
    let room = RoomHandle::from_doc(room_id, doc, PresenceTable::new(16, 15_000));

    #[component]
    fn SduiScreen() -> Element {
        let title = use_synced_state(TITLE_KEY, || "Fallback".to_owned());
        let status = use_room_status();
        let label = format!("{:?}:{}", status, title.get());
        rsx! {
            view {
                LiveSlot {
                    id: "feed".to_owned(),
                    test_id: "live-feed".to_owned(),
                    text { "{label}" }
                }
                LiveInputSlot {
                    id: "composer".to_owned(),
                    test_id: "live-composer".to_owned(),
                    text { "draft" }
                }
            }
        }
    }

    #[component]
    fn SduiRoot() -> Element {
        let room = consume_context::<RoomHandle>();
        rsx! {
            RoomProvider {
                room: room,
                SduiScreen {}
            }
        }
    }

    let mut web = WebBackend::new();
    nve_web_html_web::register_web_html_systems(web.table_registry_mut());
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, SduiRoot).with_context(room.clone());
    surface.commit_to(FrameId(1), &mut web).expect("initial commit");

    let html = web.render_html(surface.store());
    assert!(html.contains("Connected:Server SSR Title"), "{html}");
    assert!(html.contains("data-nve-stream-slot=\"feed\""), "{html}");
    assert!(html.contains("data-nve-slot-role=\"output\""), "{html}");
    assert!(html.contains("data-nve-stream-slot=\"composer\""), "{html}");
    assert!(html.contains("data-nve-slot-role=\"input\""), "{html}");

    let find = |store: &NodeStore, tid: &str| -> NodeId {
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            if id != NodeId::ROOT
                && store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == tid)
            {
                return id;
            }
            stack.extend_from_slice(store.children(id));
        }
        panic!("missing test_id {tid}");
    };

    let feed_node = find(surface.store(), "live-feed");
    let feed_b = surface
        .store()
        .try_row::<StreamBoundary>(feed_node)
        .expect("feed StreamBoundary");
    assert_eq!(feed_b.stream_slot(), "feed");
    assert_eq!(feed_b.slot_role(), Some(StreamSlotRole::Output));

    let comp_node = find(surface.store(), "live-composer");
    let comp_b = surface
        .store()
        .try_row::<StreamBoundary>(comp_node)
        .expect("composer StreamBoundary");
    assert_eq!(comp_b.stream_slot(), "composer");
    assert_eq!(comp_b.slot_role(), Some(StreamSlotRole::Input));

    // Mutating in-process `RoomHandle` produces outbound host records for server fan-out.
    let _ = room.set_lww(TITLE_KEY, &"Updated Live".to_owned()).expect("in-process write");
    let mut host_records = Vec::new();
    assert_eq!(room.take_host_records(&mut host_records), 1);
    let noop = Waker::noop();
    while surface.poll_work(noop) {
        surface.commit_to(FrameId(2), &mut web).expect("updated commit");
    }
    assert!(web.render_html(surface.store()).contains("Connected:Updated Live"));
}
