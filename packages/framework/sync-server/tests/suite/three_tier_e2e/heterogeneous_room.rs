use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_tier_heterogeneous_room_e2e_quic_nv02_and_http2_dsd() {
    let room_id = RoomId::of("collab-board-3tier");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id).with_max_peers(32)).expect("create room");

    let ui_pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 2,
        max_sessions_per_worker: 32,
    })
    .expect("ui pool");

    let app_factory: UiHostAppFactory = Arc::new(make_board_surface);
    let thin_factory = Arc::clone(&app_factory);
    let thin_room = room_id;

    let wire_cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("addr"),
        "127.0.0.1:0".parse().expect("addr"),
        "shared-token",
    )
    .with_token_verifier(Arc::new(|tok| {
        tok == "peer-a-crdt" || tok == "peer-b-thin" || tok == "peer-d-crdt"
    }));
    let wire_server = Arc::new(NvWireServer::bind_async(wire_cfg).await.expect("bind wire"));

    let sync_wire = Arc::new(
        SyncWireServer::attach(
            Arc::clone(&wire_server),
            registry.clone(),
            Some(ui_pool.clone()),
            SyncWireServerConfig::default()
                .with_presence_tick_interval(Duration::from_millis(20))
                .with_thin_client_selector(Arc::new(move |info| {
                    (info.bearer_token == "peer-b-thin")
                        .then(|| (thin_room, Arc::clone(&thin_factory)))
                })),
        )
        .expect("attach sync wire"),
    );

    // Build `nativeview-server` `Server` + `FormRoute` (`/rooms/update-title`) with strict CsrfPolicy!
    let mut rpc_builder = RpcRegistry::<BoardHttpState, (), CborCodec>::builder();
    rpc_builder.register_with_form::<UpdateTitle, _, _>(
        |cx: Cx<BoardHttpState, ()>, req: UpdateTitleReq| async move {
            let state = cx.state.clone();
            let title = req.title;
            let res = state.sync_wire.mutate_room_doc(state.room_id, |doc| {
                let rec = doc.set_lww(TITLE_KEY.state_key(), &title, now_ms())?;
                Ok(vec![rec])
            });
            match res {
                Ok(_) => Ok(UpdateTitleRes { ok: true }),
                Err(_) => Err(BoardErr::RoomUnavailable),
            }
        },
    );
    let rpc_registry = rpc_builder.build();
    let http_server = Server::new(
        BoardHttpState {
            sync_wire: Arc::clone(&sync_wire),
            room_id,
        },
        rpc_registry,
        AnonymousAuth,
        CsrfPolicy::allow_origins(["http://localhost", "http://127.0.0.1"]),
        ServerConfig::default()
            .with_form_route::<UpdateTitle>("/rooms/update-title", "/rooms/live"),
    );

    let mut live_cfg = SyncLiveHttpConfig::new("/rooms/live", room_id);
    live_cfg.dsd_config = HtmlDsdConfig::default()
        .with_title("3-Tier Collab Board")
        .with_max_live_updates(5)
        .with_keepalive_interval(Duration::ZERO)
        .try_with_compaction_redirect("/rooms/live")
        .expect("redirect");

    let live_service = SyncLiveHttpService::new(
        http_server,
        registry.clone(),
        ui_pool.clone(),
        Arc::clone(&app_factory),
        Arc::new(WebBackend::new),
        live_cfg,
    );

    let (http_addr, http_shutdown) = spawn_prod_http_server(live_service.clone()).await;

    let quic_port = wire_server.quic_addr().port();
    let cert_sha = wire_server.cert_sha256();

    // =========================================================================
    // Peer A: Offline-first CRDT peer edits BEFORE connecting over QUIC
    // =========================================================================
    let peer_a_room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        room_id,
        PeerId::new(101),
    ));
    peer_a_room
        .set_lww(TITLE_KEY, &"Offline Title".to_owned())
        .expect("offline title");
    peer_a_room
        .rga_push(BLOCKS_KEY, &"Block 1".to_owned())
        .expect("b1");
    peer_a_room
        .rga_push(BLOCKS_KEY, &"Block 2".to_owned())
        .expect("b2");
    peer_a_room
        .rga_push(BLOCKS_KEY, &"Block 3".to_owned())
        .expect("b3");

    let peer_a_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "peer-a-crdt".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_a_cfg = NvWireClientConfig::new("peer-a-crdt", "peer-a").with_cert_sha256(cert_sha);
    let mut peer_a = WireSyncTransport::connect_sync(
        peer_a_room.clone(),
        peer_a_uri,
        peer_a_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("peer A connect QUIC");

    // Pump Peer A until JoinRoom + offline delta settle onto server Room::doc.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let _ = peer_a.pump(now_ms());
        let synced = registry
            .with_room_doc(room_id, |doc| {
                doc.read_lww_str(TITLE_KEY.state_key()) == Some("Offline Title")
                    && doc
                        .read_rga(BLOCKS_KEY.state_key())
                        .is_some_and(|l| l.visible_len() == 3)
            })
            .unwrap_or(false);
        if synced && peer_a_room.status() == RoomStatus::Connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(peer_a_room.status(), RoomStatus::Connected);

    // =========================================================================
    // Peer B: Thin NV02 native client (`ReconnectingWireClient` + `StoreWireReplica`)
    // =========================================================================
    let peer_b_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "peer-b-thin".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_b_cfg = NvWireClientConfig::new("peer-b-thin", "peer-b").with_cert_sha256(cert_sha);
    let mut peer_b = ReconnectingWireClient::connect_sync(
        peer_b_uri,
        peer_b_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("peer B connect QUIC");
    let mut replica_b = StoreWireReplica::new(HeadlessBackend::new(), RealizationOrder::default());
    let mut resync_b = WireResyncState::new();
    let mut peer_b_session = 0u64;

    // Receive initial SceneKeyframe on Peer B.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_initial_kf = false;
    while Instant::now() < deadline {
        if let Some(item) = peer_b.try_recv_item() {
            match item {
                WireInboundItem::SessionStarted {
                    session_id,
                    reconnected,
                } => {
                    peer_b_session = session_id;
                    resync_b.on_session_started(session_id, reconnected, got_initial_kf);
                }
                WireInboundItem::Frame { frame, .. } if frame.kind == NvWireKind::SceneKeyframe => {
                    replica_b
                        .submit_nv02_keyframe(&frame.payload)
                        .expect("apply initial keyframe");
                    resync_b.mark_keyframe_applied();
                    got_initial_kf = true;
                    break;
                }
                _ => {}
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(got_initial_kf, "Peer B must receive initial SceneKeyframe");
    let initial_b_text = live_texts(replica_b.store()).join("|");
    assert!(
        initial_b_text.contains("title=Offline Title")
            && initial_b_text.contains("blocks=Block 1,Block 2,Block 3"),
        "Peer B SceneKeyframe must reflect Peer A offline edits: {initial_b_text}"
    );

    // Peer B clicks the button -> sends upstream NV0V v2 EventBatch -> mutates Room::doc!
    let button_node = find_pressable_node(replica_b.store()).expect("button node in NV02 store");
    let mut ev_buf = EventBatchBuf::new();
    ev_buf.push_press(
        test_surface_id(),
        button_node,
        TimestampUs(1_000),
        10.0,
        10.0,
    );
    let mut ev_wire = Vec::new();
    ev_buf.encode_wire(&mut ev_wire);
    peer_b.send_events(ev_wire).expect("send EventBatch");

    // Verify BOTH Peer A (QUIC CRDT) and Peer B (CommandDelta) observe the button click!
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut peer_b_saw_click = false;
    let mut peer_a_saw_click = false;
    while Instant::now() < deadline && !(peer_b_saw_click && peer_a_saw_click) {
        let _ = peer_a.pump(now_ms());
        let a_clicks = peer_a_room.with_doc(|d| d.read_pn_counter(CLICKS_KEY.state_key()));
        let a_blocks = peer_a_room.with_doc(|d| {
            d.read_rga(BLOCKS_KEY.state_key())
                .map_or(0, |l| l.visible_len())
        });
        if a_clicks == Some(1) && a_blocks == 4 {
            peer_a_saw_click = true;
        }
        while let Some(item) = peer_b.try_recv_item() {
            if let WireInboundItem::Frame { frame, .. } = item {
                if frame.kind == NvWireKind::CommandDelta {
                    replica_b
                        .submit_nv02_frame(&frame.payload)
                        .expect("apply delta");
                } else if frame.kind == NvWireKind::SceneKeyframe {
                    replica_b
                        .submit_nv02_keyframe(&frame.payload)
                        .expect("apply kf");
                }
                let txt = live_texts(replica_b.store()).join("|");
                if txt.contains("clicks=1") && txt.contains("Clicked by Peer B") {
                    peer_b_saw_click = true;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(peer_a_saw_click, "Peer A (QUIC CRDT) must see Peer B click");
    assert!(
        peer_b_saw_click,
        "Peer B (NV02) must receive CommandDelta for its click"
    );

    // Verify Peer B WireResyncState KeyframeRequest recovery!
    resync_b.on_overflowed(peer_b_session, || peer_b.request_keyframe().is_ok());
    assert!(resync_b.is_waiting_for_keyframe());
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && resync_b.is_waiting_for_keyframe() {
        if let Some(WireInboundItem::Frame { frame, .. }) = peer_b.try_recv_item()
            && frame.kind == NvWireKind::SceneKeyframe
        {
            replica_b
                .submit_nv02_keyframe(&frame.payload)
                .expect("apply resync keyframe");
            resync_b.mark_keyframe_applied();
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !resync_b.is_waiting_for_keyframe(),
        "Peer B must recover via KeyframeRequest -> SceneKeyframe"
    );

    // =========================================================================
    // Peer C: Zero-JS HTML DSD browser over real production HTTP/2 + FormRoute
    //         (real Set-Cookie token, zero custom `x-nv-live-session` header!)
    // =========================================================================
    let h2_tcp = TcpStream::connect(http_addr).await.expect("connect h2");
    let (mut h2_tx, h2_conn) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(h2_tcp))
            .await
            .expect("h2 handshake");
    tokio::spawn(async move {
        let _ = h2_conn.await;
    });

    let get_live = Request::builder()
        .method(Method::GET)
        .uri("http://localhost/rooms/live")
        .version(http::Version::HTTP_2)
        .body(Full::new(Bytes::new()))
        .expect("req");
    let live_resp = h2_tx.send_request(get_live).await.expect("send GET live");
    assert_eq!(live_resp.status(), StatusCode::OK);
    assert_eq!(
        live_resp
            .headers()
            .get("x-accel-buffering")
            .and_then(|v| v.to_str().ok()),
        Some("no")
    );
    let live_cookie = extract_cookie_pair(
        &live_resp,
        nativeview_sync_server::DEFAULT_LIVE_SESSION_COOKIE,
    )
    .expect("HTTP/2 GET /rooms/live must mint Set-Cookie live session token");
    assert_eq!(live_service.live_sessions().len(), 1);
    let mut live_body = live_resp.into_body();
    let initial_html = read_body_until(&mut live_body, "clicks=1", Duration::from_secs(2))
        .await
        .expect("initial DSD shell");
    assert!(initial_html.contains("<template shadowrootmode=\"open\">"));
    assert!(initial_html.contains("name=\"nv-sink\""));
    assert!(initial_html.contains("title=Offline Title"));
    assert!(initial_html.contains("clicks=1"));
    assert!(!initial_html.contains("<script"));

    // Concurrent HTTP/1.1 browser on the SAME production listener gets closed PRG + 303 See Other
    // while Peer C's HTTP/2 stream stays live (multi-user HTTP/2 + HTTP/1.1 isolation!).
    let h1_tcp = TcpStream::connect(http_addr).await.expect("connect h1");
    let (mut h1_tx, h1_conn) = hyper::client::conn::http1::handshake(TokioIo::new(h1_tcp))
        .await
        .expect("h1 handshake");
    tokio::spawn(async move {
        let _ = h1_conn.await;
    });
    let get_h1 = Request::builder()
        .method(Method::GET)
        .uri("/rooms/live")
        .version(http::Version::HTTP_11)
        .body(Full::new(Bytes::new()))
        .expect("h1 get");
    let h1_resp = h1_tx.send_request(get_h1).await.expect("send h1 get");
    assert_eq!(h1_resp.status(), StatusCode::OK);
    let h1_bytes = h1_resp
        .into_body()
        .collect()
        .await
        .expect("collect h1")
        .to_bytes();
    let h1_html = String::from_utf8_lossy(&h1_bytes);
    assert!(h1_html.contains("data-nv-stream-host=\"prg-fallback\""));
    assert!(!h1_html.contains("name=\"nv-sink\""));
    assert!(h1_html.ends_with(NV_STREAM_END_TRAILER));
    let post_h1_concurrent = Request::builder()
        .method(Method::POST)
        .uri("/rooms/update-title")
        .version(http::Version::HTTP_11)
        .header(ORIGIN, "http://localhost")
        .header("sec-fetch-site", "same-origin")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .body(Full::new(Bytes::from_static(b"title=Concurrent+Http1")))
        .expect("h1 concurrent post");
    let post_h1_concurrent_resp = h1_tx
        .send_request(post_h1_concurrent)
        .await
        .expect("send concurrent h1 post");
    assert_eq!(
        post_h1_concurrent_resp.status(),
        StatusCode::SEE_OTHER,
        "concurrent HTTP/1.1 browser must receive 303 See Other even while Peer C HTTP/2 is live"
    );
    // Drain Peer C's live chunk triggered by the HTTP/1.1 browser's commit.
    let h1_pushed = read_body_chunk_timeout(&mut live_body, Duration::from_secs(2))
        .await
        .expect("Peer C receives live update from HTTP/1.1 user");
    assert!(h1_pushed.contains("title=Concurrent Http1"));

    // 1. Cross-origin CSRF attack on POST /rooms/update-title -> 403 Forbidden!
    let evil_post = Request::builder()
        .method(Method::POST)
        .uri("http://localhost/rooms/update-title")
        .version(http::Version::HTTP_2)
        .header(ORIGIN, "https://evil.example")
        .header("sec-fetch-site", "cross-site")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(http::header::COOKIE, &live_cookie)
        .body(Full::new(Bytes::from_static(b"title=Hacked")))
        .expect("evil post");
    let evil_resp = h2_tx.send_request(evil_post).await.expect("send evil post");
    assert_eq!(evil_resp.status(), StatusCode::FORBIDDEN);

    // 2. Valid same-origin POST with real browser Cookie -> 204 No Content + live <slot> delta!
    let ok_post = Request::builder()
        .method(Method::POST)
        .uri("http://localhost/rooms/update-title")
        .version(http::Version::HTTP_2)
        .header(ORIGIN, "http://localhost")
        .header("sec-fetch-site", "same-origin")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(http::header::COOKIE, &live_cookie)
        .body(Full::new(Bytes::from_static(b"title=From+ZeroJS+H2")))
        .expect("ok post");
    let ok_resp = h2_tx.send_request(ok_post).await.expect("send ok post");
    assert_eq!(ok_resp.status(), StatusCode::NO_CONTENT);

    let delta_chunk = read_body_chunk_timeout(&mut live_body, Duration::from_secs(2))
        .await
        .expect("live DSD delta chunk");
    assert!(
        delta_chunk.contains("slot=\"nv-slot-board-output\"")
            && delta_chunk.contains("title=From ZeroJS H2"),
        "expected output slot update on Peer C, got: {delta_chunk}"
    );
    assert!(
        !delta_chunk.contains("title-input"),
        "StreamSlotRole::Input must NEVER be overwritten by live deltas"
    );

    // Verify Peer A and Peer B ALSO converge to "From ZeroJS H2"!
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut a_conv = false;
    let mut b_conv = false;
    while Instant::now() < deadline && !(a_conv && b_conv) {
        let _ = peer_a.pump(now_ms());
        if peer_a_room.with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()) == Some("From ZeroJS H2"))
        {
            a_conv = true;
        }
        while let Some(item) = peer_b.try_recv_item() {
            if let WireInboundItem::Frame { frame, .. } = item {
                if frame.kind == NvWireKind::CommandDelta {
                    let _ = replica_b.submit_nv02_frame(&frame.payload);
                } else if frame.kind == NvWireKind::SceneKeyframe {
                    let _ = replica_b.submit_nv02_keyframe(&frame.payload);
                }
                if live_texts(replica_b.store())
                    .join("|")
                    .contains("title=From ZeroJS H2")
                {
                    b_conv = true;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(a_conv, "Peer A must converge to Zero-JS form update");
    assert!(b_conv, "Peer B must converge to Zero-JS form update");

    // =========================================================================
    // 0-JS Cursor Guard + Abrupt Disconnect PeerLeft Verification
    // =========================================================================
    // Connect observer Peer D over QUIC to verify Peer A's cursor presence & abrupt eviction.
    let peer_d_room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        room_id,
        PeerId::new(104),
    ));
    let peer_d_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "peer-d-crdt".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_d_cfg = NvWireClientConfig::new("peer-d-crdt", "peer-d").with_cert_sha256(cert_sha);
    let mut peer_d = WireSyncTransport::connect_sync(
        peer_d_room.clone(),
        peer_d_uri,
        peer_d_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("peer D connect");

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && peer_d_room.status() != RoomStatus::Connected {
        let _ = peer_d.pump(now_ms());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(peer_d_room.status(), RoomStatus::Connected);

    // Peer A establishes its initial presence slot (coarse membership change: online 0 -> 1).
    let base_ts = now_ms();
    peer_a_room.set_local_cursor(10.0, 20.0);
    let _ = peer_a.pump(base_ts);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && peer_d_room.remote_cursors().is_empty() {
        let _ = peer_a.pump(now_ms() + 100);
        let _ = peer_d.pump(now_ms() + 100);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        !peer_d_room.remote_cursors().is_empty(),
        "Peer D must observe Peer A's initial cursor via QUIC presence datagrams"
    );
    // Drain the single coarse membership update (online 0 -> 1) if emitted on Peer C.
    let _ = read_body_chunk_timeout(&mut live_body, Duration::from_millis(120)).await;

    // Now Peer A blasts 15 pure cursor-only moves at ~30 Hz (zero meta/membership changes).
    let burst_ts = now_ms() + 500;
    for step in 1..=15u64 {
        peer_a_room.set_local_cursor(10.0 + step as f32 * 5.0, 20.0 + step as f32 * 3.0);
        let _ = peer_a.pump(burst_ts + step * 40);
        let _ = peer_d.pump(burst_ts + step * 40);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Critical 0-JS Guard: Peer C's HTTP/2 stream MUST emit ZERO chunks during Peer A's cursor burst!
    let spurious = read_body_chunk_timeout(&mut live_body, Duration::from_millis(150)).await;
    assert!(
        spurious.is_none(),
        "0-JS HtmlDsdProjection must NEVER emit live updates on 30 Hz cursor bursts, got: {spurious:?}"
    );

    // Abruptly kill Peer A (no LeaveRoom, no PeerLeft) -> server PeerDisconnected broadcasts PeerLeft!
    peer_a.abort_abrupt();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !peer_d_room.remote_cursors().is_empty() {
        let _ = peer_d.pump(now_ms() + 2_000);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        peer_d_room.remote_cursors().is_empty(),
        "Peer A abrupt disconnect must broadcast reliable PeerLeft and evict ghost cursor"
    );
    // Drain the 1 coarse membership change chunk (PeerLeft) if emitted on Peer C.
    let _ = read_body_chunk_timeout(&mut live_body, Duration::from_millis(150)).await;

    // =========================================================================
    // Compaction Cap -> NV_STREAM_END_TRAILER + 303 See Other + RAII cleanup
    // =========================================================================
    // Drive remaining POST updates until max_live_updates closes Peer C's HTTP/2 stream!
    let mut saw_trailer = false;
    for i in 1..=6usize {
        let body_str = format!("title=Compact+Step+{i}");
        let req = Request::builder()
            .method(Method::POST)
            .uri("http://localhost/rooms/update-title")
            .version(http::Version::HTTP_2)
            .header(ORIGIN, "http://localhost")
            .header("sec-fetch-site", "same-origin")
            .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
            .header(http::header::COOKIE, &live_cookie)
            .body(Full::new(Bytes::from(body_str)))
            .expect("compact post");
        let resp = h2_tx.send_request(req).await.expect("send compact post");
        if resp.status() == StatusCode::SEE_OTHER {
            assert_eq!(
                resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()),
                Some("/rooms/live")
            );
            break;
        }
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
        if let Some(chunk) = read_body_chunk_timeout(&mut live_body, Duration::from_secs(2)).await
            && chunk.contains(NV_STREAM_END_TRAILER)
        {
            saw_trailer = true;
            break;
        }
    }
    assert!(
        saw_trailer,
        "crossing max_live_updates must close Peer C's HTTP/2 stream with NV_STREAM_END_TRAILER"
    );
    drop(live_body);

    // Wait briefly for the RAII `LiveSessionGuard` to unregister Peer C's compacted stream (0 leaks!).
    let cleanup_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < cleanup_deadline && !live_service.live_sessions().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        live_service.live_sessions().len(),
        0,
        "compacted HTTP/2 stream must auto-unregister from LiveSessionRegistry via RAII Drop guard"
    );

    // Next POST MUST return 303 See Other (never 204 after compaction!).
    let post_after = Request::builder()
        .method(Method::POST)
        .uri("http://localhost/rooms/update-title")
        .version(http::Version::HTTP_2)
        .header(ORIGIN, "http://localhost")
        .header("sec-fetch-site", "same-origin")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(http::header::COOKIE, &live_cookie)
        .body(Full::new(Bytes::from_static(b"title=After+Compaction")))
        .expect("post after");
    let resp_after = h2_tx
        .send_request(post_after)
        .await
        .expect("send post after");
    assert_eq!(
        resp_after.status(),
        StatusCode::SEE_OTHER,
        "POST after compaction cap must flip from 204 to 303 See Other"
    );
    assert_eq!(
        resp_after
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("/rooms/live")
    );

    let _ = http_shutdown.send(());
    peer_b.shutdown();
    drop(peer_d);
    sync_wire.shutdown();
    wire_server.shutdown();
}
