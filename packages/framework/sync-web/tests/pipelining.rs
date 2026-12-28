//! Sans-I/O tests for Slice 4 WebSocket upgrade auth modes (`WsAuthMode`) and `NvWireHello`
//! handshake pipelining in `nativeview-sync-web`.

use nativeview_sync::{PeerId, RoomId, RoomStatus, SyncBody, SyncClient, SyncFrame, SyncKey};
use nativeview_sync_web::{
    ActiveTransportKind, BrowserCapabilities, DriverIngestResult, DriverPhase, WebSyncConfig,
    WebSyncDriver, WsAuthMode,
};
use nativeview_wire_core::{
    DEFAULT_MAX_WIRE_FRAME_BYTES, DEFAULT_WIRE_SCHEMA_VERSION, NV_WS_SUBPROTOCOL, NvWireFrame,
    NvWireFrameRef, NvWireHello, NvWireHelloAck, NvWireKind, NvWireRejectReason, WireSessionId,
};

fn build_hello_ack(session_id: u32) -> Vec<u8> {
    let payload = NvWireHelloAck {
        session_id: WireSessionId(session_id),
        schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
        server_capabilities: 0,
    }
    .encode();
    NvWireFrame::new(NvWireKind::HelloAck, 1, payload.to_vec())
        .encode()
        .expect("encode hello")
}

fn build_reject(reason: NvWireRejectReason, detail: &str) -> Vec<u8> {
    NvWireFrame::new(NvWireKind::Reject, 1, reason.encode(detail))
        .encode()
        .expect("encode reject")
}

fn make_client() -> SyncClient {
    SyncClient::with_peer_id(RoomId::of("room-pipe"), PeerId(7))
}

#[test]
fn ws_auth_modes_configure_subprotocols_and_hello_bearer_token() {
    let cookie_cfg = WebSyncConfig::new("wss://example.com/wire")
        .with_bearer_token("ignored")
        .with_cookie_auth();
    assert_eq!(cookie_cfg.ws_auth_mode, WsAuthMode::Cookie);
    assert_eq!(
        cookie_cfg.ws_subprotocols().unwrap(),
        vec![NV_WS_SUBPROTOCOL]
    );
    assert_eq!(cookie_cfg.hello_bearer_token(), "");

    let mut driver = WebSyncDriver::new(cookie_cfg, BrowserCapabilities::websocket_only());
    let tr = driver.begin_connect().unwrap();
    let hello_raw = driver.on_transport_open(tr, 1_000).unwrap();
    let frame = NvWireFrameRef::decode(&hello_raw, DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(frame.header.kind, NvWireKind::Hello);
    let hello = NvWireHello::decode(frame.payload).unwrap();
    assert_eq!(hello.bearer_token, "");

    let ticket_cfg = WebSyncConfig::new("wss://example.com/wire")
        .with_upgrade_ticket("opaque_ticket_123")
        .expect("valid ticket");
    assert_eq!(
        ticket_cfg.ws_subprotocols().unwrap(),
        vec!["nv.v2".to_owned(), "nv.auth.opaque_ticket_123".to_owned()]
    );
    assert_eq!(ticket_cfg.hello_bearer_token(), "");

    // Invalid ticket characters must be rejected eagerly.
    assert!(
        WebSyncConfig::new("wss://example.com/wire")
            .with_upgrade_ticket("bad ticket with spaces")
            .is_err()
    );
}

#[test]
fn pipeline_hello_emits_join_behind_hello_and_avoids_duplicate_on_hello_ack() {
    let cfg = WebSyncConfig::new("wss://example.com/wire").with_cookie_auth();
    assert!(cfg.pipeline_hello, "pipeline_hello should default to true");

    let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut client = make_client();
    let tr = driver.begin_connect().unwrap();

    let mut first_flight = Vec::new();
    let count = driver
        .on_transport_open_with_room(tr, false, &mut client, 1_000, |b| {
            first_flight.push(b.to_vec())
        })
        .unwrap();
    assert_eq!(count, 2);
    assert_eq!(first_flight.len(), 2);
    assert_eq!(
        driver.phase(),
        DriverPhase::Handshaking {
            transport: ActiveTransportKind::WebSocket
        }
    );

    // Frame 0 is Hello, Frame 1 is JoinRoom!
    let f0 = NvWireFrameRef::decode(&first_flight[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(f0.header.kind, NvWireKind::Hello);
    let f1 = NvWireFrameRef::decode(&first_flight[1], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(f1.header.kind, NvWireKind::CrdtDelta);
    let sf = SyncFrame::from_wire_frame(f1, 1024 * 1024).unwrap();
    assert!(matches!(sf.body, SyncBody::JoinRoom { .. }));

    // HelloAck transitions to Ready and must NOT emit a duplicate JoinRoom.
    let res = driver
        .on_reliable_bytes(&build_hello_ack(42), &mut client, 1_010)
        .unwrap();
    assert!(matches!(
        res,
        DriverIngestResult::HandshakeComplete { session_id: 42, .. }
    ));
    assert_eq!(
        driver.phase(),
        DriverPhase::Ready {
            transport: ActiveTransportKind::WebSocket,
            datagrams_enabled: false
        }
    );
    let mut after_ack = Vec::new();
    driver
        .drain_outbound_sync(&mut client, |b| after_ack.push(b.to_vec()))
        .unwrap();
    assert!(
        after_ack.is_empty(),
        "must not emit duplicate JoinRoom after pipelined HelloAck"
    );
}

#[test]
fn pipeline_hello_fails_closed_on_reject_and_preserves_deltas_on_disconnect_before_ack() {
    // 1. Reject before HelloAck fails closed to Closed.
    let cfg_rej = WebSyncConfig::new("wss://example.com/wire").with_cookie_auth();
    let mut drv_rej = WebSyncDriver::new(cfg_rej, BrowserCapabilities::websocket_only());
    let mut cli_rej = make_client();
    let tr = drv_rej.begin_connect().unwrap();
    let mut out = Vec::new();
    let _ = drv_rej
        .on_transport_open_with_room(tr, false, &mut cli_rej, 1_000, |b| out.push(b.to_vec()))
        .unwrap();
    assert_eq!(out.len(), 2);

    let res = drv_rej
        .on_reliable_bytes(
            &build_reject(NvWireRejectReason::Unauthorized, "bad cookie"),
            &mut cli_rej,
            1_010,
        )
        .unwrap();
    assert!(matches!(
        res,
        DriverIngestResult::HandshakeRejected {
            reason: NvWireRejectReason::Unauthorized,
            ..
        }
    ));
    assert_eq!(drv_rej.phase(), DriverPhase::Closed);
    assert_eq!(cli_rej.status(), RoomStatus::Offline);

    // 2. Transport drop before HelloAck preserves local mutations and resends JoinRoom on reconnect.
    let cfg_drop = WebSyncConfig::new("wss://example.com/wire").with_cookie_auth();
    let mut drv = WebSyncDriver::new(cfg_drop, BrowserCapabilities::websocket_only());
    let mut cli = make_client();
    let key = SyncKey::<String>::of("doc.title");
    cli.set_lww(key.state_key(), &"Offline Draft".to_owned(), 900)
        .unwrap();

    let tr1 = drv.begin_connect().unwrap();
    let mut flight1 = Vec::new();
    let _ = drv
        .on_transport_open_with_room(tr1, false, &mut cli, 1_000, |b| flight1.push(b.to_vec()))
        .unwrap();
    assert_eq!(flight1.len(), 2);

    // Drop before HelloAck arrives.
    let delay = drv.on_transport_closed(&mut cli, 1_050).expect("backoff");
    assert!(delay > 0);
    assert!(matches!(drv.phase(), DriverPhase::Reconnecting { .. }));
    assert_eq!(cli.status(), RoomStatus::Offline);
    assert!(
        cli.doc().version_vector().get(PeerId(7)) >= 1,
        "local offline mutation must be preserved in SyncDoc"
    );

    // Reconnect re-emits [Hello, JoinRoom] carrying the local frontier.
    let tr2 = drv.reconnect(&mut cli, 2_000).unwrap();
    let mut flight2 = Vec::new();
    let _ = drv
        .on_transport_open_with_room(tr2, false, &mut cli, 2_010, |b| flight2.push(b.to_vec()))
        .unwrap();
    assert_eq!(flight2.len(), 2);
    let f1 = NvWireFrameRef::decode(&flight2[1], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let sf = SyncFrame::from_wire_frame(f1, 1024 * 1024).unwrap();
    match sf.body {
        SyncBody::JoinRoom { version_vector, .. } => {
            assert!(
                version_vector.get(PeerId(7)) >= 1,
                "reconnected JoinRoom must carry preserved local frontier"
            );
        }
        other => panic!("expected JoinRoom, got {other:?}"),
    }
}

#[test]
fn pipeline_hello_disabled_waits_for_hello_ack_before_join() {
    let cfg = WebSyncConfig::new("wss://example.com/wire")
        .with_cookie_auth()
        .with_pipeline_hello(false);
    let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut client = make_client();
    let tr = driver.begin_connect().unwrap();

    let mut flight = Vec::new();
    let count = driver
        .on_transport_open_with_room(tr, false, &mut client, 1_000, |b| flight.push(b.to_vec()))
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(flight.len(), 1);
    let f0 = NvWireFrameRef::decode(&flight[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(f0.header.kind, NvWireKind::Hello);

    let _ = driver
        .on_reliable_bytes(&build_hello_ack(9), &mut client, 1_010)
        .unwrap();
    let mut after_ack = Vec::new();
    driver
        .drain_outbound_sync(&mut client, |b| after_ack.push(b.to_vec()))
        .unwrap();
    assert_eq!(after_ack.len(), 1);
    let f1 = NvWireFrameRef::decode(&after_ack[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let sf = SyncFrame::from_wire_frame(f1, 1024 * 1024).unwrap();
    assert!(matches!(sf.body, SyncBody::JoinRoom { .. }));
}

#[test]
fn upgrade_ticket_selects_websocket_over_webtransport_and_supports_rotation() {
    let caps = BrowserCapabilities::webtransport_and_websocket();

    // Cookie mode still prefers WebTransport when configured and supported.
    let cookie_cfg = WebSyncConfig::new("wss://example.com/wire")
        .with_webtransport_url("https://example.com/wt")
        .with_cookie_auth();
    assert_eq!(
        cookie_cfg.select_transport(caps, false),
        Some(ActiveTransportKind::WebTransport)
    );

    // UpgradeTicket mode MUST select WebSocket (skipping WebTransport) because
    // `Sec-WebSocket-Protocol` is WebSocket-only.
    let ticket_cfg = WebSyncConfig::new("wss://example.com/wire")
        .with_webtransport_url("https://example.com/wt")
        .with_upgrade_ticket("ticket_v1")
        .expect("valid ticket");
    assert_eq!(
        ticket_cfg.select_transport(caps, false),
        Some(ActiveTransportKind::WebSocket)
    );

    // Single-use ticket rotation via `WebSyncDriver::set_upgrade_ticket` updates subprotocols
    // in-place without recreating the driver or disturbing an active session.
    let mut driver = WebSyncDriver::new(ticket_cfg, caps);
    let mut client = make_client();
    let tr = driver.begin_connect().unwrap();
    assert_eq!(tr, ActiveTransportKind::WebSocket);
    let _ = driver
        .on_transport_open_with_room(tr, false, &mut client, 1_000, |_| {})
        .unwrap();
    let _ = driver
        .on_reliable_bytes(&build_hello_ack(77), &mut client, 1_010)
        .unwrap();
    assert!(matches!(driver.phase(), DriverPhase::Ready { .. }));

    // Invalid ticket is rejected and leaves the existing ticket intact.
    assert!(driver.set_upgrade_ticket("bad ticket").is_err());
    assert_eq!(
        driver.config().ws_subprotocols().unwrap(),
        vec!["nv.v2".to_owned(), "nv.auth.ticket_v1".to_owned()]
    );

    // Valid rotation preserves Ready phase and updates the ticket for the next reconnect.
    driver
        .set_upgrade_ticket("ticket_v2_rotated")
        .expect("rotate ticket");
    assert!(matches!(driver.phase(), DriverPhase::Ready { .. }));
    assert_eq!(
        driver.config().ws_subprotocols().unwrap(),
        vec!["nv.v2".to_owned(), "nv.auth.ticket_v2_rotated".to_owned()]
    );
    assert_eq!(driver.config().hello_bearer_token(), "");

    // Reconnect uses WebSocket + rotated ticket + empty Hello.bearer_token.
    let _ = driver.on_transport_closed(&mut client, 1_050);
    let tr2 = driver.reconnect(&mut client, 2_000).unwrap();
    assert_eq!(tr2, ActiveTransportKind::WebSocket);
    let hello_raw = driver.on_transport_open(tr2, 2_010).unwrap();
    let frame = NvWireFrameRef::decode(&hello_raw, DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let hello = NvWireHello::decode(frame.payload).unwrap();
    assert_eq!(hello.bearer_token, "");
}
