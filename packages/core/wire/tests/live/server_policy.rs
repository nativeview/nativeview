use super::*;

#[tokio::test]
async fn server_clamps_max_frame_bytes_and_enforces_custom_token_verifier_and_peer_events() {
    let mut cfg_small = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        "",
    )
    .with_token_verifier(Arc::new(|tok: &str| tok.starts_with("dyn_")));
    cfg_small.max_frame_bytes = 64; // below MIN_WIRE_FRAME_BYTES -> clamped to 1024
    let server = NvWireServer::bind_async(cfg_small)
        .await
        .expect("bind server with custom token verifier");
    assert_eq!(server.max_frame_bytes(), nativeview_wire::MIN_WIRE_FRAME_BYTES);

    let mut cfg_huge = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        "static-tok",
    );
    cfg_huge.max_frame_bytes = usize::MAX;
    let server_huge = NvWireServer::bind_async(cfg_huge)
        .await
        .expect("bind huge");
    assert_eq!(server_huge.max_frame_bytes(), nativeview_wire::MAX_WIRE_FRAME_BYTES);
    server_huge.shutdown();

    let mut peer_events = server.take_peer_events().expect("take peer events once");
    assert!(server.take_peer_events().is_none(), "second take must return None");

    // Rejected token fails handshake.
    let bad_cfg = NvWireClientConfig::new("wrong_tok", "bad")
        .with_cert_sha256(server.cert_sha256());
    let bad_res = NvWireClient::connect_quic(server.quic_addr(), &bad_cfg).await;
    assert!(matches!(bad_res, Err(NvWireTransportError::Auth(_))));

    // Accepted dynamic token connects, negotiates dedicated stream 1, and emits PeerConnected -> Frame -> PeerDisconnected.
    let good_cfg = NvWireClientConfig::new("dyn_alice", "good")
        .with_cert_sha256(server.cert_sha256());
    let client = NvWireClient::connect_quic(server.quic_addr(), &good_cfg)
        .await
        .expect("connect quic with dynamic token");
    assert!(client.has_dedicated_rpc_stream());
    let lane = client.take_rpc_lane().expect("rpc lane");
    assert_eq!(lane.initial_epoch, 1);

    let ev1 = tokio::time::timeout(Duration::from_secs(2), peer_events.recv())
        .await
        .expect("connected timeout")
        .expect("connected event");
    let sid = match ev1 {
        nativeview_wire::NvWirePeerEvent::PeerConnected {
            session_id,
            transport,
            bearer_token,
            ..
        } => {
            assert_eq!(transport, NvWireTransportKind::Quic);
            assert_eq!(bearer_token, "dyn_alice");
            session_id
        }
        other => unreachable!("expected PeerConnected, got {other:?}"),
    };

    let rpc_frame = NvWireFrame::new(NvWireKind::Rpc, 1, b"ping".to_vec())
        .with_channel(NvWireChannel::Rpc);
    lane.sender
        .send(1, bytes::Bytes::from(rpc_frame.encode().expect("enc")))
        .await
        .expect("send rpc");

    let ev2 = tokio::time::timeout(Duration::from_secs(2), peer_events.recv())
        .await
        .expect("frame timeout")
        .expect("frame event");
    match ev2 {
        nativeview_wire::NvWirePeerEvent::Frame { session_id, frame } => {
            assert_eq!(session_id, sid);
            assert_eq!(frame.channel, NvWireChannel::Rpc);
            assert_eq!(frame.payload, b"ping");
        }
        other => unreachable!("expected Frame, got {other:?}"),
    }

    client.close_graceful(Duration::from_millis(200)).await;
    let ev3 = tokio::time::timeout(Duration::from_secs(2), peer_events.recv())
        .await
        .expect("disconnect timeout")
        .expect("disconnect event");
    assert!(matches!(
        ev3,
        nativeview_wire::NvWirePeerEvent::PeerDisconnected { session_id } if session_id == sid
    ));

    server.shutdown();
}

#[tokio::test]
async fn webtransport_connect_enforces_ws_upgrade_policy_and_clamps_invalid_reject_status() {
    use nativeview_wire::{ws_http, WsUpgradeDecision, WsUpgradePolicy};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct TestUpgradePolicy;
    impl WsUpgradePolicy for TestUpgradePolicy {
        fn check_upgrade(&self, uri: &str, headers: &ws_http::HeaderMap) -> WsUpgradeDecision {
            if uri.contains("/blocked") {
                return WsUpgradeDecision::Reject {
                    status: 403,
                    reason: "blocked path".to_owned(),
                };
            }
            if headers
                .get("origin")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|o| o == "https://evil.example")
            {
                // Intentionally return invalid non-4xx/5xx status 200 to prove server clamps to 403.
                return WsUpgradeDecision::Reject {
                    status: 200,
                    reason: "disallowed origin".to_owned(),
                };
            }
            WsUpgradeDecision::Accept(None)
        }
    }

    let token = generate_bearer_token();
    let cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    )
    .with_ws_upgrade_policy(Arc::new(TestUpgradePolicy));
    let server = NvWireServer::bind_async(cfg).await.expect("bind server");

    // 1. WebSocket upgrade rejected with invalid status 200 MUST clamp to HTTP 403 Forbidden.
    let mut tcp = tokio::net::TcpStream::connect(server.wss_addr())
        .await
        .expect("connect tcp");
    let raw_req = format!(
        "GET /nativeview-wire HTTP/1.1\r\n\
         Host: {}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\
         Origin: https://evil.example\r\n\r\n",
        server.wss_addr()
    );
    tcp.write_all(raw_req.as_bytes()).await.expect("write req");
    let mut resp_buf = vec![0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(2), tcp.read(&mut resp_buf))
        .await
        .expect("read timeout")
        .expect("read resp");
    let resp_head = String::from_utf8_lossy(&resp_buf[..n]);
    assert!(
        resp_head.starts_with("HTTP/1.1 403 "),
        "invalid reject status 200 must clamp to 403 Forbidden, got: {resp_head:?}"
    );
    assert!(server.metrics().rejected_handshakes >= 1);

    // 2. HTTP/3 WebTransport CONNECT to `/blocked` MUST be rejected by `ws_upgrade_policy` before Hello.
    let bad_wt_url = format!("https://127.0.0.1:{}/blocked", server.quic_addr().port());
    let client_cfg = NvWireClientConfig::new(token.clone(), "wt-policy-client")
        .with_cert_sha256(server.cert_sha256());
    let rejected_before = server.metrics().rejected_handshakes;
    let err = NvWireClient::connect_webtransport(&bad_wt_url, &client_cfg)
        .await
        .err()
        .expect("WebTransport CONNECT to /blocked must be rejected");
    assert!(
        matches!(err, NvWireTransportError::Connect(_) | NvWireTransportError::Auth(_) | NvWireTransportError::Io(_)),
        "expected transport rejection error, got {err:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while server.metrics().rejected_handshakes <= rejected_before && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        server.metrics().rejected_handshakes > rejected_before,
        "WebTransport policy rejection must increment rejected_handshakes"
    );

    // 3. Permitted HTTP/3 WebTransport CONNECT succeeds normally.
    let ok_wt_url = format!("https://127.0.0.1:{}/nativeview-wire", server.quic_addr().port());
    let ok_client = NvWireClient::connect_webtransport(&ok_wt_url, &client_cfg)
        .await
        .expect("permitted WebTransport CONNECT must succeed");
    assert!(ok_client.is_connected());
    ok_client.close_graceful(Duration::from_millis(100)).await;
    server.shutdown();
}

#[tokio::test]
async fn server_events_always_deliver_peer_connected_before_first_frame() {
    use nativeview_wire::NvWireServerEvent;

    let token = generate_bearer_token();
    let server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    ))
    .await
    .expect("bind server");
    let mut events_rx = server.take_server_events().expect("take_server_events");

    let client_cfg = NvWireClientConfig::new(token, "ordering-client")
        .with_cert_sha256(server.cert_sha256());

    for round in 0..5u32 {
        let client = NvWireClient::connect_quic(server.quic_addr(), &client_cfg)
            .await
            .expect("connect quic");
        // Immediately blast a CrdtDelta frame before the server consumer polls `events_rx`.
        let frame = NvWireFrame::new(NvWireKind::CrdtDelta, round + 1, b"immediate-frame".to_vec())
            .with_channel(NvWireChannel::StateSync);
        client.send_frame(&frame).expect("send immediate frame");

        let ev1 = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
            .await
            .expect("ev1 timeout")
            .expect("ev1");
        let connected_sid = match ev1 {
            NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
            other => panic!("round {round}: PeerConnected MUST precede Frame, got {other:?}"),
        };

        let ev2 = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
            .await
            .expect("ev2 timeout")
            .expect("ev2");
        match ev2 {
            NvWireServerEvent::Frame {
                session_id,
                frame,
                ..
            } => {
                assert_eq!(session_id, connected_sid);
                assert_eq!(frame.payload, b"immediate-frame");
            }
            other => panic!("round {round}: expected Frame after PeerConnected, got {other:?}"),
        }

        client.close_graceful(Duration::from_millis(100)).await;
        let ev3 = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
            .await
            .expect("ev3 timeout")
            .expect("ev3");
        assert!(matches!(
            ev3,
            NvWireServerEvent::PeerDisconnected { session_id } if session_id == connected_sid
        ));
    }

    server.shutdown();
}

#[tokio::test]
async fn peer_connected_immediately_supports_keyframe_rpc_and_fast_evict_before_rpc_stream_bind() {
    use bytes::Bytes;
    use nativeview_wire::{
        NvWireHello, NvWireServerEvent, RpcLaneEvent, NV_WIRE_CAP_DEDICATED_RPC_STREAM,
    };

    let token = generate_bearer_token();
    let server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    ))
    .await
    .expect("bind server");
    let mut events_rx = server.take_server_events().expect("take_server_events");
    let rpc_handle = server.rpc_handle();

    // 1. Immediate `send_scene_keyframe_to_peer` + `NvWireRpcHandle::try_send_to_peer` right on
    //    `PeerConnected` must both succeed deterministically (`table.active` already populated).
    let client_cfg = NvWireClientConfig::new(token.clone(), "immediate-send-client")
        .with_cert_sha256(server.cert_sha256());
    let client = NvWireClient::connect_quic(server.quic_addr(), &client_cfg)
        .await
        .expect("connect quic");
    let mut rpc_lane = client.take_rpc_lane().expect("rpc lane");

    let connected_sid = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("PeerConnected timeout")
        .expect("PeerConnected")
    {
        NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
        other => panic!("expected PeerConnected, got {other:?}"),
    };

    assert!(
        server
            .send_scene_keyframe_to_peer(connected_sid, 1, b"immediate-kf")
            .expect("send keyframe"),
        "send_scene_keyframe_to_peer on PeerConnected must find active peer immediately"
    );
    let rpc_wire = Bytes::from(
        NvWireFrame::new(NvWireKind::Rpc, 1, b"immediate-rpc".to_vec())
            .with_channel(NvWireChannel::Rpc)
            .encode()
            .expect("encode rpc"),
    );
    rpc_handle
        .try_send_to_peer(connected_sid, rpc_wire)
        .expect("NvWireRpcHandle::try_send_to_peer on PeerConnected must succeed immediately");

    let kf = client
        .recv_frame_async(Duration::from_secs(2))
        .await
        .expect("client receives immediate keyframe");
    assert_eq!(kf.kind, NvWireKind::SceneKeyframe);
    assert_eq!(kf.payload, b"immediate-kf");

    let mut saw_rpc = false;
    let rpc_deadline = Instant::now() + Duration::from_secs(2);
    while !saw_rpc && Instant::now() < rpc_deadline {
        if let Ok(Some(RpcLaneEvent::Frame(f))) =
            tokio::time::timeout(Duration::from_millis(200), rpc_lane.events.recv()).await
            && f.payload == b"immediate-rpc"
        {
            saw_rpc = true;
        }
    }
    assert!(saw_rpc, "client must receive immediate RPC frame sent on PeerConnected");
    client.close_graceful(Duration::from_millis(100)).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), events_rx.recv()).await;

    // 2. Raw QUIC client advertises `NV_WIRE_CAP_DEDICATED_RPC_STREAM`, completes Hello/HelloAck,
    //    and intentionally NEVER opens stream 1. Immediate `evict_peer` on `PeerConnected` must
    //    return `true` and emit `PeerDisconnected` quickly (no 5s `RPC_STREAM_BIND_TIMEOUT` stall!).
    let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().expect("udp"))
        .expect("quinn client endpoint");
    let quic_cfg =
        nativeview_wire::tls::build_quic_client_config(server.cert_sha256()).expect("quic client cfg");
    endpoint.set_default_client_config(quic_cfg);
    let conn = endpoint
        .connect(server.quic_addr(), "localhost")
        .expect("start quic connect")
        .await
        .expect("quic connect");
    let (mut send0, mut recv0) = conn.open_bi().await.expect("open stream 0");
    let mut hello = NvWireHello::new(token, "stalled-rpc-bind");
    hello.capabilities |= NV_WIRE_CAP_DEDICATED_RPC_STREAM;
    let hello_wire = NvWireFrame::new(NvWireKind::Hello, 0, hello.encode().expect("enc hello"))
        .encode()
        .expect("encode hello frame");
    send0.write_all(&hello_wire).await.expect("write hello");
    // Read HelloAck bytes so we know the server completed HelloAck and reached `admit_peer`.
    let mut ack_buf = [0u8; 64];
    let _ = tokio::time::timeout(Duration::from_secs(2), recv0.read(&mut ack_buf))
        .await
        .expect("HelloAck read timeout")
        .expect("HelloAck read");

    let stalled_sid = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("stalled PeerConnected timeout")
        .expect("stalled PeerConnected")
    {
        NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
        other => panic!("expected PeerConnected for stalled peer, got {other:?}"),
    };

    let evict_start = Instant::now();
    assert!(
        server.evict_peer(stalled_sid),
        "evict_peer on PeerConnected must immediately find active peer"
    );
    let disc = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("PeerDisconnected timeout")
        .expect("PeerDisconnected");
    let evict_elapsed = evict_start.elapsed();
    assert!(matches!(
        disc,
        NvWireServerEvent::PeerDisconnected { session_id } if session_id == stalled_sid
    ));
    assert!(
        evict_elapsed < Duration::from_millis(750),
        "evict_peer during accept_rpc_stream must abort immediately (not stall 5s), took {evict_elapsed:?}"
    );

    drop((send0, recv0, conn, endpoint));
    server.shutdown();
}
