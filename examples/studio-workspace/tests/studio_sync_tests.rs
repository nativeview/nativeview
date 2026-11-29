//! Deep portable integration & render-scope tests for Aether Studio's `nve-sync` + `nve-sync-dioxus`
//! multiplayer migration:
//! 1. 30 Hz remote cursor moves re-render ONLY `RemoteCursorsOverlay` (0 re-renders on
//!    `StudioShell`, `WorkspaceHeader`, `OnlineRoster`, `LiveCollabBar`, `SyncCard`).
//! 2. Interactive `LiveCollabBar` (`use_synced_state`, `use_synced_list`, `use_synced_counter`,
//!    `<LiveSlot>`, `<LiveInputSlot>`) + offline-edit/partition/heal `SyncDigest` convergence
//!    across two live `StudioWorkspaceApp` surfaces + instant reliable `PeerLeft` eviction.

mod common;

use nve_tables::semantics_query::SemanticTree;
use std::collections::BTreeMap;

use nve_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nve_backend_headless::HeadlessBackend;
use nve_dioxus::DioxusSurface;
use nve_dioxus::render_probe::RenderProbe;
use nve_engine::{StoreBackend, Viewport};
use nve_store::NodeStore;
use nve_studio_workspace::{
    SHARED_NOTES_KEY, STUDIO_ROOM_ID, StudioPeerMeta, WORKSPACE_TITLE_KEY, clear_pending_room,
    create_surface, set_pending_room,
};
use nve_sync::{
    AllowAllPolicy, OutboundChannel, OutboundPacket, PeerId, PresenceTickScratch, Room, RoomConfig,
    RoomStatus, SessionId, SyncClient, SyncFrame,
};
use nve_sync_dioxus::{ManualSyncClock, RoomHandle, Shared, SyncClock};
use nve_tables::tables::{Interaction, PointerEvents, StreamBoundary, StreamSlotRole, TextContent, Transform};

use common::{register_studio_tables};

fn collect_all_text(store: &NodeStore) -> String {
    let mut out = String::new();
    for id in store.live_nodes() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            out.push_str(t.text());
            out.push('|');
        }
    }
    out
}

fn mount_studio_with_room(
    room: RoomHandle,
    meta: StudioPeerMeta,
) -> (DioxusSurface, HeadlessBackend) {
    register_studio_tables();
    set_pending_room(room, meta, "Test Hub");
    let mut surface = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 800.0,
            scale_factor: 1.0,
        },
    );
    surface.reconcile(FrameId(1));
    clear_pending_room();
    headless
        .commit(surface.store(), surface.last_changes())
        .expect("initial commit");
    (surface, headless)
}

fn pump_surface(surface: &mut DioxusSurface, headless: &mut HeadlessBackend, frame: &mut u64) {
    let waker = std::task::Waker::noop();
    for _ in 0..8 {
        if !surface.poll_work(waker) {
            break;
        }
        *frame += 1;
        surface.reconcile(FrameId(*frame));
        headless
            .commit(surface.store(), surface.last_changes())
            .expect("pump commit");
    }
}

fn pump_room_between_peers(
    server: &mut Room<AllowAllPolicy>,
    scratch: &mut PresenceTickScratch,
    peers: &[(SessionId, &RoomHandle, bool)],
    now: u64,
) {
    let mut outbound: Vec<(SessionId, OutboundPacket)> = Vec::new();
    for _ in 0..4 {
        for &(sid, room, partitioned) in peers {
            if partitioned {
                continue;
            }
            let mut pbuf = [0u8; 320];
            if let Ok(Some(len)) = room.poll_presence_into(now, &mut pbuf) {
                let _ = server.handle_presence_bytes(sid, &pbuf[..len], now);
            }
            while let Some(frame) = room.pop_sync_outbound() {
                let bytes = frame.encode_bytes().expect("encode frame");
                let decoded = SyncFrame::decode(&bytes, 16 * 1024 * 1024).expect("decode frame");
                let _ = server.handle_sync_frame(sid, decoded, now);
            }
        }
        let _ = server.flush_presence_tick(now, scratch);
        outbound.clear();
        let _ = server.drain_all_outbound(&mut outbound);
        if outbound.is_empty() {
            break;
        }
        for (sid, pkt) in outbound.drain(..) {
            let Some(&(_, room, partitioned)) = peers.iter().find(|&&(s, _, _)| s == sid) else {
                continue;
            };
            if partitioned {
                continue;
            }
            match pkt.channel {
                OutboundChannel::ReliableSync => {
                    let frame = SyncFrame::decode(&pkt.payload, 16 * 1024 * 1024)
                        .expect("decode outbound");
                    let _ = room.ingest_sync_frame(frame, now);
                }
                OutboundChannel::PresenceDatagram | OutboundChannel::ReliablePresence => {
                    let _ = room.ingest_presence_bytes(&pkt.payload, now);
                }
            }
        }
    }
}

#[test]
fn studio_multiplayer_cursor_isolation_offline_sync_digest_and_instant_leave() {
    let clock = Shared::new(ManualSyncClock::new(10_000));
    let clock_dyn: Shared<dyn SyncClock> = clock.clone();
    let mut server = Room::new(RoomConfig::new(STUDIO_ROOM_ID));
    let mut scratch = PresenceTickScratch::with_capacity(16);
    let sid1 = SessionId::new(1).expect("sid 1");
    let sid2 = SessionId::new(2).expect("sid 2");

    let mut c1 = SyncClient::new(STUDIO_ROOM_ID, PeerId::new(1));
    c1.connect();
    let mut c2 = SyncClient::new(STUDIO_ROOM_ID, PeerId::new(2));
    c2.connect();

    let room1 = RoomHandle::from_client_with_clock(c1, Shared::clone(&clock_dyn));
    let room2 = RoomHandle::from_client_with_clock(c2, Shared::clone(&clock_dyn));

    let (mut s1, mut h1) = mount_studio_with_room(
        room1.clone(),
        StudioPeerMeta::new("Alice", "board"),
    );
    let (mut s2, mut h2) = mount_studio_with_room(
        room2.clone(),
        StudioPeerMeta::new("Bob", "board"),
    );
    let mut f1 = 1u64;
    let mut f2 = 1u64;

    for step in 0..6u64 {
        let ts = 10_000 + step * 50;
        clock.set(ts);
        pump_room_between_peers(
            &mut server,
            &mut scratch,
            &[(sid1, &room1, false), (sid2, &room2, false)],
            ts,
        );
        pump_surface(&mut s1, &mut h1, &mut f1);
        pump_surface(&mut s2, &mut h2, &mut f2);
    }
    assert_eq!(room1.status(), RoomStatus::Connected);
    assert_eq!(room2.status(), RoomStatus::Connected);
    assert_eq!(room1.online_count(), 2);
    assert_eq!(room2.online_count(), 2);

    // Verify LiveSlot (Output) and LiveInputSlot (Input) StreamBoundary rows exist in Studio.
    let out_slot = SemanticTree::new(s1.store()).find_by_test_id("collab-live-output").expect("collab-live-output");
    let in_slot = SemanticTree::new(s1.store()).find_by_test_id("collab-live-input").expect("collab-live-input");
    assert_eq!(
        s1.store()
            .try_row::<StreamBoundary>(out_slot)
            .and_then(|b| b.slot_role()),
        Some(StreamSlotRole::Output)
    );
    assert_eq!(
        s1.store()
            .try_row::<StreamBoundary>(in_slot)
            .and_then(|b| b.slot_role()),
        Some(StreamSlotRole::Input)
    );

    // 1. 30 Hz remote cursor moves from Bob MUST re-render ONLY `RemoteCursorsOverlay` on Alice.
    room2.set_local_cursor(120.0, 240.0);
    clock.set(11_000);
    pump_room_between_peers(
        &mut server,
        &mut scratch,
        &[(sid1, &room1, false), (sid2, &room2, false)],
        11_000,
    );
    pump_surface(&mut s1, &mut h1, &mut f1);
    let overlay_node =
        SemanticTree::new(s1.store()).find_by_test_id("remote-cursors-overlay").expect("remote-cursors-overlay");
    let cursor_node = SemanticTree::new(s1.store()).find_by_test_id("remote-cursor-2")
        .expect("Alice must render Bob's remote cursor overlay node");
    assert_eq!(
        s1.store()
            .try_row::<Interaction>(overlay_node)
            .and_then(|i| i.pointer_events()),
        Some(PointerEvents::None),
        "RemoteCursorsOverlay container must set PointerEvents::None"
    );
    assert_eq!(
        s1.store()
            .try_row::<Interaction>(cursor_node)
            .and_then(|i| i.pointer_events()),
        Some(PointerEvents::None),
        "Remote cursor pill must set PointerEvents::None"
    );
    let tf = s1
        .store()
        .try_row::<Transform>(cursor_node)
        .expect("Remote cursor pill must position via Transform::translate (0 CSS rule churn)");
    assert!((tf.translate_x() - 120.0).abs() < 0.5 && (tf.translate_y() - 240.0).abs() < 0.5);

    // Local cursor moves on Alice MUST NOT bump remote cursor signals or re-render RemoteCursorsOverlay!
    let local_probe = RenderProbe::start();
    for step in 1..=10u64 {
        room1.set_local_cursor(50.0 + step as f32 * 5.0, 80.0 + step as f32 * 3.0);
        pump_surface(&mut s1, &mut h1, &mut f1);
    }
    let local_renders: BTreeMap<&str, u32> = local_probe.take().into_iter().collect();
    assert_eq!(
        local_renders.get("RemoteCursorsOverlay").copied().unwrap_or(0),
        0,
        "Local cursor moves must cause 0 RemoteCursorsOverlay re-renders: {local_renders:?}"
    );
    assert_eq!(
        local_renders.get("StudioShell").copied().unwrap_or(0),
        0,
        "Local cursor moves must cause 0 StudioShell re-renders: {local_renders:?}"
    );

    let probe = RenderProbe::start();
    for step in 1..=10u64 {
        let ts = 11_000 + step * 40;
        clock.set(ts);
        room2.set_local_cursor(120.0 + step as f32 * 10.0, 240.0 + step as f32 * 5.0);
        pump_room_between_peers(
            &mut server,
            &mut scratch,
            &[(sid1, &room1, false), (sid2, &room2, false)],
            ts,
        );
        pump_surface(&mut s1, &mut h1, &mut f1);
    }
    let renders: BTreeMap<&str, u32> = probe.take().into_iter().collect();
    assert!(
        renders.get("RemoteCursorsOverlay").copied().unwrap_or(0) >= 5,
        "RemoteCursorsOverlay must repaint on 30 Hz cursor moves: {renders:?}"
    );
    for forbidden in [
        "StudioWorkspaceApp",
        "StudioShell",
        "CenterWorkspace",
        "WorkspaceHeader",
        "OnlineRoster",
        "LiveCollabBar",
        "SyncCard",
        "BoardView",
    ] {
        assert_eq!(
            renders.get(forbidden).copied().unwrap_or(0),
            0,
            "{forbidden} MUST NOT re-render during 30 Hz remote cursor ticks: {renders:?}"
        );
    }

    // 2. Partition Alice, perform concurrent offline edits on BOTH peers, heal -> convergence.
    let _ = room1.with_client_mut(|c| c.on_transport_lost());
    clock.set(12_000);
    pump_surface(&mut s1, &mut h1, &mut f1);
    assert_eq!(room1.status(), RoomStatus::Offline);

    clock.set(12_100);
    room1
        .set_lww(WORKSPACE_TITLE_KEY, &"Converged After Partition".to_owned())
        .expect("alice offline title");
    room1
        .rga_push(SHARED_NOTES_KEY, &"Alice Offline Note".to_owned())
        .expect("alice offline note");
    clock.set(12_150);
    room2
        .rga_push(SHARED_NOTES_KEY, &"Bob Concurrent Note".to_owned())
        .expect("bob concurrent note");
    pump_room_between_peers(
        &mut server,
        &mut scratch,
        &[(sid1, &room1, true), (sid2, &room2, false)],
        12_200,
    );
    pump_surface(&mut s1, &mut h1, &mut f1);
    pump_surface(&mut s2, &mut h2, &mut f2);
    assert!(
        !collect_all_text(s2.store()).contains("Alice Offline Note"),
        "while partitioned, Bob must not see Alice's offline note"
    );

    let _ = room1.with_client_mut(|c| c.on_reconnect());
    for step in 0..8u64 {
        let ts = 12_300 + step * 50;
        clock.set(ts);
        pump_room_between_peers(
            &mut server,
            &mut scratch,
            &[(sid1, &room1, false), (sid2, &room2, false)],
            ts,
        );
        pump_surface(&mut s1, &mut h1, &mut f1);
        pump_surface(&mut s2, &mut h2, &mut f2);
    }
    let text1 = collect_all_text(s1.store());
    let text2 = collect_all_text(s2.store());
    for expected in [
        "Converged After Partition",
        "Alice Offline Note",
        "Bob Concurrent Note",
    ] {
        assert!(text1.contains(expected), "Alice missing '{expected}': {text1}");
        assert!(text2.contains(expected), "Bob missing '{expected}': {text2}");
    }

    // 3. Bob disconnects cleanly (PeerLeft on reliable stream) -> instant ghost cursor eviction.
    let _ = room2.with_client_mut(|c| c.disconnect());
    clock.set(13_000);
    pump_room_between_peers(
        &mut server,
        &mut scratch,
        &[(sid1, &room1, false), (sid2, &room2, false)],
        13_000,
    );
    pump_surface(&mut s1, &mut h1, &mut f1);
    assert_eq!(room1.online_count(), 1);
    assert!(
        SemanticTree::new(s1.store()).find_by_test_id("remote-cursor-2").is_none(),
        "PeerLeft must immediately evict Bob's ghost cursor without waiting for TTL"
    );

    let toggle_btn = SemanticTree::new(s1.store()).find_by_test_id("sync-toggle-offline").expect("sync-toggle-offline");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, toggle_btn, TimestampUs(14_000), 10.0, 10.0);
    assert!(s1.dispatch_events(batch.as_validated()));
}
