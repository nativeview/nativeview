//! Exhaustive deterministic tests for `nve-sync-web`:
//! 1. Full `NveWireHello` -> `HelloAck` -> `JoinRoom` -> `JoinAck` -> `SyncDelta` + `PresenceFrame`
//!    round-trip against authoritative `nve_sync::Room` (WebTransport datagrams + WebSocket fallback).
//! 2. WebTransport pre-handshake failure -> automatic fallback to WebSocket.
//! 3. Exponential + deterministic jitter `ReconnectBackoff` bounds & reset.
//! 4. Idle heartbeat Ping/Pong keepalive and Pong timeout reconnect.
//! 5. `visibilitychange` (cursor clear on hide; `SyncDigest` / fast reconnect on show) and
//!    `pagehide` (synchronous `PresenceOp::PeerLeft` + `LeaveRoom` + `Bye` + `Closed`).
//! 6. `WireStreamDeframer` arbitrary chunk split reassembly + oversized frame pre-alloc rejection.
//! 7. `RoomDriverAdapter` end-to-end integration with `nve_sync_dioxus::RoomHandle`.

use nve_sync::{
    OutboundChannel, PeerId, PresenceFrameView, PresenceOp, PresenceTickScratch, Room, RoomConfig,
    RoomId, RoomStatus, SessionId, StateKey, SyncBody, SyncClient, SyncFrame, SyncKey,
};
use nve_sync_dioxus::{ManualSyncClock, RoomHandle, Shared};
use nve_sync_web::{
    ActiveTransportKind, BrowserCapabilities, DriverAction, DriverIngestResult, DriverPhase,
    ReconnectBackoff, RoomDriverAdapter, WebSyncConfig, WebSyncDriver, WebSyncError,
    WireStreamDeframer,
};
use nve_wire_core::{
    NveWireChannel, NveWireFrame, NveWireFrameRef, NveWireHello, NveWireHelloAck, NveWireKind,
    NveWireRejectReason, DEFAULT_MAX_WIRE_FRAME_BYTES, DEFAULT_WIRE_SCHEMA_VERSION,
    NVE_WIRE_CAP_DATAGRAMS,
};

fn build_hello_ack(session_id: u32, caps: u32) -> Vec<u8> {
    NveWireFrame::new(
        NveWireKind::HelloAck,
        1,
        NveWireHelloAck {
            session_id,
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
fn end_to_end_wire_driver_and_authoritative_room_sync_and_presence_datagrams() {
    let room_id = RoomId::of("test.web.e2e");
    let title_key = StateKey::of("doc.title");
    let mut room = Room::new(RoomConfig::new(room_id));
    let mut scratch = PresenceTickScratch::with_capacity(16);

    let cfg = WebSyncConfig::new("wss://sync.example/nve-wire")
        .with_webtransport_url("https://sync.example:4433/nve-wire")
        .with_bearer_token("secret-bearer");

    let mut d1 = WebSyncDriver::new(cfg.clone(), BrowserCapabilities::webtransport_and_websocket());
    let mut c1 = SyncClient::new(room_id, PeerId::new(1));
    let mut d2 = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut c2 = SyncClient::new(room_id, PeerId::new(2));

    let s1 = SessionId::new(1).expect("s1");
    let s2 = SessionId::new(2).expect("s2");

    // 1. Handshake peer 1 (WebTransport + RFC 9221 datagrams) and peer 2 (WebSocket fallback).
    let t1 = d1.begin_connect().expect("t1");
    let t2 = d2.begin_connect().expect("t2");
    assert_eq!(t1, ActiveTransportKind::WebTransport);
    assert_eq!(t2, ActiveTransportKind::WebSocket);

    let h1 = d1.on_transport_open(t1, 1_000).expect("h1");
    let h1_ref = NveWireFrameRef::decode(&h1, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode h1");
    assert_eq!(h1_ref.header.kind, NveWireKind::Hello);
    let h1_body = NveWireHello::decode(h1_ref.payload).expect("hello body");
    assert_eq!(h1_body.bearer_token, "secret-bearer");

    let _h2 = d2.on_transport_open(t2, 1_000).expect("h2");

    let ack1 = d1
        .on_reliable_bytes(&build_hello_ack(1, NVE_WIRE_CAP_DATAGRAMS), &mut c1, 1_010)
        .expect("ack1");
    assert_eq!(
        ack1,
        DriverIngestResult::HandshakeComplete {
            session_id: 1,
            server_capabilities: NVE_WIRE_CAP_DATAGRAMS,
            datagrams_enabled: true,
        }
    );
    assert!(d1.uses_datagrams());

    let ack2 = d2
        .on_reliable_bytes(&build_hello_ack(2, NVE_WIRE_CAP_DATAGRAMS), &mut c2, 1_010)
        .expect("ack2");
    assert_eq!(
        ack2,
        DriverIngestResult::HandshakeComplete {
            session_id: 2,
            server_capabilities: NVE_WIRE_CAP_DATAGRAMS,
            datagrams_enabled: false,
        }
    );
    assert!(!d2.uses_datagrams());

    // Helper routing outbound frames from driver -> Room -> both drivers.
    let mut seq = 10u32;
    let mut pump = |room: &mut Room,
                    d1: &mut WebSyncDriver,
                    c1: &mut SyncClient,
                    d2: &mut WebSyncDriver,
                    c2: &mut SyncClient,
                    now_ms: u64| {
        for (sid, drv, cli) in [(s1, &mut *d1, &mut *c1), (s2, &mut *d2, &mut *c2)] {
            let mut rel = Vec::new();
            let mut dgrams = Vec::new();
            drv.tick(cli, now_ms, |act| match act {
                DriverAction::SendReliable(b) => rel.push(b.to_vec()),
                DriverAction::SendDatagram(b) => dgrams.push(b.to_vec()),
                _ => {}
            })
            .expect("tick");
            for raw in rel {
                let wf = NveWireFrameRef::decode(&raw, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("wf");
                match wf.header.kind {
                    NveWireKind::CrdtDelta => {
                        let sf = SyncFrame::from_wire_frame(wf, 16 * 1024 * 1024).expect("sf");
                        room.handle_sync_frame(sid, sf, now_ms).expect("room sync");
                    }
                    NveWireKind::Presence => {
                        let _ = room
                            .handle_presence_bytes(sid, wf.payload, now_ms)
                            .expect("room presence");
                    }
                    _ => {}
                }
            }
            for raw in dgrams {
                let wf = NveWireFrameRef::decode(&raw, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("dg");
                assert!(wf.header.is_datagram());
                assert_eq!(wf.header.kind, NveWireKind::Presence);
                let _ = room
                    .handle_presence_bytes(sid, wf.payload, now_ms)
                    .expect("room dgram");
            }
        }
        let _ = room.flush_presence_tick(now_ms, &mut scratch).expect("tick");
        let mut out = Vec::new();
        let _ = room.drain_all_outbound(&mut out);
        for (sid, pkt) in out {
            seq += 1;
            let (drv, cli) = if sid == s1 {
                (&mut *d1, &mut *c1)
            } else {
                (&mut *d2, &mut *c2)
            };
            match pkt.channel {
                OutboundChannel::ReliableSync => {
                    let wf = NveWireFrame::new(NveWireKind::CrdtDelta, seq, pkt.payload.to_vec())
                        .with_channel(NveWireChannel::StateSync)
                        .encode()
                        .expect("wrap sync");
                    let _ = drv.on_reliable_bytes(&wf, cli, now_ms).expect("rx sync");
                }
                OutboundChannel::ReliablePresence => {
                    let wf = NveWireFrame::new(NveWireKind::Presence, seq, pkt.payload.to_vec())
                        .with_channel(NveWireChannel::Presence)
                        .encode()
                        .expect("wrap rel pres");
                    let _ = drv.on_reliable_bytes(&wf, cli, now_ms).expect("rx pres");
                }
                OutboundChannel::PresenceDatagram => {
                    let wf = NveWireFrame::new(NveWireKind::Presence, seq, pkt.payload.to_vec())
                        .with_channel(NveWireChannel::Presence)
                        .with_datagram(true)
                        .with_xxh64(false)
                        .encode()
                        .expect("wrap dg");
                    if drv.uses_datagrams() {
                        let _ = drv.on_datagram_bytes(&wf, cli, now_ms).expect("rx dg");
                    } else {
                        let _ = drv.on_reliable_bytes(&wf, cli, now_ms).expect("rx ws pres");
                    }
                }
            }
        }
    };

    // Complete JoinRoom / JoinAck exchange.
    pump(&mut room, &mut d1, &mut c1, &mut d2, &mut c2, 1_020);
    assert_eq!(c1.status(), RoomStatus::Connected);
    assert_eq!(c2.status(), RoomStatus::Connected);

    // Peer 1 mutates LWW + moves cursor (emitted as RFC 9221 datagram!).
    c1.set_lww(title_key, &"Live WebTransport".to_owned(), 1_050)
        .expect("set title");
    c1.set_presence_meta(b"alice").expect("meta");
    c1.set_cursor(142.5, 88.25);

    pump(&mut room, &mut d1, &mut c1, &mut d2, &mut c2, 1_060);
    assert_eq!(c2.doc().read_lww_str(title_key), Some("Live WebTransport"));
    let (p1_meta, p1_bytes) = c2.presence().get(PeerId::new(1)).expect("peer 1 presence on peer 2");
    assert_eq!(p1_meta.cursor(), Some((142.5, 88.25)));
    assert_eq!(p1_bytes, b"alice");
}

#[test]
fn webtransport_failure_falls_back_to_websocket_and_backoff_is_bounded_deterministic() {
    let cfg = WebSyncConfig::new("wss://fallback.example/nve-wire")
        .with_webtransport_url("https://fallback.example:4433/nve-wire")
        .with_reconnect_backoff(250, 4_000)
        .with_jitter_seed(0xBEEF);

    let mut d = WebSyncDriver::new(cfg.clone(), BrowserCapabilities::webtransport_and_websocket());
    let mut client = SyncClient::new(RoomId::of("test.fallback"), PeerId::new(1));

    // Attempt 1 selects WebTransport, fails before HelloAck -> falls back to WebSocket!
    assert_eq!(d.begin_connect().unwrap(), ActiveTransportKind::WebTransport);
    let _ = d.on_transport_open(ActiveTransportKind::WebTransport, 1_000).unwrap();
    let delay = d.on_transport_closed(&mut client, 1_050).expect("retry scheduled");
    assert!((125..=250).contains(&delay), "first jittered delay out of [125, 250]: {delay}");

    let mut next_transport = None;
    d.tick(&mut client, 1_050 + delay, |act| {
        if let DriverAction::Connect(tr) = act {
            next_transport = Some(tr);
        }
    })
    .unwrap();
    assert_eq!(
        next_transport,
        Some(ActiveTransportKind::WebSocket),
        "WebTransport handshake failure must fall back to WebSocket"
    );

    // Deterministic backoff check: two identical seeds produce the exact same bounded sequence.
    let mut b1 = ReconnectBackoff::new(250, 4_000, 12345);
    let mut b2 = ReconnectBackoff::new(250, 4_000, 12345);
    for i in 0..10u32 {
        let d1 = b1.next_delay_ms();
        let d2 = b2.next_delay_ms();
        assert_eq!(d1, d2);
        let exp = (250u64 << i.min(20)).min(4_000);
        assert!(d1 >= exp / 2 && d1 <= exp && d1 <= 4_000, "attempt {i}: {d1} vs {exp}");
    }
    b1.reset();
    assert_eq!(b1.attempt(), 0);
}

#[test]
fn heartbeat_visibility_and_pagehide_emit_clean_leave_and_peer_left() {
    let room_id = RoomId::of("test.lifecycle");
    let cfg = WebSyncConfig::new("wss://sync.example/nve-wire").with_heartbeat(5_000, 2_000);
    let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut client = SyncClient::new(room_id, PeerId::new(9));

    let tr = driver.begin_connect().unwrap();
    let _ = driver.on_transport_open(tr, 1_000).unwrap();
    let _ = driver
        .on_reliable_bytes(&build_hello_ack(9, 0), &mut client, 1_010)
        .unwrap();
    // Drain JoinRoom.
    let _ = driver.drain_outbound_sync(&mut client, |_| {}).unwrap();

    // 1. Idle heartbeat Ping fires after 5_000 ms.
    let mut ping_frames = Vec::new();
    driver
        .tick(&mut client, 6_010, |act| {
            if let DriverAction::SendReliable(b) = act {
                ping_frames.push(b.to_vec());
            }
        })
        .unwrap();
    assert_eq!(ping_frames.len(), 1);
    let ping_wf = NveWireFrameRef::decode(&ping_frames[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(ping_wf.header.kind, NveWireKind::Ping);

    // Server Pong keeps connection alive.
    let pong = NveWireFrame::new(NveWireKind::Pong, 2, Vec::new()).encode().unwrap();
    assert_eq!(
        driver.on_reliable_bytes(&pong, &mut client, 6_100).unwrap(),
        DriverIngestResult::ControlPong
    );

    // 2. visibilitychange(hidden=true) clears local cursor immediately; hidden=false sends SyncDigest.
    client.set_cursor(50.0, 60.0);
    let _ = driver.poll_presence_wire(&mut client, 6_150).unwrap();
    let mut vis_frames = Vec::new();
    driver
        .on_visibility_change(true, &mut client, 6_160, |act| {
            if let DriverAction::SendReliable(b) | DriverAction::SendDatagram(b) = act {
                vis_frames.push(b.to_vec());
            }
        })
        .unwrap();
    assert_eq!(vis_frames.len(), 1, "hiding page must flush cleared cursor immediately");
    let cleared_wf = NveWireFrameRef::decode(&vis_frames[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let cleared_pv = PresenceFrameView::from_wire_frame(cleared_wf).unwrap();
    assert!(!cleared_pv.entries().next().unwrap().header.has_cursor());

    // Mark client Connected so SyncDigest queues on return to foreground.
    let join_ack = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            assigned_peer_id: PeerId::new(9),
            authority_mode: nve_sync::AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            version_vector: nve_sync::VersionVector::new(),
        },
    );
    let join_ack_wf = join_ack.to_wire_frame(3).unwrap().encode().unwrap();
    let _ = driver
        .on_reliable_bytes(&join_ack_wf, &mut client, 6_200)
        .unwrap();

    let mut fg_frames = Vec::new();
    driver
        .on_visibility_change(false, &mut client, 6_300, |act| {
            if let DriverAction::SendReliable(b) = act {
                fg_frames.push(b.to_vec());
            }
        })
        .unwrap();
    assert_eq!(fg_frames.len(), 1);
    let digest_wf = NveWireFrameRef::decode(&fg_frames[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let digest_sf = SyncFrame::from_wire_frame(digest_wf, 1024 * 1024).unwrap();
    assert!(matches!(digest_sf.body, SyncBody::SyncDigest { .. }));

    // 3. pagehide flushes reliable PresenceOp::PeerLeft + LeaveRoom + Bye + CloseTransport -> Closed.
    let mut exit_reliable = Vec::new();
    let mut closed_transport = false;
    driver
        .on_pagehide(&mut client, 6_400, |act| match act {
            DriverAction::SendReliable(b) => exit_reliable.push(b.to_vec()),
            DriverAction::CloseTransport => closed_transport = true,
            _ => {}
        })
        .unwrap();
    assert!(closed_transport);
    assert_eq!(driver.phase(), DriverPhase::Closed);
    assert_eq!(exit_reliable.len(), 3, "pagehide must flush PeerLeft + LeaveRoom + Bye");

    let f0 = NveWireFrameRef::decode(&exit_reliable[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(f0.header.kind, NveWireKind::Presence);
    assert!(!f0.header.is_datagram(), "PeerLeft must ride reliable stream");
    let pv0 = PresenceFrameView::from_wire_frame(f0).unwrap();
    assert_eq!(pv0.header.op, PresenceOp::PeerLeft);

    let f1 = NveWireFrameRef::decode(&exit_reliable[1], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let sf1 = SyncFrame::from_wire_frame(f1, 1024 * 1024).unwrap();
    assert!(matches!(sf1.body, SyncBody::LeaveRoom { peer_id } if peer_id == PeerId::new(9)));

    let f2 = NveWireFrameRef::decode(&exit_reliable[2], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(f2.header.kind, NveWireKind::Bye);

    // 4. Heartbeat timeout triggers CloseTransport + Reconnecting on a fresh session.
    let mut d_to = WebSyncDriver::new(
        WebSyncConfig::new("wss://sync.example/nve-wire").with_heartbeat(1_000, 500),
        BrowserCapabilities::websocket_only(),
    );
    let mut c_to = SyncClient::new(room_id, PeerId::new(10));
    let tr_to = d_to.begin_connect().unwrap();
    let _ = d_to.on_transport_open(tr_to, 0).unwrap();
    let _ = d_to
        .on_reliable_bytes(&build_hello_ack(10, 0), &mut c_to, 10)
        .unwrap();
    d_to.tick(&mut c_to, 1_010, |_| {}).unwrap(); // sends Ping
    let mut timed_out = false;
    d_to.tick(&mut c_to, 1_510, |act| {
        if matches!(act, DriverAction::CloseTransport) {
            timed_out = true;
        }
    })
    .unwrap();
    assert!(timed_out);
    assert!(matches!(d_to.phase(), DriverPhase::Reconnecting { .. }));

    // 5. Reject closes driver cleanly.
    let mut d_rej = WebSyncDriver::new(
        WebSyncConfig::new("wss://sync.example/nve-wire"),
        BrowserCapabilities::websocket_only(),
    );
    let mut c_rej = SyncClient::new(room_id, PeerId::new(11));
    let tr_rej = d_rej.begin_connect().unwrap();
    let _ = d_rej.on_transport_open(tr_rej, 0).unwrap();
    let rej_bytes = NveWireFrame::new(
        NveWireKind::Reject,
        1,
        NveWireRejectReason::Unauthorized.encode("bad token"),
    )
    .encode()
    .unwrap();
    let rej_res = d_rej.on_reliable_bytes(&rej_bytes, &mut c_rej, 10).unwrap();
    assert_eq!(
        rej_res,
        DriverIngestResult::HandshakeRejected {
            reason: NveWireRejectReason::Unauthorized,
            detail: "bad token".to_owned(),
        }
    );
    assert_eq!(d_rej.phase(), DriverPhase::Closed);
}

#[test]
fn stream_deframer_handles_arbitrary_chunks_and_enforces_frame_cap() {
    let f1 = NveWireFrame::new(NveWireKind::Ping, 1, b"alpha".to_vec())
        .encode()
        .unwrap();
    let f2 = NveWireFrame::new(NveWireKind::Pong, 2, b"beta-payload".to_vec())
        .encode()
        .unwrap();
    let mut combined = Vec::new();
    combined.extend_from_slice(&f1);
    combined.extend_from_slice(&f2);

    // Feed 1 byte at a time across both frames.
    let mut deframer = WireStreamDeframer::new(1024);
    let mut out = Vec::new();
    for byte in &combined {
        let _ = deframer
            .push_chunk(core::slice::from_ref(byte), |frame| {
                out.push(frame.to_vec());
                Ok(())
            })
            .unwrap();
    }
    assert_eq!(out.len(), 2);
    assert_eq!(out[0], f1);
    assert_eq!(out[1], f2);
    assert_eq!(deframer.buffered_len(), 0);

    // Oversized payload header is rejected immediately BEFORE buffering the body.
    let big = NveWireFrame::new(NveWireKind::CrdtDelta, 3, vec![0u8; 2048])
        .encode()
        .unwrap();
    let err = deframer
        .push_chunk(&big[..16], |_| Ok(()))
        .expect_err("must reject header exceeding max_frame_bytes");
    assert!(matches!(
        err,
        WebSyncError::Wire(nve_wire_core::NveWireError::FrameTooLarge { .. })
    ));
}

#[test]
fn room_driver_adapter_bridges_web_driver_into_dioxus_room_handle() {
    let room_id = RoomId::of("test.web.adapter");
    let key: SyncKey<String> = SyncKey::of("doc.banner");
    let clock = Shared::new(ManualSyncClock::new(2_000));
    let room = RoomHandle::local_client_with_clock(room_id, PeerId::new(1), clock);

    let cfg = WebSyncConfig::new("wss://sync.example/nve-wire");
    let driver = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut adapter = RoomDriverAdapter::new(driver, room.clone());

    let tr = adapter.driver.begin_connect().unwrap();
    let _hello = adapter.driver.on_transport_open(tr, 2_000).unwrap();
    let _ = adapter
        .on_reliable_bytes(&build_hello_ack(1, 0), 2_010)
        .unwrap();
    assert_eq!(room.status(), RoomStatus::Connecting);

    let join_ack = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            assigned_peer_id: PeerId::new(1),
            authority_mode: nve_sync::AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            version_vector: nve_sync::VersionVector::new(),
        },
    )
    .to_wire_frame(2)
    .unwrap()
    .encode()
    .unwrap();
    let _ = adapter.on_reliable_bytes(&join_ack, 2_020).unwrap();
    assert_eq!(room.status(), RoomStatus::Connected);

    // Local write through RoomHandle drains cleanly out of `adapter.tick(...)`.
    room.set_lww(key, &"Bridge Ready".to_owned()).unwrap();
    let mut sent = Vec::new();
    adapter
        .tick(2_050, |act| {
            if let DriverAction::SendReliable(b) = act {
                sent.push(b.to_vec());
            }
        })
        .unwrap();
    assert!(
        sent.iter().any(|raw| {
            NveWireFrameRef::decode(raw, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .ok()
                .and_then(|wf| SyncFrame::from_wire_frame(wf, 1024 * 1024).ok())
                .is_some_and(|sf| matches!(sf.body, SyncBody::SyncDelta { .. }))
        }),
        "expected outbound SyncDelta frame from RoomHandle mutation"
    );
}
