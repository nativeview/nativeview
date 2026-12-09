use super::*;

#[test]
fn reconnecting_wire_client_recovers_after_server_restart_with_keyframe() {
    let token = generate_bearer_token();
    let server1 = NvWireServer::bind_sync(NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token.clone(),
    ))
    .expect("bind server 1");
    let ws_addr = server1.wss_addr();
    let uri = parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).expect("parse ws uri");

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let mut client = ReconnectingWireClient::connect_sync(
        uri,
        NvWireClientConfig::new(token.clone(), "reconnect-test"),
        ReconnectConfig {
            initial_backoff: Duration::from_millis(30),
            max_backoff: Duration::from_millis(200),
        },
        Some(Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::Release);
        })),
    )
    .expect("initial connect_sync");
    assert!(client.is_connected());
    assert_eq!(client.reconnect_count(), 0);

    // 1. Initial frame roundtrip + upstream event send.
    server1.broadcast_command_delta(1, b"frame-before-drop").unwrap();
    let f1 = client
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("receive frame 1");
    assert_eq!(f1.kind, NvWireKind::CommandDelta);
    assert_eq!(f1.payload, b"frame-before-drop");
    assert!(wakes.load(Ordering::Acquire) >= 1);

    client.send_events(b"ev-before-drop").unwrap();
    let in1 = server1
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server1 receives event");
    assert_eq!(in1.frame.payload, b"ev-before-drop");

    // 2. Kill server 1 -> client detects disconnect.
    server1.shutdown();
    drop(server1);
    let drop_deadline = Instant::now() + Duration::from_secs(3);
    while client.is_connected() && Instant::now() < drop_deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!client.is_connected(), "client should detect server shutdown");

    // 3. Restart server 2 on the EXACT SAME TCP port (retry briefly while OS releases socket).
    let bind_deadline = Instant::now() + Duration::from_secs(3);
    let server2 = loop {
        match NvWireServer::bind_sync(NvWireServerConfig::new(
            "127.0.0.1:0".parse().unwrap(),
            ws_addr,
            token.clone(),
        )) {
            Ok(s) => break s,
            Err(_) if Instant::now() < bind_deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("failed to rebind server2 on {ws_addr}: {e}"),
        }
    };

    // 4. Client automatically reconnects AND sends `KeyframeRequest`!
    let reconnect_deadline = Instant::now() + Duration::from_secs(5);
    while (!client.is_connected() || client.reconnect_count() < 1)
        && Instant::now() < reconnect_deadline
    {
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(client.is_connected(), "client failed to reconnect");
    assert!(client.reconnect_count() >= 1);

    let kf_req = server2
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server2 must receive KeyframeRequest on reconnect");
    assert_eq!(kf_req.frame.kind, NvWireKind::KeyframeRequest);

    // 5. Server 2 pushes recovery keyframe -> client receives it cleanly with cumulative metrics.
    server2
        .broadcast_scene_keyframe(2, b"post-reconnect-keyframe")
        .unwrap();
    let f2 = client
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("receive recovery keyframe");
    assert_eq!(f2.kind, NvWireKind::SceneKeyframe);
    assert_eq!(f2.payload, b"post-reconnect-keyframe");

    // The reconnect loop refreshes its metrics snapshot AFTER enqueueing a frame (so
    // `frames_received >= N` implies N frames are visible), so receiving a frame does NOT imply
    // the snapshot already counts it: wait for the snapshot instead of reading it once.
    let metrics_deadline = Instant::now() + Duration::from_secs(30);
    while client.metrics().frames_received < 2 && Instant::now() < metrics_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let metrics = client.metrics();
    assert!(metrics.frames_received >= 2);
    assert!(metrics.events_sent >= 1);

    client.shutdown();
    assert!(!client.is_connected());
    server2.shutdown();
}

#[test]
fn same_server_reconnect_targets_keyframe_reply_without_resetting_healthy_peer() {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::atomic::AtomicBool;

    let token = generate_bearer_token();
    let server = NvWireServer::bind_sync(NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token.clone(),
    ))
    .expect("bind server");

    // Seed ONE genuine SceneKeyframe; later CommandDeltas must NEVER overwrite it.
    server
        .broadcast_scene_keyframe(1, b"initial-scene-keyframe-v1")
        .unwrap();

    // Peer A connects directly and stays healthy for the entire test.
    let direct_uri =
        parse_wire_uri(&format!("ws://{}/nativeview-wire", server.wss_addr())).expect("direct ws uri");
    let peer_a = NvWireClient::connect_uri_sync(
        &direct_uri,
        &NvWireClientConfig::new(token.clone(), "healthy-peer-a"),
    )
    .expect("connect peer A");
    let a_init = peer_a
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("peer A initial keyframe");
    assert_eq!(a_init.kind, NvWireKind::SceneKeyframe);
    assert_eq!(a_init.payload, b"initial-scene-keyframe-v1");

    // Minimal loopback TCP proxy so we can drop ONLY Peer B's connection on the same server.
    let proxy_listener = TcpListener::bind("127.0.0.1:0").expect("bind proxy");
    let proxy_addr = proxy_listener.local_addr().unwrap();
    proxy_listener.set_nonblocking(true).unwrap();
    let backend_addr = server.wss_addr();
    let drop_peer_b = Arc::new(AtomicBool::new(false));
    let stop_proxy = Arc::new(AtomicBool::new(false));
    let drop_flag = Arc::clone(&drop_peer_b);
    let stop_flag = Arc::clone(&stop_proxy);
    let proxy_thread = std::thread::spawn(move || {
        while !stop_flag.load(Ordering::Acquire) {
            let Ok((client_stream, _)) = proxy_listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let Ok(server_stream) = TcpStream::connect(backend_addr) else {
                continue;
            };
            let _ = client_stream.set_read_timeout(Some(Duration::from_millis(20)));
            let _ = server_stream.set_read_timeout(Some(Duration::from_millis(20)));
            let c_kill = client_stream.try_clone().unwrap();
            let s_kill = server_stream.try_clone().unwrap();
            let c_to_s_done = Arc::new(AtomicBool::new(false));
            let done_c = Arc::clone(&c_to_s_done);
            let mut c_r = client_stream.try_clone().unwrap();
            let mut s_w = server_stream.try_clone().unwrap();
            let f1 = std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while !done_c.load(Ordering::Acquire) {
                    match c_r.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if s_w.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => break,
                    }
                }
                done_c.store(true, Ordering::Release);
            });
            let done_s = Arc::clone(&c_to_s_done);
            let mut s_r = server_stream;
            let mut c_w = client_stream;
            let f2 = std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while !done_s.load(Ordering::Acquire) {
                    match s_r.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if c_w.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => break,
                    }
                }
                done_s.store(true, Ordering::Release);
            });
            while !c_to_s_done.load(Ordering::Acquire) && !stop_flag.load(Ordering::Acquire) {
                if drop_flag.swap(false, Ordering::AcqRel) {
                    c_to_s_done.store(true, Ordering::Release);
                    let _ = c_kill.shutdown(Shutdown::Both);
                    let _ = s_kill.shutdown(Shutdown::Both);
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            c_to_s_done.store(true, Ordering::Release);
            let _ = c_kill.shutdown(Shutdown::Both);
            let _ = s_kill.shutdown(Shutdown::Both);
            let _ = f1.join();
            let _ = f2.join();
        }
    });

    let proxy_uri = parse_wire_uri(&format!("ws://{proxy_addr}/nativeview-wire")).expect("proxy uri");
    let mut peer_b = ReconnectingWireClient::connect_sync(
        proxy_uri,
        NvWireClientConfig::new(token.clone(), "reconnecting-peer-b"),
        ReconnectConfig {
            initial_backoff: Duration::from_millis(40),
            max_backoff: Duration::from_millis(120),
        },
        None,
    )
    .expect("connect peer B via proxy");

    // Verify Peer B gets SessionStarted(1, reconnected=false) + initial SceneKeyframe.
    let item0 = peer_b
        .recv_item_timeout(Duration::from_secs(2))
        .expect("peer B SessionStarted");
    assert!(matches!(
        item0,
        WireInboundItem::SessionStarted {
            session_id: 1,
            reconnected: false
        }
    ));
    let item1 = peer_b
        .recv_item_timeout(Duration::from_secs(2))
        .expect("peer B initial SceneKeyframe");
    match item1 {
        WireInboundItem::Frame {
            session_id: 1,
            frame,
        } => {
            assert_eq!(frame.kind, NvWireKind::SceneKeyframe);
            assert_eq!(frame.payload, b"initial-scene-keyframe-v1");
        }
        other => panic!("expected initial SceneKeyframe, got {other:?}"),
    }

    // Drop ONLY Peer B, then broadcast incremental CommandDeltas while Peer B is offline.
    drop_peer_b.store(true, Ordering::Release);
    let wait_drop = Instant::now() + Duration::from_secs(3);
    while peer_b.is_connected() && Instant::now() < wait_drop {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!peer_b.is_connected(), "peer B must observe proxy drop");

    server.broadcast_command_delta(2, b"delta-during-outage-2").unwrap();
    server.broadcast_command_delta(3, b"delta-during-outage-3").unwrap();
    assert_eq!(
        peer_a.recv_frame_timeout(Duration::from_secs(2)).unwrap().payload,
        b"delta-during-outage-2"
    );
    assert_eq!(
        peer_a.recv_frame_timeout(Duration::from_secs(2)).unwrap().payload,
        b"delta-during-outage-3"
    );

    // Peer B automatically reconnects -> SessionStarted(2, reconnected=true).
    // Because CommandDeltas 2 & 3 invalidated the server's stale Frame-1 keyframe, the server
    // MUST NOT replay stale `initial-scene-keyframe-v1` (which would roll Peer B back!). Instead
    // it emits ONE KeyframeRequest to the producer so the producer answers ONLY Peer B with a
    // fresh post-Frame-3 full snapshot!
    let mut saw_session2 = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !saw_session2 && Instant::now() < deadline {
        let Some(item) = peer_b.recv_item_timeout(Duration::from_millis(200)) else {
            continue;
        };
        match item {
            WireInboundItem::SessionStarted {
                session_id: 2,
                reconnected: true,
            } => saw_session2 = true,
            WireInboundItem::Frame {
                session_id: 2,
                frame,
            } if frame.kind == NvWireKind::SceneKeyframe => {
                assert_ne!(
                    frame.payload, b"initial-scene-keyframe-v1",
                    "stale Frame-1 keyframe must NEVER be replayed after CommandDeltas invalidated it"
                );
            }
            _ => {}
        }
    }
    assert!(saw_session2, "peer B must emit SessionStarted(2, reconnected=true)");

    // Server receives exactly ONE KeyframeRequest (synthetic join + client reconnect request
    // deduplicated!) and answers ONLY Peer B with a fresh post-Frame-3 snapshot.
    let kf_req = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server receives KeyframeRequest after delta invalidation");
    assert_eq!(kf_req.frame.kind, NvWireKind::KeyframeRequest);
    assert!(
        server
            .recv_inbound_timeout(Duration::from_millis(120))
            .is_none(),
        "join + reconnect must not emit duplicate KeyframeRequests"
    );
    assert!(server
        .send_scene_keyframe_to_peer(kf_req.session_id.0, 4, b"post-delta3-fresh-kf")
        .unwrap());

    let mut saw_targeted = false;
    let deadline2 = Instant::now() + Duration::from_secs(2);
    while !saw_targeted && Instant::now() < deadline2 {
        if let Some(WireInboundItem::Frame { frame, .. }) =
            peer_b.recv_item_timeout(Duration::from_millis(100))
            && frame.kind == NvWireKind::SceneKeyframe
        {
            assert_eq!(
                frame.payload, b"post-delta3-fresh-kf",
                "peer B must receive fresh post-delta snapshot, never stale Frame 1"
            );
            saw_targeted = true;
        }
    }
    assert!(saw_targeted, "peer B must receive targeted fresh SceneKeyframe");

    // Peer A MUST NOT receive any unsolicited SceneKeyframe resets from Peer B's reconnect!
    assert!(
        peer_a.recv_frame_timeout(Duration::from_millis(150)).is_none(),
        "healthy peer A must not be disrupted by peer B's KeyframeRequest"
    );

    // Now broadcast a fresh SceneKeyframe (v5) with ZERO subsequent deltas -> server caches v5.
    // Late-joining Peer C gets cached v5 ONCE, AND an explicit recovery `request_keyframe()`
    // (empty payload) is NEVER swallowed — it immediately serves cached v5 without spamming producer!
    assert_eq!(
        server
            .broadcast_scene_keyframe(5, b"cached-keyframe-v5")
            .unwrap(),
        2
    );
    let _ = peer_a.recv_frame_timeout(Duration::from_secs(2)).unwrap();
    let _ = peer_b.recv_item_timeout(Duration::from_secs(2)).unwrap();

    let direct_uri = parse_wire_uri(&format!("ws://{}/nativeview-wire", server.wss_addr())).unwrap();
    let peer_c = NvWireClient::connect_uri_sync(
        &direct_uri,
        &NvWireClientConfig::new(token.clone(), "late-peer-c"),
    )
    .expect("connect peer C");
    let c_init = peer_c
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("peer C cached keyframe");
    assert_eq!(c_init.kind, NvWireKind::SceneKeyframe);
    assert_eq!(c_init.payload, b"cached-keyframe-v5");

    // Explicit recovery KeyframeRequest MUST be served immediately on the FIRST call!
    peer_c.request_keyframe().unwrap();
    let c_resend = peer_c
        .recv_frame_timeout(Duration::from_secs(2))
        .expect("explicit recovery KeyframeRequest must NEVER be swallowed");
    assert_eq!(c_resend.kind, NvWireKind::SceneKeyframe);
    assert_eq!(c_resend.payload, b"cached-keyframe-v5");
    assert!(
        server
            .recv_inbound_timeout(Duration::from_millis(80))
            .is_none(),
        "cached keyframe reply must not forward KeyframeRequest to producer"
    );

    // CommandDelta invalidates `latest_keyframe` so a late-joining peer triggers a producer
    // KeyframeRequest instead of receiving stale `cached-keyframe-v5`!
    let delta_frame = NvWireFrame::new(NvWireKind::CommandDelta, 6, b"delta-6".to_vec());
    assert_eq!(server.broadcast_frame(&delta_frame).unwrap(), 3);
    let _ = peer_a.recv_frame_timeout(Duration::from_secs(2)).unwrap();
    let _ = peer_b.recv_item_timeout(Duration::from_secs(2)).unwrap();
    let _ = peer_c.recv_frame_timeout(Duration::from_secs(2)).unwrap();

    let peer_d = NvWireClient::connect_uri_sync(
        &direct_uri,
        &NvWireClientConfig::new(token, "late-peer-d"),
    )
    .expect("connect peer D");
    let d_req = server
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("CommandDelta must invalidate cached keyframe and emit KeyframeRequest for late peer");
    assert_eq!(d_req.frame.kind, NvWireKind::KeyframeRequest);
    assert!(
        peer_d.recv_frame_timeout(Duration::from_millis(80)).is_none(),
        "stale cached-keyframe-v5 must not be replayed after CommandDelta"
    );

    peer_d.close();
    peer_c.close();
    peer_b.shutdown();
    peer_a.close();
    stop_proxy.store(true, Ordering::Release);
    let _ = proxy_thread.join();
    server.shutdown();
}

#[test]
fn spawn_offline_to_online_drops_offline_and_stale_session_events() {
    let token = generate_bearer_token();
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ws_addr = probe.local_addr().unwrap();
    drop(probe);

    let uri = parse_wire_uri(&format!("ws://{ws_addr}/nativeview-wire")).unwrap();
    let mut client = ReconnectingWireClient::spawn(
        uri,
        NvWireClientConfig::new(token.clone(), "offline-spawn-test"),
        ReconnectConfig {
            initial_backoff: Duration::from_millis(25),
            max_backoff: Duration::from_millis(80),
        },
        None,
    )
    .expect("spawn offline client");

    // Events sent before first connection MUST fail immediately and count as dropped (never queued).
    assert!(!client.is_connected());
    assert!(client.send_events(b"pre-connect-stale").is_err());
    assert!(client.dropped_outbound() >= 1);

    // Start server 1 on the reserved port; client connects automatically without receiving stale events.
    let bind_deadline = Instant::now() + Duration::from_secs(3);
    let server1 = loop {
        match NvWireServer::bind_sync(NvWireServerConfig::new(
            "127.0.0.1:0".parse().unwrap(),
            ws_addr,
            token.clone(),
        )) {
            Ok(s) => break s,
            Err(_) if Instant::now() < bind_deadline => std::thread::sleep(Duration::from_millis(15)),
            Err(e) => panic!("bind server1 failed: {e}"),
        }
    };

    let deadline = Instant::now() + Duration::from_secs(4);
    while !client.is_connected() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(client.is_connected());
    assert_eq!(client.active_session_id(), 1);

    client.send_events(b"valid-session-1-event").unwrap();
    let in1 = server1
        .recv_inbound_timeout(Duration::from_secs(2))
        .expect("server1 receives valid event");
    assert_eq!(
        in1.frame.payload, b"valid-session-1-event",
        "stale offline events must never be delivered"
    );

    // Drop server 1 -> outage events fail & bump dropped_outbound -> server 2 gets only fresh events.
    server1.shutdown();
    drop(server1);
    let drop_deadline = Instant::now() + Duration::from_secs(3);
    while client.is_connected() && Instant::now() < drop_deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let before_outage_drops = client.dropped_outbound();
    assert!(client.send_events(b"during-outage-stale").is_err());
    assert!(client.dropped_outbound() > before_outage_drops);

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
    assert!(client.is_connected());
    assert_eq!(client.active_session_id(), 2);

    client.send_events(b"valid-session-2-event").unwrap();
    let mut saw_valid2 = false;
    let ev_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < ev_deadline {
        let Some(msg) = server2.recv_inbound_timeout(Duration::from_millis(200)) else {
            if saw_valid2 {
                break;
            }
            continue;
        };
        if msg.frame.kind == NvWireKind::EventBatch {
            assert_eq!(
                msg.frame.payload, b"valid-session-2-event",
                "stale outage event leaked into session 2"
            );
            saw_valid2 = true;
            break;
        }
    }
    assert!(saw_valid2);

    client.shutdown();
    server2.shutdown();
}

