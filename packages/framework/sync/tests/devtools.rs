#![cfg(feature = "devtools")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::Viewport;
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::NodeStore;
use nativeview_sync::{
    ManualSyncClock, PRESENCE_FLAG_HAS_CURSOR, PRESENCE_FLAG_HAS_META, PeerId, PresenceEntryHeader,
    PresenceEntryRef, RoomHandle, RoomId, RoomStatus, SYNC_DEVTOOLS_PLUGIN_ID, StateKey, SyncBody,
    SyncClient, SyncCounterKey, SyncDevToolsLog, SyncFrame, SyncKey, SyncListKey, SyncRejectReason,
    sync_devtools_plugin, sync_devtools_plugin_with_log,
};
use nativeview_tables::tables::DebugId;
use nativeview_test_support::text::live_texts;
use nativeview_view::ReactiveSurface;
use nativeview_view::devtools::PluginSurfaceView;

struct MirroredPluginHarness {
    inspected: NodeStore,
    host: ReactiveSurface,
    frame_sig: LocalSignal<Option<PluginSurfaceFrame>>,
    pending_ev: Rc<RefCell<Option<PluginUiEvent>>>,
    frame_no: u64,
}

impl MirroredPluginHarness {
    fn mount(plugin: &mut dyn DevToolsPlugin) -> Self {
        let inspected = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &inspected,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };
        let frame0 = plugin.mount_ui(&pctx).expect("mount_ui must emit Frame 0");
        assert!(frame0.reset);
        assert!(!frame0.nv02_bytes.is_empty());

        let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
        let ev_sink = Rc::clone(&pending_ev);
        let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
            Rc::new(Cell::new(None));
        let frame_slot_init = Rc::clone(&frame_slot);

        let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
            let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
            frame_slot_init.set(Some(sig));
            PluginSurfaceView::new("sync-plugin-host", sig, move |ev| {
                *ev_sink.borrow_mut() = Some(ev);
            })
        });
        host.reconcile(FrameId(1));

        Self {
            inspected,
            host,
            frame_sig: frame_slot.get().expect("frame signal initialized"),
            pending_ev,
            frame_no: 1,
        }
    }

    fn pctx(&self) -> PluginInspectContext<'_> {
        PluginInspectContext {
            store: &self.inspected,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        }
    }

    fn has_text_containing(&self, needle: &str) -> bool {
        live_texts(self.host.store())
            .iter()
            .any(|t| t.contains(needle))
    }

    fn click_test_id(&mut self, plugin: &mut dyn DevToolsPlugin, test_id: &str) {
        let local_id = self
            .host
            .store()
            .live_nodes()
            .find(|&id| {
                self.host
                    .store()
                    .try_row::<DebugId>(id)
                    .is_some_and(|d| d.test_id() == test_id)
            })
            .expect("mirrored test_id must exist");

        let mut batch = EventBatchBuf::new();
        batch.push_press(
            SurfaceId::from_raw_or_null(1),
            local_id,
            TimestampUs(self.frame_no * 16_666),
            4.0,
            4.0,
        );
        self.host.dispatch_events(batch.as_validated());

        let forwarded = self
            .pending_ev
            .borrow_mut()
            .take()
            .expect("click must emit PluginUiEvent");
        let delta = plugin
            .dispatch_ui_event(&forwarded, &self.pctx())
            .expect("dispatch_ui_event must emit NV02 delta");
        assert!(!delta.reset);
        self.apply_frame(delta);
    }

    fn poll(&mut self, plugin: &mut dyn DevToolsPlugin) {
        let frame = plugin
            .poll_ui(&self.pctx())
            .expect("poll_ui must return frame");
        self.apply_frame(frame);
    }

    fn apply_frame(&mut self, frame: PluginSurfaceFrame) {
        self.frame_no += 1;
        let sig = self.frame_sig;
        self.host.run_in_runtime(|| {
            sig.set(Some(frame));
        });
        self.host.reconcile(FrameId(self.frame_no));
    }
}

fn seed_remote_peer(room: &RoomHandle, peer_id: PeerId, x: f32, y: f32, meta: &[u8]) {
    room.with_presence_mut(|table| {
        let header = PresenceEntryHeader {
            peer_id,
            seq: 1,
            cursor_x_bits: x.to_bits(),
            cursor_y_bits: y.to_bits(),
            flags: PRESENCE_FLAG_HAS_CURSOR | PRESENCE_FLAG_HAS_META,
            meta_len: meta.len() as u16,
        };
        table
            .ingest_update(None, PresenceEntryRef { header, meta }, 1_000)
            .expect("ingest remote peer");
    });
}

#[test]
fn sync_plugin_headless_snapshot_and_actions_inspect_all_crdt_kinds_peers_and_log() {
    const TITLE: SyncKey<String> = SyncKey::of("doc.title");
    const TASKS: SyncListKey<String> = SyncListKey::of("doc.tasks");
    const LIKES: SyncCounterKey = SyncCounterKey::of("doc.likes");
    const VIEWS: StateKey = StateKey::of("doc.views");

    let room_id = RoomId::of("design-board");
    let clock = Arc::new(ManualSyncClock::new(1_000));
    let handle = RoomHandle::from_client_with_clock(
        SyncClient::with_peer_id(room_id, PeerId::new(7)),
        clock,
    );

    handle.set_lww(TITLE, &"Roadmap v2".to_owned()).unwrap();
    handle.rga_push(TASKS, &"Ship 4E".to_owned()).unwrap();
    handle.rga_push(TASKS, &"Audit".to_owned()).unwrap();
    handle.with_client_mut(|c| {
        c.pn_increment(LIKES.state_key(), 5).unwrap();
        c.pn_decrement(LIKES.state_key(), 2).unwrap();
        c.gcounter_increment(VIEWS, 42).unwrap();
        c.orset_add_string(1, "urgent".to_owned()).unwrap();
    });
    seed_remote_peer(&handle, PeerId::new(9), 120.5, 64.0, b"Alice");

    let log = SyncDevToolsLog::default();
    log.register_key_name(TITLE.state_key(), "doc.title");
    log.register_key_name(TASKS.state_key(), "doc.tasks");
    log.record_op("set doc.title", "Roadmap v2");
    log.record_conflict("optimistic rollback", "stale epoch");

    let mut plugin = sync_devtools_plugin_with_log(handle.clone(), log.clone());
    let meta = plugin.meta();
    assert_eq!(meta.id, SYNC_DEVTOOLS_PLUGIN_ID);
    assert_eq!(meta.title, "Sync & CRDT");
    assert_eq!(meta.category, "state");
    assert!(meta.has_ui);
    let action_names: Vec<&str> = meta.actions.iter().map(|a| a.name.as_str()).collect();
    for required in [
        "get_state",
        "list_entries",
        "list_peers",
        "clear_log",
        "flush",
    ] {
        assert!(
            action_names.contains(&required),
            "missing action `{required}`"
        );
    }

    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    };

    let state = plugin.invoke("get_state", &[], &pctx).unwrap();
    assert_eq!(
        state.get("local_peer_id").and_then(PluginValue::as_i64),
        Some(7)
    );
    assert_eq!(
        state.get("status").and_then(PluginValue::as_str),
        Some("Offline")
    );
    assert_eq!(
        state.get("slot_count").and_then(PluginValue::as_i64),
        Some(5)
    );
    assert_eq!(
        state.get("active_peers").and_then(PluginValue::as_i64),
        Some(1)
    );
    assert_eq!(
        state.get("log_count").and_then(PluginValue::as_i64),
        Some(2)
    );

    let all_entries = plugin.invoke("list_entries", &[], &pctx).unwrap();
    assert_eq!(
        all_entries.get("count").and_then(PluginValue::as_i64),
        Some(5)
    );

    let lww_entries = plugin
        .invoke(
            "list_entries",
            &[("kind".into(), PluginValue::str("lww"))],
            &pctx,
        )
        .unwrap();
    assert_eq!(
        lww_entries.get("count").and_then(PluginValue::as_i64),
        Some(1)
    );
    let lww_list = match lww_entries.get("entries") {
        Some(PluginValue::List(list)) => list,
        _ => unreachable!("entries list expected"),
    };
    assert!(
        lww_list[0]
            .get("label")
            .and_then(PluginValue::as_str)
            .unwrap()
            .starts_with("doc.title")
    );
    assert_eq!(
        lww_list[0].get("value").and_then(PluginValue::as_str),
        Some("\"Roadmap v2\"")
    );

    let peers = plugin.invoke("list_peers", &[], &pctx).unwrap();
    assert_eq!(peers.get("count").and_then(PluginValue::as_i64), Some(1));
    let peer_list = match peers.get("peers") {
        Some(PluginValue::List(list)) => list,
        _ => unreachable!("peers list expected"),
    };
    assert_eq!(
        peer_list[0].get("peer_id").and_then(PluginValue::as_i64),
        Some(9)
    );
    assert_eq!(
        peer_list[0]
            .get("meta_preview")
            .and_then(PluginValue::as_str),
        Some("Alice")
    );

    let snap = plugin.snapshot(&pctx);
    assert!(snap.get("state").is_some());
    assert!(snap.get("entries").is_some());
    assert!(snap.get("peers").is_some());

    // clear_log empties both custom log entries and client rejections.
    let cleared = plugin.invoke("clear_log", &[], &pctx).unwrap();
    assert_eq!(
        cleared
            .get("cleared_log_entries")
            .and_then(PluginValue::as_i64),
        Some(2)
    );
    assert!(log.entries().is_empty());
}

#[test]
fn sync_plugin_ui_roundtrip_filter_flush_and_clear_log_on_connected_client() {
    const TITLE: SyncKey<String> = SyncKey::of("doc.title");
    const SCORE: SyncCounterKey = SyncCounterKey::of("doc.score");

    let room_id = RoomId::of("collab-room");
    let client = Arc::new(Mutex::new(SyncClient::with_peer_id(
        room_id,
        PeerId::new(11),
    )));
    {
        let mut c = client.lock().unwrap();
        c.connect();
        let _ = c.pop_sync_outbound(); // consume JoinRoom
        c.handle_sync_frame(
            SyncFrame::new(
                room_id,
                SyncBody::JoinAck {
                    role: nativeview_sync::PeerRole::CrdtPeer,
                    authority_mode: nativeview_sync::AuthorityMode::ServerValidated,
                    presence_hz: 30,
                    max_presence_bytes: 256,
                    room_epoch: 3,
                    seen: 0,
                    acked: 0,
                    behind: Vec::new(),
                    takes_over: false,
                },
            ),
            1_000,
        )
        .unwrap();
        assert_eq!(c.status(), RoomStatus::Connected);

        let op_title = c
            .set_lww(TITLE.state_key(), &"Spec".to_owned(), 1_010)
            .unwrap();
        c.pn_increment(SCORE.state_key(), 10).unwrap();

        // Simulate a server SyncReject so conflicts appear in the plugin log. A refusal of something
        // that was never sent would be ignored.
        let _ = c.pop_sync_outbound();
        c.handle_sync_frame(
            SyncFrame::new(
                room_id,
                SyncBody::SyncReject {
                    rejected: nativeview_sync::text::IdSpan::new(op_title, 1),
                    reason: SyncRejectReason::ConflictRejected,
                    detail: "locked field".to_owned(),
                },
            ),
            1_020,
        )
        .unwrap();
    }

    let log = SyncDevToolsLog::default();
    log.register_key_name(SCORE.state_key(), "doc.score");
    log.record_op("local increment", "+10");

    let mut plugin = sync_devtools_plugin_with_log(Arc::clone(&client), log.clone());
    let mut harness = MirroredPluginHarness::mount(&mut plugin);

    assert!(harness.has_text_containing("Connected"));
    assert!(harness.has_text_containing("ServerValidated"));
    assert!(harness.has_text_containing("peer:11"));
    assert!(harness.has_text_containing("doc.score"));
    assert!(harness.has_text_containing("locked field"));
    assert!(harness.has_text_containing("local increment"));

    // Filter CRDT entries to PN-Counter only via chip click.
    harness.click_test_id(&mut plugin, "nv-dt-sync-kind-pn");
    assert!(harness.has_text_containing("CRDT Document (1)"));
    assert!(harness.has_text_containing("doc.score"));

    // Click Flush / Resync -> flushes pending deltas & queues SyncDigest into SyncClient outbox!
    harness.click_test_id(&mut plugin, "nv-dt-sync-flush");
    assert!(harness.has_text_containing("Flushed local deltas & queued digest"));
    assert!(client.lock().unwrap().pop_sync_outbound().is_some());

    // Click Clear Log -> clears both SyncDevToolsLog and SyncClient::rejections()!
    harness.click_test_id(&mut plugin, "nv-dt-sync-clear-log");
    assert!(log.entries().is_empty());
    assert!(client.lock().unwrap().rejections().is_empty());
    assert!(harness.has_text_containing("No recorded sync operations or conflicts."));

    // Mutate externally & poll_ui -> updated counter value renders cleanly.
    client
        .lock()
        .unwrap()
        .pn_increment(SCORE.state_key(), 5)
        .unwrap();
    harness.poll(&mut plugin);
    assert!(harness.has_text_containing("15 (1 peers)"));
}

#[test]
fn sync_plugin_default_constructor_accepts_room_handle() {
    let handle = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        RoomId::of("quick"),
        PeerId::new(1),
    ));
    let mut plugin = sync_devtools_plugin(handle);
    let inspected = NodeStore::new();
    let pctx = PluginInspectContext {
        store: &inspected,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: false,
    };
    let state = plugin.invoke("get_state", &[], &pctx).unwrap();
    assert_eq!(
        state.get("local_peer_id").and_then(PluginValue::as_i64),
        Some(1)
    );
}
