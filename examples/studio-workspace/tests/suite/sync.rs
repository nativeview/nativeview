//! Deep portable integration & fine-grained isolation tests for Aether Studio's `nativeview-sync` +
//! `nativeview-sync-view` multiplayer architecture:
//! 1. 30 Hz remote cursor moves mutate ONLY `remote-cursor-<peer>` in place (0 created/removed
//!    nodes, 0 mutations on `desktop-sidebar`, `collab-online-roster`, `collab-live-bar`,
//!    `studio-sync-telemetry`, `board-list`). Local cursor moves produce an empty `ChangeSet`.
//! 2. Interactive `LiveCollabBar` (`use_synced_state`, `use_synced_list`, `use_synced_counter`,
//!    `LiveSlot`, `LiveInputSlot`) + offline-edit/partition/heal `SyncDigest` convergence across
//!    two live `StudioWorkspaceApp` surfaces + instant reliable `PeerLeft` eviction.

use std::collections::HashSet;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_studio_workspace_app::{
    SHARED_NOTES_KEY, STUDIO_ROOM_ID, StudioPeerMeta, WORKSPACE_TITLE_KEY, clear_pending_room,
    create_surface, set_pending_room,
};
use nativeview_sync::{
    AllowAllPolicy, Connection, ManualSyncRandom, OutboundChannel, OutboundPacket, PeerId, Person,
    PresenceTickScratch, Room, RoomConfig, RoomStatus, SessionId, SyncClient, SyncFrame,
};
use nativeview_sync_view::{ManualSyncClock, RoomHandle, Shared, SyncClock};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Interaction, PointerEvents, Transform};
use nativeview_test_support::text::live_texts;
use nativeview_web_html::{StreamBoundary, StreamSlotRole};
use nv_runtime::RuntimeApp;

use crate::common::register_studio_tables;

fn subtree_ids(store: &NodeStore, root: NodeId) -> HashSet<NodeId> {
    let mut ids = HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if ids.insert(id) {
            stack.extend_from_slice(store.children(id));
        }
    }
    ids
}

fn touched_ids(changes: &ChangeSet) -> HashSet<NodeId> {
    let mut set: HashSet<NodeId> = changes.touched.iter().copied().collect();
    for t in changes.tables() {
        for (id, _) in t.iter() {
            set.insert(id);
        }
    }
    set
}

fn mount_studio_with_room(
    room: RoomHandle,
    meta: StudioPeerMeta,
) -> (ReactiveRuntimeApp, HeadlessBackend) {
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
        .commit(surface.surface().store(), surface.surface().last_changes())
        .expect("initial commit");
    (surface, headless)
}

fn pump_surface(
    surface: &mut ReactiveRuntimeApp,
    headless: &mut HeadlessBackend,
    frame: &mut u64,
) -> bool {
    let waker = std::task::Waker::noop();
    let mut ran = false;
    for _ in 0..8 {
        if !surface.poll_work(waker) {
            break;
        }
        ran = true;
        *frame += 1;
        surface.reconcile(FrameId(*frame));
        headless
            .commit(surface.surface().store(), surface.surface().last_changes())
            .expect("pump commit");
    }
    ran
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
                let name = if sid.raw() == 1 { "Alice" } else { "Bob" };
                let person = Person::new(name, name).expect("person");
                let from = Connection::new(sid, person, now);
                let _ = server.handle_sync_frame(from, decoded, now);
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
    let config = RoomConfig::new(STUDIO_ROOM_ID);
    let mut server = Room::new(config, &ManualSyncRandom::new(1)).expect("room");
    let mut scratch = PresenceTickScratch::with_capacity(16);
    let sid1 = SessionId::new(1).expect("sid 1");
    let sid2 = SessionId::new(2).expect("sid 2");

    let mut c1 = SyncClient::with_peer_id(STUDIO_ROOM_ID, PeerId::new(1));
    c1.connect();
    let mut c2 = SyncClient::with_peer_id(STUDIO_ROOM_ID, PeerId::new(2));
    c2.connect();

    let room1 = RoomHandle::from_client_with_clock(c1, Shared::clone(&clock_dyn));
    let room2 = RoomHandle::from_client_with_clock(c2, Shared::clone(&clock_dyn));

    let (mut s1, mut h1) = mount_studio_with_room(
        room1.clone(),
        StudioPeerMeta::new("board"),
    );
    let (mut s2, mut h2) = mount_studio_with_room(
        room2.clone(),
        StudioPeerMeta::new("board"),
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
    let out_slot = s1
        .surface()
        .store()
        .find_by_test_id("collab-live-output")
        .expect("collab-live-output");
    let in_slot = s1
        .surface()
        .store()
        .find_by_test_id("collab-live-input")
        .expect("collab-live-input");
    assert_eq!(
        s1.surface()
            .store()
            .try_row::<StreamBoundary>(out_slot)
            .and_then(|b| b.slot_role()),
        Some(StreamSlotRole::Output)
    );
    assert_eq!(
        s1.surface()
            .store()
            .try_row::<StreamBoundary>(in_slot)
            .and_then(|b| b.slot_role()),
        Some(StreamSlotRole::Input)
    );

    // 1. 30 Hz remote cursor moves from Bob MUST mutate ONLY `remote-cursor-2` on Alice.
    room2.set_local_cursor(120.0, 240.0);
    clock.set(11_000);
    pump_room_between_peers(
        &mut server,
        &mut scratch,
        &[(sid1, &room1, false), (sid2, &room2, false)],
        11_000,
    );
    pump_surface(&mut s1, &mut h1, &mut f1);
    let overlay_node = s1
        .surface()
        .store()
        .find_by_test_id("remote-cursors-overlay")
        .expect("remote-cursors-overlay");
    let cursor_node = s1
        .surface()
        .store()
        .find_by_test_id("remote-cursor-2")
        .expect("Alice must render Bob's remote cursor overlay node");
    assert_eq!(
        s1.surface()
            .store()
            .try_row::<Interaction>(overlay_node)
            .and_then(|i| i.pointer_events()),
        Some(PointerEvents::None),
        "RemoteCursorsOverlay container must set PointerEvents::None"
    );
    assert_eq!(
        s1.surface()
            .store()
            .try_row::<Interaction>(cursor_node)
            .and_then(|i| i.pointer_events()),
        Some(PointerEvents::None),
        "Remote cursor pill must set PointerEvents::None"
    );
    let label = live_texts(s1.surface().store()).into_iter();
    let label = label.filter(|t| t.contains("Bob")).collect::<Vec<_>>();
    assert!(label.iter().any(|t| t == "> Bob"), "the server names Bob: {label:?}");
    let tf = s1
        .surface()
        .store()
        .try_row::<Transform>(cursor_node)
        .expect("Remote cursor pill must position via Transform::translate (0 CSS rule churn)");
    assert!((tf.translate_x() - 120.0).abs() < 0.5 && (tf.translate_y() - 240.0).abs() < 0.5);

    // Local cursor moves on Alice MUST NOT wake or mutate ANY node on Alice's surface!
    for step in 1..=10u64 {
        room1.set_local_cursor(50.0 + step as f32 * 5.0, 80.0 + step as f32 * 3.0);
        let ran = pump_surface(&mut s1, &mut h1, &mut f1);
        assert!(
            !ran || s1.surface().last_changes().is_empty(),
            "Local cursor moves must cause 0 surface mutations"
        );
    }

    // 30 Hz remote cursor burst: in-place `Transform` updates on `remote-cursor-2` ONLY!
    let mut cursor_updates = 0u32;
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
        if pump_surface(&mut s1, &mut h1, &mut f1) {
            let store = s1.surface().store();
            let changes = s1.surface().last_changes();
            assert!(
                changes.created.is_empty() && changes.removed.is_empty(),
                "30 Hz remote cursor updates must mutate existing pill in place (0 remounts)"
            );
            let touched = touched_ids(changes);
            if touched.contains(&cursor_node) {
                cursor_updates += 1;
            }
            for forbidden in [
                "desktop-sidebar",
                "collab-online-roster",
                "collab-live-bar",
                "studio-sync-telemetry",
                "board-list",
            ] {
                if let Some(root) = store.find_by_test_id(forbidden) {
                    let overlap: Vec<NodeId> = subtree_ids(store, root)
                        .into_iter()
                        .filter(|id| touched.contains(id))
                        .collect();
                    assert!(
                        overlap.is_empty(),
                        "{forbidden} MUST NOT mutate during 30 Hz remote cursor ticks: {overlap:?}"
                    );
                }
            }
        }
    }
    assert!(
        cursor_updates >= 5,
        "remote-cursor-2 must update on 30 Hz cursor moves (got {cursor_updates})"
    );
    let tf_end = s1
        .surface()
        .store()
        .try_row::<Transform>(cursor_node)
        .expect("cursor transform after burst");
    assert!(
        (tf_end.translate_x() - 220.0).abs() < 0.5 && (tf_end.translate_y() - 290.0).abs() < 0.5,
        "expected final cursor position (220, 290), got ({}, {})",
        tf_end.translate_x(),
        tf_end.translate_y()
    );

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
        !live_texts(s2.surface().store()).join("|").contains("Alice Offline Note"),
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
    let text1 = live_texts(s1.surface().store()).join("|");
    let text2 = live_texts(s2.surface().store()).join("|");
    for expected in [
        "Converged After Partition",
        "Alice Offline Note",
        "Bob Concurrent Note",
    ] {
        assert!(
            text1.contains(expected),
            "Alice missing '{expected}': {text1}"
        );
        assert!(
            text2.contains(expected),
            "Bob missing '{expected}': {text2}"
        );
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
        s1.surface().store().find_by_test_id("remote-cursor-2").is_none(),
        "PeerLeft must immediately evict Bob's ghost cursor without waiting for TTL"
    );

    let toggle_btn = s1
        .surface()
        .store()
        .find_by_test_id("sync-toggle-offline")
        .expect("sync-toggle-offline");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, toggle_btn, TimestampUs(14_000), 10.0, 10.0);
    assert!(RuntimeApp::dispatch_events(&mut s1, batch.as_validated()));
}
