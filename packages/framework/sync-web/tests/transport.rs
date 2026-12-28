//! Exhaustive deterministic tests for `nativeview-sync-web`:
//! 1. Full `NvWireHello` -> `HelloAck` -> `JoinRoom` -> `JoinAck` -> `SyncDelta` + `PresenceFrame`
//!    round-trip against authoritative `nativeview_sync::Room` (WebTransport datagrams + WebSocket fallback).
//! 2. WebTransport pre-handshake failure -> automatic fallback to WebSocket.
//! 3. Exponential + deterministic jitter `ReconnectBackoff` bounds & reset.
//! 4. Idle heartbeat Ping/Pong keepalive and Pong timeout reconnect.
//! 5. `visibilitychange` (cursor clear on hide; `SyncDigest` / fast reconnect on show) and
//!    `pagehide` (synchronous `PresenceOp::PeerLeft` + `LeaveRoom` + `Bye` + `Closed`).
//! 6. `WireStreamDeframer` arbitrary chunk split reassembly + oversized frame pre-alloc rejection.
//! 7. `RoomDriverAdapter` end-to-end integration with `nativeview_sync_view::RoomHandle`.

use nativeview_sync::{
    ManualSyncRandom, OutboundChannel, PeerId, PresenceFrameView, PresenceOp, PresenceTickScratch,
    Room, RoomConfig, RoomId, RoomStatus, SessionId, StateKey, SyncBody, SyncClient, SyncFrame,
    SyncKey,
};
use nativeview_sync_view::{ManualSyncClock, RoomHandle, Shared};
use nativeview_sync_web::{
    ActiveTransportKind, BrowserCapabilities, DriverAction, DriverIngestResult, DriverPhase,
    ReconnectBackoff, RoomDriverAdapter, WebSyncConfig, WebSyncDriver, WebSyncError,
    WireStreamDeframer,
};
use nativeview_wire_core::{
    DEFAULT_MAX_WIRE_FRAME_BYTES, DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_DATAGRAMS,
    NvWireChannel, NvWireFrame, NvWireFrameRef, NvWireHello, NvWireHelloAck, NvWireKind,
    NvWireRejectReason, WireSessionId,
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
fn end_to_end_wire_driver_and_authoritative_room_sync_and_presence_datagrams() {
    let room_id = RoomId::of("test.web.e2e");
    let title_key = StateKey::of("doc.title");
    let mut room = Room::new(RoomConfig::new(room_id), &ManualSyncRandom::new(1)).expect("room");
    let mut scratch = PresenceTickScratch::with_capacity(16);

    let cfg = WebSyncConfig::new("wss://sync.example/nativeview-wire")
        .with_webtransport_url("https://sync.example:4433/nativeview-wire")
        .with_bearer_token("secret-bearer");

    let mut d1 = WebSyncDriver::new(
        cfg.clone(),
        BrowserCapabilities::webtransport_and_websocket(),
    );
    let mut c1 = SyncClient::with_peer_id(room_id, PeerId::new(1));
    let mut d2 = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut c2 = SyncClient::with_peer_id(room_id, PeerId::new(2));

    let s1 = SessionId::new(1).expect("s1");
    let s2 = SessionId::new(2).expect("s2");

    // 1. Handshake peer 1 (WebTransport + RFC 9221 datagrams) and peer 2 (WebSocket fallback).
    let t1 = d1.begin_connect().expect("t1");
    let t2 = d2.begin_connect().expect("t2");
    assert_eq!(t1, ActiveTransportKind::WebTransport);
    assert_eq!(t2, ActiveTransportKind::WebSocket);

    let h1 = d1.on_transport_open(t1, 1_000).expect("h1");
    let h1_ref = NvWireFrameRef::decode(&h1, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("decode h1");
    assert_eq!(h1_ref.header.kind, NvWireKind::Hello);
    let h1_body = NvWireHello::decode(h1_ref.payload).expect("hello body");
    assert_eq!(h1_body.bearer_token, "secret-bearer");

    let _h2 = d2.on_transport_open(t2, 1_000).expect("h2");

    let ack1 = d1
        .on_reliable_bytes(&build_hello_ack(1, NV_WIRE_CAP_DATAGRAMS), &mut c1, 1_010)
        .expect("ack1");
    assert_eq!(
        ack1,
        DriverIngestResult::HandshakeComplete {
            session_id: 1,
            server_capabilities: NV_WIRE_CAP_DATAGRAMS,
            datagrams_enabled: true,
        }
    );
    assert!(d1.uses_datagrams());

    let ack2 = d2
        .on_reliable_bytes(&build_hello_ack(2, NV_WIRE_CAP_DATAGRAMS), &mut c2, 1_010)
        .expect("ack2");
    assert_eq!(
        ack2,
        DriverIngestResult::HandshakeComplete {
            session_id: 2,
            server_capabilities: NV_WIRE_CAP_DATAGRAMS,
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
                let wf = NvWireFrameRef::decode(&raw, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("wf");
                match wf.header.kind {
                    NvWireKind::CrdtDelta => {
                        let sf = SyncFrame::from_wire_frame(wf, 16 * 1024 * 1024).expect("sf");
                        room.handle_sync_frame(sid, sf, now_ms).expect("room sync");
                    }
                    NvWireKind::Presence => {
                        let _ = room
                            .handle_presence_bytes(sid, wf.payload, now_ms)
                            .expect("room presence");
                    }
                    _ => {}
                }
            }
            for raw in dgrams {
                let wf = NvWireFrameRef::decode(&raw, DEFAULT_MAX_WIRE_FRAME_BYTES).expect("dg");
                assert!(wf.header.is_datagram());
                assert_eq!(wf.header.kind, NvWireKind::Presence);
                let _ = room
                    .handle_presence_bytes(sid, wf.payload, now_ms)
                    .expect("room dgram");
            }
        }
        let _ = room
            .flush_presence_tick(now_ms, &mut scratch)
            .expect("tick");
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
                    let wf = NvWireFrame::new(NvWireKind::CrdtDelta, seq, pkt.payload.to_vec())
                        .with_channel(NvWireChannel::StateSync)
                        .encode()
                        .expect("wrap sync");
                    let _ = drv.on_reliable_bytes(&wf, cli, now_ms).expect("rx sync");
                }
                OutboundChannel::ReliablePresence => {
                    let wf = NvWireFrame::new(NvWireKind::Presence, seq, pkt.payload.to_vec())
                        .with_channel(NvWireChannel::Presence)
                        .encode()
                        .expect("wrap rel pres");
                    let _ = drv.on_reliable_bytes(&wf, cli, now_ms).expect("rx pres");
                }
                OutboundChannel::PresenceDatagram => {
                    let wf = NvWireFrame::new(NvWireKind::Presence, seq, pkt.payload.to_vec())
                        .with_channel(NvWireChannel::Presence)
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
    let (p1_meta, p1_bytes) = c2
        .presence()
        .get(PeerId::new(1))
        .expect("peer 1 presence on peer 2");
    assert_eq!(p1_meta.cursor(), Some((142.5, 88.25)));
    assert_eq!(p1_bytes, b"alice");
}

#[test]
fn webtransport_failure_falls_back_to_websocket_and_backoff_is_bounded_deterministic() {
    let cfg = WebSyncConfig::new("wss://fallback.example/nativeview-wire")
        .with_webtransport_url("https://fallback.example:4433/nativeview-wire")
        .with_reconnect_backoff(250, 4_000)
        .with_jitter_seed(0xBEEF);

    let mut d = WebSyncDriver::new(
        cfg.clone(),
        BrowserCapabilities::webtransport_and_websocket(),
    );
    let mut client = SyncClient::with_peer_id(RoomId::of("test.fallback"), PeerId::new(1));

    // Attempt 1 selects WebTransport, fails before HelloAck -> falls back to WebSocket!
    assert_eq!(
        d.begin_connect().unwrap(),
        ActiveTransportKind::WebTransport
    );
    let _ = d
        .on_transport_open(ActiveTransportKind::WebTransport, 1_000)
        .unwrap();
    let delay = d
        .on_transport_closed(&mut client, 1_050)
        .expect("retry scheduled");
    assert!(
        (125..=250).contains(&delay),
        "first jittered delay out of [125, 250]: {delay}"
    );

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
        assert!(
            d1 >= exp / 2 && d1 <= exp && d1 <= 4_000,
            "attempt {i}: {d1} vs {exp}"
        );
    }
    b1.reset();
    assert_eq!(b1.attempt(), 0);
}

#[test]
fn heartbeat_visibility_and_pagehide_emit_clean_leave_and_peer_left() {
    let room_id = RoomId::of("test.lifecycle");
    let cfg = WebSyncConfig::new("wss://sync.example/nativeview-wire").with_heartbeat(5_000, 2_000);
    let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut client = SyncClient::with_peer_id(room_id, PeerId::new(9));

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
    let ping_wf = NvWireFrameRef::decode(&ping_frames[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(ping_wf.header.kind, NvWireKind::Ping);

    // Server Pong keeps connection alive.
    let pong = NvWireFrame::new(NvWireKind::Pong, 2, Vec::new())
        .encode()
        .unwrap();
    assert_eq!(
        driver.on_reliable_bytes(&pong, &mut client, 6_100).unwrap(),
        DriverIngestResult::ControlPong
    );

    // Complete JoinAck so client enters Connected and presence updates are permitted.
    let join_ack = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            role: nativeview_sync::PeerRole::CrdtPeer,
            authority_mode: nativeview_sync::AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            seen: 0,
            acked: 0,
            behind: Vec::new(),
            takes_over: false,
        },
    );
    let join_ack_wf = join_ack.to_wire_frame(3).unwrap().encode().unwrap();
    let _ = driver
        .on_reliable_bytes(&join_ack_wf, &mut client, 6_120)
        .unwrap();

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
    assert_eq!(
        vis_frames.len(),
        1,
        "hiding page must flush cleared cursor immediately"
    );
    let cleared_wf = NvWireFrameRef::decode(&vis_frames[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let cleared_pv = PresenceFrameView::from_wire_frame(cleared_wf).unwrap();
    assert!(!cleared_pv.entries().next().unwrap().header.has_cursor());

    let mut fg_frames = Vec::new();
    driver
        .on_visibility_change(false, &mut client, 6_300, |act| {
            if let DriverAction::SendReliable(b) = act {
                fg_frames.push(b.to_vec());
            }
        })
        .unwrap();
    assert_eq!(fg_frames.len(), 1);
    let digest_wf = NvWireFrameRef::decode(&fg_frames[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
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
    assert_eq!(
        exit_reliable.len(),
        3,
        "pagehide must flush PeerLeft + LeaveRoom + Bye"
    );

    let f0 = NvWireFrameRef::decode(&exit_reliable[0], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(f0.header.kind, NvWireKind::Presence);
    assert!(
        !f0.header.is_datagram(),
        "PeerLeft must ride reliable stream"
    );
    let pv0 = PresenceFrameView::from_wire_frame(f0).unwrap();
    assert_eq!(pv0.header.op, PresenceOp::PeerLeft);

    let f1 = NvWireFrameRef::decode(&exit_reliable[1], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    let sf1 = SyncFrame::from_wire_frame(f1, 1024 * 1024).unwrap();
    assert!(matches!(sf1.body, SyncBody::LeaveRoom { peer_id } if peer_id == PeerId::new(9)));

    let f2 = NvWireFrameRef::decode(&exit_reliable[2], DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
    assert_eq!(f2.header.kind, NvWireKind::Bye);

    // 4. Heartbeat timeout triggers CloseTransport + Reconnecting on a fresh session.
    let mut d_to = WebSyncDriver::new(
        WebSyncConfig::new("wss://sync.example/nativeview-wire").with_heartbeat(1_000, 500),
        BrowserCapabilities::websocket_only(),
    );
    let mut c_to = SyncClient::with_peer_id(room_id, PeerId::new(10));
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
        WebSyncConfig::new("wss://sync.example/nativeview-wire"),
        BrowserCapabilities::websocket_only(),
    );
    let mut c_rej = SyncClient::with_peer_id(room_id, PeerId::new(11));
    let tr_rej = d_rej.begin_connect().unwrap();
    let _ = d_rej.on_transport_open(tr_rej, 0).unwrap();
    let rej_bytes = NvWireFrame::new(
        NvWireKind::Reject,
        1,
        NvWireRejectReason::Unauthorized.encode("bad token"),
    )
    .encode()
    .unwrap();
    let rej_res = d_rej.on_reliable_bytes(&rej_bytes, &mut c_rej, 10).unwrap();
    assert_eq!(
        rej_res,
        DriverIngestResult::HandshakeRejected {
            reason: NvWireRejectReason::Unauthorized,
            detail: "bad token".to_owned(),
        }
    );
    assert_eq!(d_rej.phase(), DriverPhase::Closed);
}

#[test]
fn stream_deframer_handles_arbitrary_chunks_and_enforces_frame_cap() {
    let f1 = NvWireFrame::new(NvWireKind::Ping, 1, b"alpha".to_vec())
        .encode()
        .unwrap();
    let f2 = NvWireFrame::new(NvWireKind::Pong, 2, b"beta-payload".to_vec())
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
    let big = NvWireFrame::new(NvWireKind::CrdtDelta, 3, vec![0u8; 2048])
        .encode()
        .unwrap();
    let err = deframer
        .push_chunk(&big[..16], |_| Ok(()))
        .expect_err("must reject header exceeding max_frame_bytes");
    assert!(matches!(
        err,
        WebSyncError::Wire(nativeview_wire_core::NvWireError::FrameTooLarge { .. })
    ));
}

#[test]
fn room_driver_adapter_bridges_web_driver_into_room_handle() {
    let room_id = RoomId::of("test.web.adapter");
    let key: SyncKey<String> = SyncKey::of("doc.banner");
    let clock = Shared::new(ManualSyncClock::new(2_000));
    let room = RoomHandle::from_client_with_clock(
        SyncClient::with_peer_id(room_id, PeerId::new(1)),
        clock,
    );

    let cfg = WebSyncConfig::new("wss://sync.example/nativeview-wire");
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
            role: nativeview_sync::PeerRole::CrdtPeer,
            authority_mode: nativeview_sync::AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            seen: 0,
            acked: 0,
            behind: Vec::new(),
            takes_over: false,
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
            NvWireFrameRef::decode(raw, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .ok()
                .and_then(|wf| SyncFrame::from_wire_frame(wf, 1024 * 1024).ok())
                .is_some_and(|sf| matches!(sf.body, SyncBody::SyncDelta { .. }))
        }),
        "expected outbound SyncDelta frame from RoomHandle mutation"
    );
}

#[test]
fn review_regressions_deframer_validation_timeouts_and_presence_gating() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use nativeview_sync::{
        PRESENCE_SINGLE_UPDATE_BUF_LEN, PresenceEntryRef, encode_single_presence_into,
    };

    // P1-1a: Slow-path coalesced multi-frame chunk after a partial carry whose total length
    // exceeds `max_frame_bytes` MUST succeed cleanly without spurious `FrameTooLarge`.
    let mut deframer = WireStreamDeframer::new(256);
    let mut frames = Vec::new();
    let mut wire_stream = Vec::new();
    for seq in 1..=8u32 {
        let f = NvWireFrame::new(NvWireKind::Ping, seq, vec![seq as u8; 100])
            .encode()
            .unwrap();
        wire_stream.extend_from_slice(&f);
        frames.push(f);
    }
    assert!(wire_stream.len() > 256 + 24);
    let mut emitted = Vec::new();
    // Carry first 5 bytes of frame 1 (partial header), then push the entire remaining stream
    // (~990 bytes > max_frame_bytes=256) in a single chunk!
    assert_eq!(
        deframer
            .push_chunk(&wire_stream[..5], |f| {
                emitted.push(f.to_vec());
                Ok(())
            })
            .unwrap(),
        0
    );
    assert_eq!(deframer.buffered_len(), 5);
    assert_eq!(
        deframer
            .push_chunk(&wire_stream[5..], |f| {
                emitted.push(f.to_vec());
                Ok(())
            })
            .unwrap(),
        8
    );
    assert_eq!(emitted, frames);
    assert_eq!(deframer.buffered_len(), 0);

    // P1-1b: Hostile oversized header split across chunks (4B carry + 12B header + 1 MiB junk)
    // is rejected IMMEDIATELY at 16B header validation without buffering the 1 MiB body.
    let mut hostile = Vec::with_capacity(16 + 1024 * 1024);
    hostile.extend_from_slice(b"NW");
    hostile.push(2);
    hostile.push(NvWireChannel::StateSync as u8);
    hostile.push(NvWireKind::CrdtDelta as u8);
    hostile.push(0);
    hostile.extend_from_slice(&[0, 0]);
    hostile.extend_from_slice(&1u32.to_le_bytes());
    hostile.extend_from_slice(&(1024u32 * 1024u32).to_le_bytes());
    hostile.resize(16 + 1024 * 1024, 0xAA);
    assert_eq!(deframer.push_chunk(&hostile[..4], |_| Ok(())).unwrap(), 0);
    let err = deframer
        .push_chunk(&hostile[4..], |_| Ok(()))
        .expect_err("must reject oversized header immediately");
    assert!(matches!(
        err,
        WebSyncError::Wire(nativeview_wire_core::NvWireError::FrameTooLarge { .. })
    ));
    assert_eq!(
        deframer.buffered_len(),
        16,
        "must not copy payload bytes beyond the 16-byte header"
    );

    // P1-2 & P2-2 & P2-5: Connecting/Handshaking timeout triggers CloseTransport + WT -> WS
    // fallback; runtime `has_dgrams = false` disables datagrams; pagehide in Connecting closes.
    let room_id = RoomId::of("test.web.review_regressions");
    let cfg = WebSyncConfig::new("wss://sync.example/nativeview-wire")
        .with_webtransport_url("https://sync.example:4433/nativeview-wire")
        .with_handshake_timeout_ms(500)
        .with_reconnect_backoff(100, 1_000);
    let mut d = WebSyncDriver::new(
        cfg.clone(),
        BrowserCapabilities::webtransport_and_websocket(),
    );
    let mut c = SyncClient::with_peer_id(room_id, PeerId::new(1));
    assert_eq!(
        d.begin_connect().unwrap(),
        ActiveTransportKind::WebTransport
    );
    // Start Connecting timer at t=1000, expire at t=1500 -> CloseTransport + Reconnecting + WS fallback!
    let mut closed = false;
    d.tick(&mut c, 1_000, |act| {
        if matches!(act, DriverAction::CloseTransport) {
            closed = true;
        }
    })
    .unwrap();
    assert!(!closed);
    d.tick(&mut c, 1_500, |act| {
        if matches!(act, DriverAction::CloseTransport) {
            closed = true;
        }
    })
    .unwrap();
    assert!(closed, "stalled Connecting must emit CloseTransport");
    assert!(matches!(d.phase(), DriverPhase::Reconnecting { .. }));
    assert_eq!(c.status(), RoomStatus::Offline);
    let mut fallback = None;
    d.tick(&mut c, 2_000, |act| {
        if let DriverAction::Connect(tr) = act {
            fallback = Some(tr);
        }
    })
    .unwrap();
    assert_eq!(fallback, Some(ActiveTransportKind::WebSocket));

    // P2-5: on_pagehide during Connecting emits CloseTransport and enters Closed.
    let mut closed_on_pagehide = false;
    d.on_pagehide(&mut c, 2_010, |act| {
        if matches!(act, DriverAction::CloseTransport) {
            closed_on_pagehide = true;
        }
    })
    .unwrap();
    assert!(closed_on_pagehide);
    assert_eq!(d.phase(), DriverPhase::Closed);

    // P2-2: Runtime WebTransport `has_dgrams = false` disables `uses_datagrams()`.
    let mut d_nodg = WebSyncDriver::new(
        cfg.clone(),
        BrowserCapabilities::webtransport_and_websocket(),
    );
    let mut c_nodg = SyncClient::with_peer_id(room_id, PeerId::new(2));
    assert_eq!(
        d_nodg.begin_connect().unwrap(),
        ActiveTransportKind::WebTransport
    );
    let _ = d_nodg
        .on_transport_open_with_datagrams(ActiveTransportKind::WebTransport, false, 100)
        .unwrap();
    let res = d_nodg
        .on_reliable_bytes(&build_hello_ack(2, NV_WIRE_CAP_DATAGRAMS), &mut c_nodg, 110)
        .unwrap();
    assert_eq!(
        res,
        DriverIngestResult::HandshakeComplete {
            session_id: 2,
            server_capabilities: NV_WIRE_CAP_DATAGRAMS,
            datagrams_enabled: false,
        }
    );
    assert!(!d_nodg.uses_datagrams());

    // P1-5 & P1-6: Phase/channel/HelloAck validation + presence gated until JoinAck + re-announce!
    let mut d5 = WebSyncDriver::new(
        cfg.clone(),
        BrowserCapabilities::webtransport_and_websocket(),
    );
    let mut c5 = SyncClient::with_peer_id(room_id, PeerId::new(5));
    let tr5 = d5.begin_connect().unwrap();
    let _ = d5.on_transport_open(tr5, 1_000).unwrap();

    // Pre-handshake CrdtDelta & Presence datagram MUST be rejected.
    let sample_sync = SyncFrame::new(
        room_id,
        SyncBody::SyncAck {
            peer_id: PeerId::new(5),
            acked_seq: 0,
        },
    )
    .to_wire_frame(1)
    .unwrap()
    .encode()
    .unwrap();
    assert!(d5.on_reliable_bytes(&sample_sync, &mut c5, 1_005).is_err());

    let mut p_payload = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let p_entry = PresenceEntryRef::new(PeerId::new(6), 1, Some((1.0, 2.0)), false, b"p6").unwrap();
    let p_len =
        encode_single_presence_into(room_id, PresenceOp::Update, 1_005, p_entry, &mut p_payload)
            .unwrap();
    let dg_frame = NvWireFrame::new(NvWireKind::Presence, 2, p_payload[..p_len].to_vec())
        .with_channel(NvWireChannel::Presence)
        .with_datagram(true)
        .with_xxh64(false)
        .encode()
        .unwrap();
    assert!(d5.on_datagram_bytes(&dg_frame, &mut c5, 1_005).is_err());

    // HelloAck with session_id == 0 or wrong schema_version MUST be rejected.
    let bad_sid = build_hello_ack(0, NV_WIRE_CAP_DATAGRAMS);
    assert!(d5.on_reliable_bytes(&bad_sid, &mut c5, 1_006).is_err());
    let bad_schema = NvWireFrame::new(
        NvWireKind::HelloAck,
        1,
        NvWireHelloAck {
            session_id: WireSessionId(5),
            schema_version: 99,
            server_capabilities: 0,
        }
        .encode()
        .to_vec(),
    )
    .encode()
    .unwrap();
    assert!(d5.on_reliable_bytes(&bad_schema, &mut c5, 1_007).is_err());

    // Wrong channel (HelloAck sent on StateSync channel) MUST be rejected.
    let wrong_ch = NvWireFrame::new(
        NvWireKind::HelloAck,
        1,
        NvWireHelloAck {
            session_id: WireSessionId(5),
            schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
            server_capabilities: 0,
        }
        .encode()
        .to_vec(),
    )
    .with_channel(NvWireChannel::StateSync)
    .encode()
    .unwrap();
    assert!(d5.on_reliable_bytes(&wrong_ch, &mut c5, 1_008).is_err());

    // Valid HelloAck transitions to Ready, duplicate HelloAck in Ready MUST be rejected.
    let _ = d5
        .on_reliable_bytes(&build_hello_ack(5, NV_WIRE_CAP_DATAGRAMS), &mut c5, 1_010)
        .unwrap();
    assert!(
        d5.on_reliable_bytes(&build_hello_ack(5, NV_WIRE_CAP_DATAGRAMS), &mut c5, 1_011)
            .is_err()
    );

    // Datagram lane MUST reject a Presence frame lacking `NV_WIRE_FLAG_DATAGRAM`.
    let non_dg_presence = NvWireFrame::new(NvWireKind::Presence, 3, p_payload[..p_len].to_vec())
        .with_channel(NvWireChannel::Presence)
        .encode()
        .unwrap();
    assert!(
        d5.on_datagram_bytes(&non_dg_presence, &mut c5, 1_012)
            .is_err()
    );

    // P1-6: Before JoinAck (`status == Connecting`), normal PresenceOp::Update is gated (`None`).
    c5.set_presence_meta(b"alice").unwrap();
    c5.set_cursor(12.0, 34.0);
    assert!(
        d5.poll_presence_wire(&mut c5, 1_020).unwrap().is_none(),
        "must not emit PresenceOp::Update before RoomStatus::Connected"
    );

    // After JoinAck -> Connected, presence immediately re-announces!
    let join_ack = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            role: nativeview_sync::PeerRole::CrdtPeer,
            authority_mode: nativeview_sync::AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            seen: 0,
            acked: 0,
            behind: Vec::new(),
            takes_over: false,
        },
    )
    .to_wire_frame(4)
    .unwrap()
    .encode()
    .unwrap();
    let _ = d5.on_reliable_bytes(&join_ack, &mut c5, 1_025).unwrap();
    assert_eq!(c5.status(), RoomStatus::Connected);
    let polled = d5.poll_presence_wire(&mut c5, 1_030).unwrap();
    assert!(
        polled.is_some(),
        "JoinAck must re-announce buffered presence"
    );

    // P1-4: Unexpected `on_transport_closed` transitions client to Offline and clears presence.
    let _ = d5.on_datagram_bytes(&dg_frame, &mut c5, 1_035).unwrap();
    assert_eq!(c5.presence().active_count(), 1);
    let _ = d5.on_transport_closed(&mut c5, 1_040).unwrap();
    assert_eq!(c5.status(), RoomStatus::Offline);
    assert_eq!(c5.presence().active_count(), 0);

    // P1-5: Post-Closed frames MUST be rejected and NEVER resurrect Closed.
    d5.on_pagehide(&mut c5, 1_050, |_| {}).unwrap();
    assert_eq!(d5.phase(), DriverPhase::Closed);
    assert!(
        d5.on_reliable_bytes(&build_hello_ack(5, 0), &mut c5, 1_060)
            .is_err()
    );
    assert!(d5.on_reliable_bytes(&sample_sync, &mut c5, 1_061).is_err());
    assert!(d5.on_datagram_bytes(&dg_frame, &mut c5, 1_062).is_err());
    assert_eq!(d5.phase(), DriverPhase::Closed);

    // P1-3 & P1-7: Idle `RoomDriverAdapter::tick` triggers 0 UI wakes; `on_visibility_change(true)`
    // clears BOTH `LocalPresenceState` (`presence.all()`) and `SyncClient::throttler`.
    let clock = Shared::new(ManualSyncClock::new(5_000));
    let room_h = RoomHandle::from_client_with_clock(
        SyncClient::with_peer_id(room_id, PeerId::new(7)),
        clock,
    );
    let mut adapter = RoomDriverAdapter::new(
        WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only()),
        room_h.clone(),
    );
    let tr = adapter.driver.begin_connect().unwrap();
    let _ = adapter.driver.on_transport_open(tr, 5_000).unwrap();
    let _ = adapter
        .on_reliable_bytes(&build_hello_ack(7, 0), 5_005)
        .unwrap();
    let ja7 = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            role: nativeview_sync::PeerRole::CrdtPeer,
            authority_mode: nativeview_sync::AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            seen: 0,
            acked: 0,
            behind: Vec::new(),
            takes_over: false,
        },
    )
    .to_wire_frame(2)
    .unwrap()
    .encode()
    .unwrap();
    let _ = adapter.on_reliable_bytes(&ja7, 5_010).unwrap();
    adapter.tick(5_015, |_| {}).unwrap();

    let wakes = Shared::new(AtomicUsize::new(0));
    let wakes_cb = Shared::clone(&wakes);
    let _tok = room_h.set_ui_wake_callback(Shared::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));
    for step in 0..30u64 {
        adapter.tick(5_020 + step * 33, |_| {}).unwrap();
    }
    assert_eq!(
        wakes.load(Ordering::Relaxed),
        0,
        "idle RoomDriverAdapter::tick must trigger 0 UI wakeups"
    );

    room_h.set_local_meta(&"local".to_owned()).unwrap();
    room_h.set_local_cursor(10.0, 20.0);
    assert_eq!(
        room_h.all_presence::<String>()[0].cursor,
        Some((10.0, 20.0))
    );
    adapter.on_visibility_change(true, 6_500, |_| {}).unwrap();
    assert_eq!(
        room_h.all_presence::<String>()[0].cursor,
        None,
        "on_visibility_change(true) must clear LocalPresenceState cursor too"
    );
}

#[test]
fn manual_go_offline_pauses_reconnect_and_reconnect_triggers_digest_catchup() {
    let room_id = RoomId::of("test.web.manual_offline");
    let cfg = WebSyncConfig::new("wss://sync.example/wire");
    let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
    let mut client = SyncClient::with_peer_id(room_id, PeerId::new(1));

    let tr = driver.begin_connect().unwrap();
    let _hello = driver.on_transport_open(tr, 1_000).unwrap();
    let _ = driver
        .on_reliable_bytes(&build_hello_ack(1, 0), &mut client, 1_010)
        .unwrap();
    let join_ack = SyncFrame::new(
        room_id,
        SyncBody::JoinAck {
            role: nativeview_sync::PeerRole::CrdtPeer,
            authority_mode: nativeview_sync::AuthorityMode::CrdtPeer,
            presence_hz: 30,
            max_presence_bytes: 256,
            room_epoch: 1,
            seen: 0,
            acked: 0,
            behind: Vec::new(),
            takes_over: false,
        },
    )
    .to_wire_frame(2)
    .unwrap()
    .encode()
    .unwrap();
    let _ = driver
        .on_reliable_bytes(&join_ack, &mut client, 1_020)
        .unwrap();
    assert_eq!(client.status(), RoomStatus::Connected);
    assert!(!driver.is_offline());

    // Enter manual offline mode: status becomes Offline, driver pauses auto-reconnect.
    assert!(driver.go_offline(&mut client));
    assert!(driver.is_offline());
    assert_eq!(driver.phase(), DriverPhase::Disconnected);
    assert_eq!(client.status(), RoomStatus::Offline);
    assert!(!driver.go_offline(&mut client));

    // Ticking while manually offline emits zero reconnect actions.
    let mut actions = 0usize;
    driver
        .tick(&mut client, 50_000, |_| {
            actions += 1;
        })
        .unwrap();
    assert_eq!(actions, 0);

    // Local CRDT write while offline queues delta for later anti-entropy sync.
    let key = SyncKey::<String>::of("studio.workspace.title");
    client
        .set_lww(key.state_key(), &"Edited Offline".to_owned(), 50_050)
        .unwrap();

    // Stale transport close callback arriving while manually offline MUST NOT resume Reconnecting!
    assert_eq!(driver.on_transport_closed(&mut client, 50_060), None);
    assert_eq!(driver.phase(), DriverPhase::Disconnected);
    assert!(driver.is_offline());

    // Explicit reconnect opens transport and triggers `on_reconnect()` (JoinRoom + SyncDigest) on HelloAck.
    let next_tr = driver.reconnect(&mut client, 51_000).unwrap();
    assert_eq!(next_tr, ActiveTransportKind::WebSocket);
    assert!(!driver.is_offline());
    let _hello2 = driver.on_transport_open(next_tr, 51_010).unwrap();
    let _ = driver
        .on_reliable_bytes(&build_hello_ack(2, 0), &mut client, 51_020)
        .unwrap();
    let mut out_frames = Vec::new();
    driver
        .drain_outbound_sync(&mut client, |bytes| out_frames.push(bytes.to_vec()))
        .unwrap();
    assert!(
        out_frames.iter().any(|raw| {
            NvWireFrameRef::decode(raw, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .ok()
                .and_then(|wf| SyncFrame::from_wire_frame(wf, 1024 * 1024).ok())
                .is_some_and(|sf| matches!(sf.body, SyncBody::JoinRoom { .. }))
        }),
        "reconnect must emit JoinRoom carrying version vector for anti-entropy catch-up"
    );

    // Calling reconnect while active/Connecting resets client/heartbeat cleanly, and a synchronous
    // transport-open failure routed through `on_transport_closed` transitions cleanly to Reconnecting.
    let _ = driver
        .on_reliable_bytes(&join_ack, &mut client, 51_030)
        .unwrap();
    assert_eq!(client.status(), RoomStatus::Connected);
    let tr_again = driver.reconnect(&mut client, 52_000).unwrap();
    assert_eq!(tr_again, ActiveTransportKind::WebSocket);
    assert_eq!(client.status(), RoomStatus::Offline);
    assert!(matches!(driver.phase(), DriverPhase::Connecting { .. }));
    let retry_delay = driver
        .on_transport_closed(&mut client, 52_000)
        .expect("synchronous open failure must schedule backoff retry");
    assert!(retry_delay > 0);
    assert!(matches!(driver.phase(), DriverPhase::Reconnecting { .. }));
}
