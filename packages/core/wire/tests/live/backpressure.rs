use super::*;

async fn accept_nv_ws(
    stream: tokio::net::TcpStream,
) -> Result<
    tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    tokio_tungstenite::tungstenite::Error,
> {
    tokio_tungstenite::accept_hdr_async(
        stream,
        |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
         mut resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
            if req
                .headers()
                .get(tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.split(',').any(|p| p.trim() == nativeview_wire::NV_WS_SUBPROTOCOL))
            {
                resp.headers_mut().insert(
                    tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL,
                    tokio_tungstenite::tungstenite::http::HeaderValue::from_static(
                        nativeview_wire::NV_WS_SUBPROTOCOL,
                    ),
                );
            }
            Ok(resp)
        },
    )
    .await
}

#[test]
fn terminal_auth_rejection_stops_retrying_and_surfaces_error() {
    let server = NvWireServer::bind_sync(NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        "expected-valid-token",
    ))
    .expect("bind server");
    let uri = parse_wire_uri(&format!("ws://{}/nativeview-wire", server.wss_addr())).unwrap();

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let mut client = ReconnectingWireClient::spawn(
        uri,
        NvWireClientConfig::new("wrong-token", "rejected-client"),
        ReconnectConfig {
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(40),
        },
        Some(Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::Release);
        })),
    )
    .expect("spawn client");

    let deadline = Instant::now() + Duration::from_secs(3);
    while client.auth_rejections() == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(client.auth_rejections(), 1);
    assert!(!client.is_connected());
    assert!(client.last_error().is_some());
    assert!(wakes.load(Ordering::Acquire) >= 1);

    // Wait multiple backoff intervals and verify the worker terminated rather than spinning.
    std::thread::sleep(Duration::from_millis(180));
    assert_eq!(client.auth_rejections(), 1);
    assert_eq!(server.metrics().rejected_handshakes, 1);

    client.shutdown();
    server.shutdown();
}

#[test]
fn prompt_shutdown_during_backoff_and_stalled_handshake() {
    // 1. Stalled TCP listener accepts connection and never responds (mid-handshake stall).
    let blackhole = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let blackhole_addr = blackhole.local_addr().unwrap();
    let keep_open = std::thread::spawn(move || {
        let _sock = blackhole.accept().ok();
        std::thread::sleep(Duration::from_millis(600));
    });

    let uri_stall = parse_wire_uri(&format!("ws://{blackhole_addr}/nativeview-wire")).unwrap();
    let mut stalled = ReconnectingWireClient::spawn(
        uri_stall,
        NvWireClientConfig::new("tok", "stalled-client"),
        ReconnectConfig {
            initial_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(5),
        },
        None,
    )
    .expect("spawn stalled client");
    std::thread::sleep(Duration::from_millis(40));
    let t0 = Instant::now();
    stalled.shutdown();
    assert!(
        t0.elapsed() < Duration::from_millis(500),
        "shutdown during stalled handshake took {:?}",
        t0.elapsed()
    );

    // 2. Closed port enters 5s backoff sleep; shutdown must still finish promptly.
    let closed_probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_addr = closed_probe.local_addr().unwrap();
    drop(closed_probe);

    let uri_backoff = parse_wire_uri(&format!("ws://{closed_addr}/nativeview-wire")).unwrap();
    let mut backing_off = ReconnectingWireClient::spawn(
        uri_backoff,
        NvWireClientConfig::new("tok", "backoff-client"),
        ReconnectConfig {
            initial_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(5),
        },
        None,
    )
    .expect("spawn backoff client");
    std::thread::sleep(Duration::from_millis(40));
    let t1 = Instant::now();
    backing_off.shutdown();
    assert!(
        t1.elapsed() < Duration::from_millis(500),
        "shutdown during backoff took {:?}",
        t1.elapsed()
    );

    let _ = keep_open.join();
}

#[test]
fn pre_hello_ack_close_retries_as_connect_not_terminal_auth() {
    use futures_util::{SinkExt, StreamExt};
    use std::sync::atomic::AtomicBool;
    use tokio_tungstenite::tungstenite::Message;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);

    let srv_thread = std::thread::spawn(move || {
        rt.block_on(async move {
            // Attempt 1: upgrade WS, read Hello, close immediately BEFORE HelloAck!
            if let Ok((stream, _)) = listener.accept().await
                && let Ok(mut ws) = accept_nv_ws(stream).await
            {
                let _ = ws.next().await;
                let _ = ws.close(None).await;
            }
            // Attempt 2: upgrade WS, read Hello, send Ping + valid HelloAck + SceneKeyframe!
            if let Ok((stream, _)) = listener.accept().await
                && let Ok(mut ws) = accept_nv_ws(stream).await
            {
                let _ = ws.next().await;
                let _ = ws.send(Message::Ping(vec![1, 2, 3].into())).await;
                let mut ack_payload = Vec::with_capacity(12);
                ack_payload.extend_from_slice(&42u32.to_le_bytes());
                ack_payload.extend_from_slice(&[2u8, 0, 0, 0]);
                ack_payload.extend_from_slice(&0u32.to_le_bytes());
                let ack = NvWireFrame::new(NvWireKind::HelloAck, 1, ack_payload)
                    .encode()
                    .unwrap();
                let _ = ws.send(Message::Binary(ack.into())).await;

                let kf = NvWireFrame::new(
                    NvWireKind::SceneKeyframe,
                    2,
                    b"recovered-after-pre-hello-close".to_vec(),
                )
                .encode()
                .unwrap();
                let _ = ws.send(Message::Binary(kf.into())).await;

                while !stop_srv.load(Ordering::Acquire) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        });
    });

    let uri = parse_wire_uri(&format!("ws://{addr}/nativeview-wire")).unwrap();
    let mut client = ReconnectingWireClient::spawn(
        uri,
        NvWireClientConfig::new("tok", "pre-hello-close-test"),
        ReconnectConfig {
            initial_backoff: Duration::from_millis(25),
            max_backoff: Duration::from_millis(60),
        },
        None,
    )
    .expect("spawn client");

    let mut saw_kf = false;
    let deadline = Instant::now() + Duration::from_secs(4);
    while !saw_kf && Instant::now() < deadline {
        if let Some(WireInboundItem::Frame { frame, .. }) =
            client.recv_item_timeout(Duration::from_millis(100))
            && frame.kind == NvWireKind::SceneKeyframe
            && frame.payload == b"recovered-after-pre-hello-close"
        {
            saw_kf = true;
        }
    }
    assert!(
        saw_kf,
        "transient pre-HelloAck WS close must retry cleanly (auth_rejections={}, last_error={:?})",
        client.auth_rejections(),
        client.last_error()
    );
    assert_eq!(
        client.auth_rejections(),
        0,
        "pre-HelloAck disconnect must not be classified as terminal Auth rejection"
    );

    stop.store(true, Ordering::Release);
    client.shutdown();
    let _ = srv_thread.join();
}

#[test]
fn inbound_queue_overflow_emits_overflowed_counts_dropped_and_preserves_control_and_keyframe() {
    let token = generate_bearer_token();
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ws_addr = probe.local_addr().unwrap();
    drop(probe);

    // Raise server outbound cap above the 320-frame burst so this test specifically exercises
    // client-side `RECONNECT_INBOUND_CAP` (256) overflow rather than server-side backpressure.
    let server1 = NvWireServer::bind_sync(
        NvWireServerConfig::new("127.0.0.1:0".parse().unwrap(), ws_addr, token.clone())
            .with_peer_outbound_cap(1024),
    )
    .expect("bind server1");

    let uri = parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).unwrap();
    let mut client = ReconnectingWireClient::connect_sync(
        uri,
        NvWireClientConfig::new(token.clone(), "overflow-test-client"),
        ReconnectConfig {
            initial_backoff: Duration::from_millis(25),
            max_backoff: Duration::from_millis(60),
        },
        None,
    )
    .expect("connect overflow client");

    // 1. Flood > 300 CommandDeltas without draining, followed by a SceneKeyframe.
    for seq in 1..=320u32 {
        assert_eq!(server1.broadcast_command_delta(seq, b"delta").unwrap(), 1);
    }
    assert_eq!(
        server1
            .broadcast_scene_keyframe(321, b"post-overflow-kf")
            .unwrap(),
        1
    );

    let deadline = Instant::now() + Duration::from_secs(4);
    while (client.dropped_inbound() == 0 || client.metrics().keyframes_received < 1)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        client.dropped_inbound() > 0,
        "saturated inbound queue must report dropped_inbound > 0"
    );

    let mut saw_overflow = false;
    let mut saw_kf_after_overflow = false;
    while let Some(item) = client.try_recv_item() {
        match item {
            WireInboundItem::Overflowed { session_id: 1 } => saw_overflow = true,
            WireInboundItem::Frame { frame, .. }
                if saw_overflow
                    && frame.kind == NvWireKind::SceneKeyframe
                    && frame.payload == b"post-overflow-kf" =>
            {
                saw_kf_after_overflow = true;
            }
            _ => {}
        }
    }
    assert!(saw_overflow, "overflowed inbound queue must emit WireInboundItem::Overflowed");
    assert!(
        saw_kf_after_overflow,
        "SceneKeyframe arriving on full queue must be preserved after Overflowed"
    );

    // 2. Saturate inbound queue again, then drop server1 and start server2 on same port:
    //    reconnect's SessionStarted(2, reconnected=true) MUST be preserved despite full queue!
    for seq in 322..=620u32 {
        let _ = server1.broadcast_command_delta(seq, b"fill");
    }
    let fill_deadline = Instant::now() + Duration::from_secs(3);
    while client.metrics().command_deltas_received < 600 && Instant::now() < fill_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    server1.shutdown();
    drop(server1);

    let rebind_deadline = Instant::now() + Duration::from_secs(3);
    let server2 = loop {
        match NvWireServer::bind_sync(NvWireServerConfig::new(
            "127.0.0.1:0".parse().unwrap(),
            ws_addr,
            token.clone(),
        )) {
            Ok(s) => break s,
            Err(_) if Instant::now() < rebind_deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("rebind server2 failed: {e}"),
        }
    };

    let rec_deadline = Instant::now() + Duration::from_secs(4);
    while client.active_session_id() < 2 && Instant::now() < rec_deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(client.active_session_id(), 2);

    let mut saw_session2 = false;
    while let Some(item) = client.try_recv_item() {
        if matches!(
            item,
            WireInboundItem::SessionStarted {
                session_id: 2,
                reconnected: true
            }
        ) {
            saw_session2 = true;
        }
    }
    assert!(
        saw_session2,
        "SessionStarted(2, reconnected=true) must never be lost when inbound queue is full"
    );

    client.shutdown();
    server2.shutdown();
}

#[test]
fn ipv6_loopback_ws_uri_connect_roundtrip() {
    let token = generate_bearer_token();
    let server = match NvWireServer::bind_sync(NvWireServerConfig::new(
        "[::1]:0".parse().unwrap(),
        "[::1]:0".parse().unwrap(),
        token.clone(),
    )) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("[skip] ipv6_loopback_ws_uri_connect_roundtrip: IPv6 loopback unavailable: {err}");
            return;
        }
    };
    let _ = server.broadcast_scene_keyframe(1, b"ipv6-loopback-ok");
    let port = server.wss_addr().port();

    // 1. Parsed bracketed URI `ws://[::1]:port/nativeview-wire`.
    let parsed_uri = parse_wire_uri(&format!("ws://[::1]:{port}/nativeview-wire")).expect("parse IPv6 URI");
    let client = NvWireClient::connect_uri_sync(
        &parsed_uri,
        &NvWireClientConfig::new(token.clone(), "ipv6-parsed"),
    )
    .expect("connect via bracketed IPv6 URI");
    let f = client
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("receive IPv6 frame");
    assert_eq!(f.payload, b"ipv6-loopback-ok");
    client.close();

    // 2. Direct unbracketed `NvWireUri { host: "::1", ... }` via ReconnectingWireClient.
    let mut raw_uri = parsed_uri;
    raw_uri.host = "::1".to_owned();
    let mut reconnecting = ReconnectingWireClient::connect_sync(
        raw_uri,
        NvWireClientConfig::new(token, "ipv6-raw-host"),
        ReconnectConfig::default(),
        None,
    )
    .expect("connect ReconnectingWireClient with unbracketed IPv6 host");
    let mut saw_v6 = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while !saw_v6 && Instant::now() < deadline {
        if let Some(WireInboundItem::Frame { frame, .. }) =
            reconnecting.recv_item_timeout(Duration::from_millis(100))
            && frame.payload == b"ipv6-loopback-ok"
        {
            saw_v6 = true;
        }
    }
    assert!(saw_v6, "IPv6 ReconnectingWireClient must receive SceneKeyframe");

    reconnecting.shutdown();
    server.shutdown();
}

#[test]
fn outbound_backpressure_drops_excess_events_without_disconnecting_healthy_session() {
    use futures_util::{SinkExt, StreamExt};
    use std::sync::atomic::AtomicBool;
    use tokio_tungstenite::tungstenite::Message;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let resume_reading = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let resume_srv = Arc::clone(&resume_reading);
    let stop_srv = Arc::clone(&stop);

    let srv_thread = std::thread::spawn(move || {
        rt.block_on(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(mut ws) = accept_nv_ws(stream).await else {
                return;
            };
            // Read Hello and send HelloAck, then STOP reading so TCP send buffer + bounded client
            // outbound queues saturate under bursty EventBatch traffic.
            let _ = ws.next().await;
            let mut ack_payload = Vec::with_capacity(12);
            ack_payload.extend_from_slice(&7u32.to_le_bytes());
            ack_payload.extend_from_slice(&[2u8, 0, 0, 0]);
            ack_payload.extend_from_slice(&0u32.to_le_bytes());
            let ack = NvWireFrame::new(NvWireKind::HelloAck, 1, ack_payload)
                .encode()
                .unwrap();
            let _ = ws.send(Message::Binary(ack.into())).await;

            while !resume_srv.load(Ordering::Acquire) && !stop_srv.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            if stop_srv.load(Ordering::Acquire) {
                return;
            }

            // Resume reading and send a SceneKeyframe proving the SAME session stayed alive!
            let kf = NvWireFrame::new(
                NvWireKind::SceneKeyframe,
                2,
                b"alive-after-backpressure".to_vec(),
            )
            .encode()
            .unwrap();
            let _ = ws.send(Message::Binary(kf.into())).await;

            while !stop_srv.load(Ordering::Acquire) {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(10)) => {}
                    msg = ws.next() => {
                        if msg.is_none() {
                            break;
                        }
                    }
                }
            }
        });
    });

    let uri = parse_wire_uri(&format!("ws://{addr}/nativeview-wire")).unwrap();
    let mut client = ReconnectingWireClient::connect_sync(
        uri,
        NvWireClientConfig::new("tok", "backpressure-test"),
        ReconnectConfig::default(),
        None,
    )
    .expect("connect backpressure client");
    assert_eq!(client.active_session_id(), 1);

    // Burst 16 KiB events until backpressure hits either the outer or inner bounded queue.
    let big_event = vec![0xABu8; 16 * 1024];
    let mut saw_backpressure_err = false;
    for _ in 0..2000 {
        match client.send_events(big_event.clone()) {
            Ok(()) => {}
            Err(NvWireTransportError::Backpressure(_)) => {
                saw_backpressure_err = true;
                break;
            }
            Err(other) => panic!("unexpected non-backpressure error: {other}"),
        }
    }
    let bp_deadline = Instant::now() + Duration::from_secs(2);
    while client.dropped_outbound() == 0 && Instant::now() < bp_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        saw_backpressure_err || client.dropped_outbound() > 0,
        "expected outbound backpressure drop on stalled peer"
    );
    assert!(
        client.is_connected(),
        "outbound backpressure must NEVER disconnect a healthy session"
    );
    assert_eq!(
        client.active_session_id(),
        1,
        "session_id must remain 1 (zero reconnect churn on backpressure)"
    );
    assert_eq!(client.reconnect_count(), 0);

    // Unblock peer and verify inbound delivery continues on the SAME session_id == 1.
    resume_reading.store(true, Ordering::Release);
    let mut saw_alive_kf = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !saw_alive_kf && Instant::now() < deadline {
        if let Some(WireInboundItem::Frame { session_id, frame }) =
            client.recv_item_timeout(Duration::from_millis(100))
            && session_id == 1
            && frame.kind == NvWireKind::SceneKeyframe
            && frame.payload == b"alive-after-backpressure"
        {
            saw_alive_kf = true;
        }
    }
    assert!(saw_alive_kf, "healthy session must keep receiving frames after backpressure");
    assert_eq!(client.reconnect_count(), 0);

    stop.store(true, Ordering::Release);
    client.shutdown();
    let _ = srv_thread.join();
}

