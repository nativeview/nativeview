use super::*;

// ============================================================================
// P2 #16 & #17: HtmlDsdProjection resync guard, slot style parity, WireSyncTransport resilience
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p2_16_and_p2_17_dsd_resync_guard_slot_style_parity_and_wire_transport_resilience() {
    // 1. P2 #16: emit_resync before emit_initial returns ShellNotStarted.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (slot, child);
    {
        let mut tx = store.tx();
        slot = tx.create();
        tx.edit::<StreamBoundary>(slot)
            .stream_slot("styled-slot")
            .slot_role(Some(StreamSlotRole::Output));
        tx.edit::<Visual>(slot).opacity(0.75);
        tx.edit::<DebugId>(slot).test_id("styled-slot-tid");
        child = tx.create();
        tx.edit::<TextContent>(child).text("V1");
        tx.set_children(slot, &[child]);
        tx.set_children(NodeId::ROOT, &[slot]);
        tx.commit_into(&mut changes);
    }

    let mut cfg = HtmlDsdConfig::default();
    cfg.mode = StreamingMode::ZeroJsLiveStream;
    let mut uninit_proj = HtmlDsdProjection::new(WebBackend::new(), cfg.clone());
    let resync_err = uninit_proj
        .emit_resync(&store)
        .expect_err("emit_resync before emit_initial must error");
    assert!(
        matches!(
            resync_err,
            nativeview_sync_server::SyncServerError::Streaming(StreamingError::ShellNotStarted)
        ),
        "expected ShellNotStarted, got {resync_err:?}"
    );

    // 2. P2 #16: Boundary-node style + data-testid preserved in live Light DOM chunks (no nested <slot>).
    let mut proj = HtmlDsdProjection::new(WebBackend::new(), cfg);
    let init_html = String::from_utf8(
        proj.emit_initial(&store)
            .expect("init")
            .expect("initial bytes")
            .into_bytes()
            .to_vec(),
    )
    .expect("utf8");
    assert!(init_html.contains("data-testid=\"styled-slot-tid\""));

    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(child).text("V2");
        tx.commit_into(&mut changes);
    }
    let chunk_html = String::from_utf8(
        proj.emit_commit(&store, &changes)
            .expect("commit")
            .expect("chunk")
            .into_bytes()
            .to_vec(),
    )
    .expect("utf8");
    assert!(chunk_html.contains("V2"));
    assert!(
        chunk_html.contains("data-testid=\"styled-slot-tid\""),
        "live Light DOM chunk must preserve boundary node data-testid: {chunk_html}"
    );
    assert!(
        !chunk_html.contains("<slot"),
        "live Light DOM chunk must NOT emit nested <slot>: {chunk_html}"
    );

    // 3. P2 #17: WireSyncTransport survives malformed inbound CrdtDelta and flushes LeaveRoom gracefully.
    let room_id = RoomId::of("reg-wire-resilience");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id)).expect("create room");
    let token = generate_bearer_token();
    let wire = Arc::new(
        NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic"),
            "127.0.0.1:0".parse().expect("wss"),
            token.clone(),
        ))
        .await
        .expect("bind"),
    );
    let sync_srv = SyncWireServer::attach(
        Arc::clone(&wire),
        registry.clone(),
        None,
        SyncWireServerConfig::default(),
    )
    .expect("attach");

    let room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        room_id,
        PeerId::new(77),
    ));
    let mut transport = WireSyncTransport::connect_sync(
        room.clone(),
        quic_uri(wire.quic_addr().port(), &token, wire.cert_sha256()),
        NvWireClientConfig::new(token, "resilient-client").with_cert_sha256(wire.cert_sha256()),
        ReconnectConfig::default(),
        None,
    )
    .expect("connect");
    let wait_live = Instant::now() + Duration::from_secs(2);
    while room.status() != RoomStatus::Connected && Instant::now() < wait_live {
        let _ = transport.pump(now_ms());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(room.status(), RoomStatus::Connected);
    assert_eq!(registry.room_peer_count(room_id), 1);

    // Inject a malformed CrdtDelta frame directly to the client, followed by a valid mutation!
    let bad_wire = NvWireFrame::new(NvWireKind::CrdtDelta, 999, vec![0xDE, 0xAD, 0xBE, 0xEF])
        .with_channel(NvWireChannel::StateSync)
        .encode()
        .expect("enc");
    let _ = wire.send_raw_reliable_to_peer(1, NvWireKind::CrdtDelta, Bytes::from(bad_wire));
    let after_val = "AfterMalformed".to_owned();
    sync_srv
        .mutate_room_doc(room_id, |doc| {
            Ok(vec![doc.set_lww(
                TITLE_KEY.state_key(),
                &after_val,
                now_ms(),
            )?])
        })
        .expect("mutate");

    let mut total_malformed = 0usize;
    let wait_val = Instant::now() + Duration::from_secs(2);
    while Instant::now() < wait_val {
        let stats = transport
            .pump(now_ms())
            .expect("pump must survive malformed frame");
        total_malformed += stats.malformed_in;
        let cur = room.with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned));
        if total_malformed >= 1 && cur.as_deref() == Some("AfterMalformed") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        total_malformed >= 1,
        "malformed inbound frame must be counted in stats.malformed_in"
    );
    let final_val = room.with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned));
    assert_eq!(
        final_val.as_deref(),
        Some("AfterMalformed"),
        "valid frame after malformed frame must still be delivered"
    );

    // Graceful flush-and-disconnect delivers LeaveRoom immediately with zero thread::sleep.
    let start = Instant::now();
    let _ = transport.disconnect_graceful(now_ms());
    let wait_gone = Instant::now() + Duration::from_secs(2);
    while registry.room_peer_count(room_id) != 0 && Instant::now() < wait_gone {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(registry.room_peer_count(room_id), 0);
    assert!(start.elapsed() < Duration::from_secs(2));

    sync_srv.shutdown();
    wire.shutdown();
}

// ============================================================================
// Round-2 P1 #1: disconnect_graceful flushes queued SyncDelta + LeaveRoom in FIFO order
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2_p1_1_disconnect_graceful_flushes_queued_sync_delta_and_leave_room_in_fifo_order() {
    let room_id = RoomId::of("r2-flush-and-close");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id)).expect("create room");
    let token = generate_bearer_token();
    let wire = Arc::new(
        NvWireServer::bind_async(NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic"),
            "127.0.0.1:0".parse().expect("wss"),
            token.clone(),
        ))
        .await
        .expect("bind"),
    );
    let sync_srv = SyncWireServer::attach(
        Arc::clone(&wire),
        registry.clone(),
        None,
        SyncWireServerConfig::default(),
    )
    .expect("attach");

    // Repeat 5 rounds across QUIC & WS so any rpc_out_tx/outbound_rx shutdown race surfaces.
    for round in 0..5u64 {
        let room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
            room_id,
            PeerId::new(500 + round),
        ));
        let uri = if round % 2 == 0 {
            quic_uri(wire.quic_addr().port(), &token, wire.cert_sha256())
        } else {
            NvWireUri {
                host: "127.0.0.1".to_owned(),
                quic_port: None,
                wss_port: Some(wire.wss_addr().port()),
                token: token.clone(),
                cert_sha256: Some(wire.cert_sha256()),
                transport: NvWireTransportKind::Wss,
                path: "/nativeview-wire".to_owned(),
                width: None,
                height: None,
            }
        };
        let mut transport = WireSyncTransport::connect_sync(
            room.clone(),
            uri,
            NvWireClientConfig::new(token.clone(), format!("flush-peer-{round}"))
                .with_cert_sha256(wire.cert_sha256()),
            ReconnectConfig::default(),
            None,
        )
        .expect("connect");

        let wait_connected = Instant::now() + Duration::from_secs(2);
        while room.status() != RoomStatus::Connected && Instant::now() < wait_connected {
            let _ = transport.pump(now_ms());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(room.status(), RoomStatus::Connected);

        // Mutate locally and IMMEDIATELY call `disconnect_graceful` (enqueuing SyncDelta +
        // LeaveRoom + FlushAndClose back-to-back with zero intermediate pump or sleep!).
        let expected = format!("FinalBeforeLeave-{round}");
        room.set_lww(TITLE_KEY, &expected).expect("local set_lww");
        transport
            .disconnect_graceful(now_ms())
            .expect("disconnect_graceful");

        let wait_observed = Instant::now() + Duration::from_secs(2);
        while Instant::now() < wait_observed {
            let cur = registry.with_room_doc(room_id, |doc| {
                doc.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned)
            });
            if cur.flatten().as_deref() == Some(expected.as_str())
                && registry.room_peer_count(room_id) == 0
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let observed = registry
            .with_room_doc(room_id, |doc| {
                doc.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned)
            })
            .flatten();
        assert_eq!(
            observed.as_deref(),
            Some(expected.as_str()),
            "round {round}: SyncDelta queued immediately before disconnect_graceful must reach server"
        );
        assert_eq!(
            registry.room_peer_count(room_id),
            0,
            "round {round}: LeaveRoom must cleanly remove peer"
        );
    }

    sync_srv.shutdown();
    wire.shutdown();
}

// ============================================================================
// Round-2 P1 #2: UiHostSessionHandle::close / LiveStreamHandle::close unblock saturated output
// ============================================================================

#[tokio::test]
async fn r2_p1_2_close_unblocks_saturated_output_tx_and_stalled_http2_stream_immediately() {
    use http_body_util::BodyExt as _;
    use nativeview_sync_server::open_html_dsd_stream;

    let room_id = RoomId::of("r2-saturated-close");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id)).expect("create room");

    // Part A: UiHostSessionHandle::close() while `output_tx` is 100% saturated and receiver is held.
    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 1,
    })
    .expect("pool");
    let sub = registry
        .open_ui_subscription(
            room_id,
            &nativeview_sync::Person::anonymous(),
            PresenceSubscription::None,
            now_ms(),
        )
        .expect("sub");
    let (_init, handle) = pool
        .spawn_session(
            sub,
            simple_factory(),
            nativeview_sync_server::NvWireProjection::new,
            2,
            None,
            |_| {},
        )
        .await
        .expect("spawn");
    assert_eq!(pool.available_permits(), 0);

    // Mutate room 8 times while NEVER polling `handle.output_rx` so `run_ui_host_session` parks
    // inside `send_output_or_shutdown(&output_tx, ...)`.
    let mut out = Vec::new();
    for i in 0..8usize {
        let val = format!("SaturateA-{i}");
        registry
            .mutate_room_doc(
                room_id,
                |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &val, now_ms())?]),
                &mut out,
            )
            .expect("mutate");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let close_start = Instant::now();
    handle.close();
    // Hold `handle` (keeping `output_rx` open!) and assert shutdown still frees the pool permit.
    let deadline = Instant::now() + Duration::from_secs(2);
    while pool.available_permits() != 1 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        pool.available_permits(),
        1,
        "UiHostSessionHandle::close() must unblock full output_tx and reclaim pool permit"
    );
    assert!(close_start.elapsed() < Duration::from_millis(750));
    drop(handle);

    // Part B: LiveStreamHandle::close() while HTTP/2 stream `tx` AND `output_tx` are saturated.
    let mut dsd_cfg = HtmlDsdConfig::default();
    dsd_cfg.keepalive_interval = Duration::ZERO;
    dsd_cfg.max_live_updates = 64;
    let (resp, stream_handle) = open_html_dsd_stream(
        Version::HTTP_2,
        true,
        room_id,
        &nativeview_sync::Person::anonymous(),
        &registry,
        &pool,
        simple_factory(),
        || {
            let mut b = WebBackend::new();
            nativeview_web_html_web::register_web_html_systems(b.table_registry_mut());
            b
        },
        dsd_cfg,
        2,
    )
    .await
    .expect("open h2 stream");
    assert_eq!(pool.available_permits(), 0);

    for i in 0..10usize {
        let val = format!("SaturateB-{i}");
        registry
            .mutate_room_doc(
                room_id,
                |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &val, now_ms())?]),
                &mut out,
            )
            .expect("mutate");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    // Call `stream_handle.close()` while STILL holding `resp` (not yet polling its body).
    let close_h2_start = Instant::now();
    stream_handle.close();
    let deadline2 = Instant::now() + Duration::from_secs(2);
    while pool.available_permits() != 1 && Instant::now() < deadline2 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        pool.available_permits(),
        1,
        "LiveStreamHandle::close() must terminate stalled HTTP/2 forwarder and reclaim pool permit"
    );
    assert!(close_h2_start.elapsed() < Duration::from_millis(750));

    // Draining `resp`'s body now terminates cleanly (sender dropped) instead of hanging.
    let _collected = tokio::time::timeout(Duration::from_secs(2), resp.into_body().collect())
        .await
        .expect("closed HTTP/2 body must terminate cleanly")
        .expect("collect body");
}

// ============================================================================
// Round-2 P2 #1: Empty `live_cookie_name` omits `Set-Cookie` completely
// ============================================================================

#[tokio::test]
async fn r2_p2_1_empty_live_cookie_name_omits_set_cookie_header() {
    let room_id = RoomId::of("r2-empty-cookie-name");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id)).expect("create room");
    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 4,
    })
    .expect("pool");
    let rpc = RpcRegistry::<(), (), CborCodec>::builder().build();
    let server = Server::new(
        (),
        rpc,
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://app.example"]),
        ServerConfig::default(),
    );

    let mut cfg = SyncLiveHttpConfig::new("/rooms/live", room_id);
    cfg.live_cookie_name = String::new();
    let svc = SyncLiveHttpService::new(
        server,
        registry,
        pool,
        simple_factory(),
        Arc::new(WebBackend::new),
        cfg,
    );

    for version in [Version::HTTP_2, Version::HTTP_11] {
        let resp = svc
            .call(
                Request::builder()
                    .method(Method::GET)
                    .version(version)
                    .uri("/rooms/live")
                    .body(Full::new(Bytes::new()))
                    .expect("req"),
            )
            .await
            .expect("infallible");
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            resp.headers().get(SET_COOKIE).is_none(),
            "empty live_cookie_name must never emit a nameless Set-Cookie header on {version:?}"
        );
    }
}
