//! Integration tests verifying `nativeview-sync-web` against `nativeview-sync-view` (`RoomDriverAdapter`,
//! `BrowserSyncClock` implementing `nativeview_sync_view::SyncClock`, and `BrowserSyncClient`).

use nativeview_sync::{
    ManualSyncRandom, OutboundChannel, PeerId, PresenceTickScratch, Room, RoomConfig, RoomId,
    RoomStatus, SessionId, SyncClient, SyncKey,
};
use nativeview_sync_view::{ManualSyncClock, RoomHandle, Shared, SyncClock};
use nativeview_sync_web::{
    BrowserCapabilities, BrowserSyncClient, BrowserSyncClock, DriverAction, DriverIngestResult,
    RoomDriverAdapter, WebSyncConfig, WebSyncDriver,
};
use nativeview_wire_core::{
    DEFAULT_MAX_WIRE_FRAME_BYTES, DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_DATAGRAMS, NvWireFrame,
    NvWireFrameRef, NvWireHelloAck, NvWireKind, WireSessionId,
};

fn build_hello_ack(session_id: u32, caps: u32) -> Vec<u8> {
    NvWireFrame::new(
        NvWireKind::HelloAck,
        1,
        NvWireHelloAck {
            session_id: WireSessionId(session_id),
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            server_capabilities: caps,
        }
        .encode()
        .to_vec(),
    )
    .encode()
    .expect("encode HelloAck")
}

#[test]
fn view_room_driver_adapter_syncs_and_updates_sync_view_room_handle() {
    let room_id = RoomId::of("test.sync_web.view_adapter");
    let title_key = SyncKey::<String>::of("doc.title");
    let mut server_room =
        Room::new(RoomConfig::new(room_id), &ManualSyncRandom::new(1)).expect("room");
    let mut scratch = PresenceTickScratch::with_capacity(8);

    let clock = Shared::new(ManualSyncClock::new(10_000));
    let room = RoomHandle::from_client_with_clock(
        SyncClient::with_peer_id(room_id, PeerId::new(1)),
        clock,
    );
    let cfg = WebSyncConfig::new("wss://sync.example/nativeview-wire")
        .with_webtransport_url("https://sync.example:4433/nativeview-wire")
        .with_bearer_token("view-tok");
    let driver = WebSyncDriver::new(
        cfg.clone(),
        BrowserCapabilities::webtransport_and_websocket(),
    );
    let mut adapter = RoomDriverAdapter::new(driver, room.clone());

    let tr = adapter.driver.begin_connect().expect("begin connect");
    let _hello = adapter.driver.on_transport_open(tr, 10_000).expect("hello");
    let ack = adapter
        .on_reliable_bytes(&build_hello_ack(1, NV_WIRE_CAP_DATAGRAMS), 10_010)
        .expect("hello ack");
    assert!(matches!(
        ack,
        DriverIngestResult::HandshakeComplete {
            datagrams_enabled: true,
            ..
        }
    ));

    // Write locally on `nativeview_sync_view::RoomHandle`, pump tick -> deliver to authoritative Room.
    room.set_lww(title_key, &"Synced via view adapter".to_owned())
        .expect("local write");
    room.set_local_cursor(12.0, 34.0);

    let sid = SessionId::new(1).expect("sid");
    let mut wire_frames: Vec<Vec<u8>> = Vec::new();
    adapter
        .tick(10_050, |act| match act {
            DriverAction::SendReliable(b) | DriverAction::SendDatagram(b) => {
                wire_frames.push(b.to_vec());
            }
            _ => {}
        })
        .expect("tick");
    assert!(!wire_frames.is_empty());

    for raw in &wire_frames {
        let f = NvWireFrameRef::decode(raw, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode wire");
        if f.header.kind == NvWireKind::CrdtDelta {
            let sf = nativeview_sync::SyncFrame::decode(f.payload, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .expect("decode sync");
            let _ = server_room.handle_sync_frame(sid, sf, 10_050);
        }
    }

    // Deliver server JoinAck + SyncAck back to `adapter` -> RoomHandle transitions to Connected!
    let mut outbound = Vec::new();
    let _ = server_room.drain_all_outbound(&mut outbound);
    let _ = server_room.flush_presence_tick(10_050, &mut scratch);
    for (_, pkt) in outbound {
        if pkt.channel == OutboundChannel::ReliableSync {
            let wf = NvWireFrame::new(NvWireKind::CrdtDelta, 2, pkt.payload.to_vec())
                .encode()
                .expect("encode wf");
            let _ = adapter.on_reliable_bytes(&wf, 10_060).expect("ingest ack");
        }
    }

    assert_eq!(room.status(), RoomStatus::Connected);

    // Next tick flushes the queued local LWW delta now that JoinAck completed.
    wire_frames.clear();
    adapter
        .tick(10_080, |act| match act {
            DriverAction::SendReliable(b) | DriverAction::SendDatagram(b) => {
                wire_frames.push(b.to_vec());
            }
            _ => {}
        })
        .expect("second tick");
    for raw in &wire_frames {
        let f = NvWireFrameRef::decode(raw, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode wire");
        if f.header.kind == NvWireKind::CrdtDelta {
            let sf = nativeview_sync::SyncFrame::decode(f.payload, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .expect("decode sync");
            let _ = server_room.handle_sync_frame(sid, sf, 10_080);
        }
    }

    assert_eq!(
        server_room.doc().read_lww_str(title_key.state_key()),
        Some("Synced via view adapter")
    );

    // Visibility hidden clears local cursor on `nativeview_sync_view::RoomHandle`.
    adapter
        .on_visibility_change(true, 10_100, |_| {})
        .expect("visibility");

    // BrowserSyncClock implements `nativeview_sync_view::SyncClock`.
    let browser_clock = BrowserSyncClock::new();
    assert!(browser_clock.now_ms() > 0);

    // Native BrowserSyncClient::connect returns a clean informative error (wasm32-only).
    assert!(BrowserSyncClient::connect(cfg, room).is_err());
}
