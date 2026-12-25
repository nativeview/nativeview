use super::*;

// ============================================================================
// P0 #2: GET <live_path> AuthResolver (async + Bearer strips Cookie + 0 permits)
// ============================================================================

#[tokio::test]
async fn p0_2_live_path_auth_async_resolver_and_bearer_strips_cookie() {
    #[derive(Clone)]
    struct AsyncAuth {
        saw_cookie_on_bearer: Arc<AtomicBool>,
    }

    impl AuthResolver<(), String> for AsyncAuth {
        fn try_resolve_sync(
            &self,
            _state: &(),
            _headers: &HeaderMap,
        ) -> Option<Result<String, AuthError>> {
            // Force the async path exclusively.
            None
        }

        fn resolve<'a>(
            &'a self,
            _state: &'a (),
            headers: &'a HeaderMap,
        ) -> Pin<Box<dyn core::future::Future<Output = Result<String, AuthError>> + Send + 'a>>
        {
            let saw_cookie = Arc::clone(&self.saw_cookie_on_bearer);
            let auth_hdr = headers
                .get(AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let has_cookie = headers.contains_key(COOKIE);
            Box::pin(async move {
                tokio::task::yield_now().await;
                if auth_hdr.as_deref() == Some("Bearer valid-async-tok") {
                    if has_cookie {
                        saw_cookie.store(true, Ordering::Release);
                    }
                    return Ok("alice".to_owned());
                }
                Err(AuthError::unauthenticated("missing valid bearer token"))
            })
        }
    }

    let room_id = RoomId::of("reg-auth-room");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id));
    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 2,
    })
    .expect("pool");
    let saw_cookie = Arc::new(AtomicBool::new(false));
    let rpc = RpcRegistry::<(), String, CborCodec>::builder().build();
    let server = Server::new(
        (),
        rpc,
        AsyncAuth {
            saw_cookie_on_bearer: Arc::clone(&saw_cookie),
        },
        CsrfPolicy::allow_origins(["https://app.example"]),
        ServerConfig::default(),
    );

    let live_svc = SyncLiveHttpService::new(
        server,
        registry,
        pool.clone(),
        simple_factory(),
        Arc::new(WebBackend::new),
        SyncLiveHttpConfig::new("/rooms/live", room_id),
    );

    // 1. Unauthenticated GET -> 401 and ZERO UiHostPool permits consumed.
    let unauth_req = Request::builder()
        .method(Method::GET)
        .version(Version::HTTP_2)
        .uri("/rooms/live")
        .body(Full::new(Bytes::new()))
        .expect("req");
    let unauth_resp = live_svc.call(unauth_req).await.expect("infallible");
    assert_eq!(unauth_resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        pool.available_permits(),
        2,
        "401 must not allocate a UiHostPool session"
    );

    // 2. Duplicate Authorization header -> fails closed 403 Forbidden (consistent with CsrfPolicy).
    let dup_req = Request::builder()
        .method(Method::GET)
        .version(Version::HTTP_2)
        .uri("/rooms/live")
        .header(AUTHORIZATION, "Bearer valid-async-tok")
        .header(AUTHORIZATION, "Bearer second-tok")
        .body(Full::new(Bytes::new()))
        .expect("req");
    let dup_resp = live_svc.call(dup_req).await.expect("infallible");
    assert_eq!(dup_resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(pool.available_permits(), 2);

    // 3. Valid Bearer + Cookie -> async resolver succeeds AND Cookie was stripped before resolve().
    let ok_req = Request::builder()
        .method(Method::GET)
        .version(Version::HTTP_2)
        .uri("/rooms/live")
        .header(AUTHORIZATION, "Bearer valid-async-tok")
        .header(COOKIE, "session=attacker-cookie")
        .body(Full::new(Bytes::new()))
        .expect("req");
    let ok_resp = live_svc.call(ok_req).await.expect("infallible");
    assert_eq!(ok_resp.status(), StatusCode::OK);
    assert!(
        !saw_cookie.load(Ordering::Acquire),
        "Cookie MUST be stripped before AuthResolver when Authorization: Bearer is present"
    );
    assert_eq!(pool.available_permits(), 1);
    drop(ok_resp);

    let deadline = Instant::now() + Duration::from_secs(2);
    while pool.available_permits() != 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(pool.available_permits(), 2);
}

// ============================================================================
// P0 #4 + P1 #9: Multi-user HTTP/2 + HTTP/1.1 isolation, early body drop, full control_tx close
// ============================================================================

#[tokio::test]
async fn p0_4_and_p1_9_multi_user_live_isolation_body_drop_and_full_control_shutdown() {
    let room_id = RoomId::of("reg-multi-user");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id));
    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 4,
    })
    .expect("pool");

    let mut rpc_builder = RpcRegistry::<RoomRegistry, (), CborCodec>::builder();
    rpc_builder.register_with_form::<UpdateTitle, _, _>(
        |cx: Cx<RoomRegistry, ()>, req: TitleForm| async move {
            let mut out = Vec::new();
            let _ = cx.state.mutate_room_doc(
                RoomId::of("reg-multi-user"),
                |doc| {
                    Ok(vec![doc.set_lww(
                        TITLE_KEY.state_key(),
                        &req.title,
                        now_ms(),
                    )?])
                },
                &mut out,
            );
            Ok(OkRes { ok: true })
        },
    );
    let rpc = rpc_builder.build();
    let cfg = ServerConfig::default()
        .with_form_route::<UpdateTitle>("/rooms/update-title", "/rooms/live");
    let server = Server::new(
        registry.clone(),
        rpc,
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://app.example"]),
        cfg,
    );
    let svc = SyncLiveHttpService::new(
        server,
        registry.clone(),
        pool.clone(),
        simple_factory(),
        Arc::new(WebBackend::new),
        SyncLiveHttpConfig::new("/rooms/live", room_id),
    );

    // Open HTTP/2 User A and HTTP/2 Tab B, plus HTTP/1.1 User C.
    let resp_a = svc
        .call(
            Request::builder()
                .method(Method::GET)
                .version(Version::HTTP_2)
                .uri("/rooms/live")
                .body(Full::new(Bytes::new()))
                .expect("req a"),
        )
        .await
        .expect("ok");
    let tok_a = extract_set_cookie_value(&resp_a, DEFAULT_LIVE_SESSION_COOKIE)
        .filter(|s| !s.is_empty())
        .expect("User A must receive minted live cookie");

    let resp_b = svc
        .call(
            Request::builder()
                .method(Method::GET)
                .version(Version::HTTP_2)
                .uri("/rooms/live")
                .body(Full::new(Bytes::new()))
                .expect("req b"),
        )
        .await
        .expect("ok");
    let tok_b = extract_set_cookie_value(&resp_b, DEFAULT_LIVE_SESSION_COOKIE)
        .filter(|s| !s.is_empty())
        .expect("Tab B must receive distinct live cookie");
    assert_ne!(tok_a, tok_b, "per-stream tokens must be unique");

    let resp_c = svc
        .call(
            Request::builder()
                .method(Method::GET)
                .version(Version::HTTP_11)
                .uri("/rooms/live")
                .body(Full::new(Bytes::new()))
                .expect("req c"),
        )
        .await
        .expect("ok");
    assert_eq!(resp_c.status(), StatusCode::OK);
    let set_cookie_c = resp_c
        .headers()
        .get(SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        set_cookie_c.contains("Max-Age=0"),
        "HTTP/1.1 GET must clear stale live session cookie, got {set_cookie_c:?}"
    );
    assert_eq!(svc.live_sessions().len(), 2);
    // HTTP/1.1 closed immediately via `session.close()`; wait briefly for the worker to drop its permit.
    let h1_reclaim = Instant::now() + Duration::from_secs(2);
    while pool.available_permits() != 2 && Instant::now() < h1_reclaim {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(pool.available_permits(), 2);

    // User A POST (Cookie) -> 204.
    let post_a = svc
        .call(
            Request::builder()
                .method(Method::POST)
                .version(Version::HTTP_2)
                .uri("/rooms/update-title")
                .header(ORIGIN, "https://app.example")
                .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
                .header(COOKIE, format!("{DEFAULT_LIVE_SESSION_COOKIE}={tok_a}"))
                .body(Full::new(Bytes::from_static(b"title=FromA")))
                .expect("post a"),
        )
        .await
        .expect("ok");
    assert_eq!(post_a.status(), StatusCode::NO_CONTENT);

    // Tab B POST (query param overrides cookie!) -> 204.
    let post_b = svc
        .call(
            Request::builder()
                .method(Method::POST)
                .version(Version::HTTP_2)
                .uri(format!(
                    "/rooms/update-title?{DEFAULT_LIVE_SESSION_QUERY}={tok_b}"
                ))
                .header(ORIGIN, "https://app.example")
                .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
                .header(COOKIE, format!("{DEFAULT_LIVE_SESSION_COOKIE}=bogus"))
                .body(Full::new(Bytes::from_static(b"title=FromB")))
                .expect("post b"),
        )
        .await
        .expect("ok");
    assert_eq!(post_b.status(), StatusCode::NO_CONTENT);

    // User C POST (HTTP/1.1, no live token) -> 303 See Other (NOT hijacked by A or B!).
    let post_c = svc
        .call(
            Request::builder()
                .method(Method::POST)
                .version(Version::HTTP_11)
                .uri("/rooms/update-title")
                .header(ORIGIN, "https://app.example")
                .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
                .body(Full::new(Bytes::from_static(b"title=FromC")))
                .expect("post c"),
        )
        .await
        .expect("ok");
    assert_eq!(post_c.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        post_c.headers().get(LOCATION).and_then(|v| v.to_str().ok()),
        Some("/rooms/live")
    );

    // Early HTTP/2 client disconnect: drop resp_a WITHOUT reading further -> permit & registry entry reclaimed!
    drop(resp_a);
    let deadline = Instant::now() + Duration::from_secs(2);
    while (pool.available_permits() != 3 || svc.live_sessions().len() != 1)
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        pool.available_permits(),
        3,
        "dropped HTTP/2 stream must reclaim UiHostPool permit"
    );
    assert_eq!(
        svc.live_sessions().len(),
        1,
        "dropped HTTP/2 stream must unregister live token"
    );

    // User A's next POST with old cookie now cleanly gets 303 See Other.
    let post_a_after = svc
        .call(
            Request::builder()
                .method(Method::POST)
                .version(Version::HTTP_2)
                .uri("/rooms/update-title")
                .header(ORIGIN, "https://app.example")
                .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
                .header(COOKIE, format!("{DEFAULT_LIVE_SESSION_COOKIE}={tok_a}"))
                .body(Full::new(Bytes::from_static(b"title=AfterDrop")))
                .expect("post a after"),
        )
        .await
        .expect("ok");
    assert_eq!(post_a_after.status(), StatusCode::SEE_OTHER);

    drop(resp_b);
    let deadline2 = Instant::now() + Duration::from_secs(2);
    while (pool.available_permits() != 4 || !svc.live_sessions().is_empty())
        && Instant::now() < deadline2
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(pool.available_permits(), 4);
    assert!(svc.live_sessions().is_empty());

    // P1 #9: Closing a UiHostSessionHandle while `control_tx` is 100% full MUST still reclaim permit!
    let tiny_pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 1,
    })
    .expect("tiny pool");
    let sub = registry
        .open_ui_subscription(
            room_id,
            &nativeview_sync::Person::anonymous(),
            PresenceSubscription::None,
            now_ms(),
        )
        .expect("sub");
    let (_init, handle) = tiny_pool
        .spawn_session(
            sub,
            simple_factory(),
            nativeview_sync_server::NvWireProjection::new,
            4,
            None,
            |_| {},
        )
        .await
        .expect("spawn");
    assert_eq!(tiny_pool.available_permits(), 0);
    for _ in 0..128 {
        if handle
            .control_tx
            .try_send(UiHostControl::KeyframeRequest)
            .is_err()
        {
            break;
        }
    }
    handle.close();
    let deadline3 = Instant::now() + Duration::from_secs(2);
    while tiny_pool.available_permits() != 1 && Instant::now() < deadline3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        tiny_pool.available_permits(),
        1,
        "shutdown watch must preempt a saturated control_tx and release the pool permit"
    );
}

// ============================================================================
// P0 #5 + P1 #10: Thin-client backpressure coalescing + saturated pool eviction off-loop
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p0_5_and_p1_10_thin_client_backpressure_evicts_and_pool_overload_does_not_block_crdt() {
    let room_id = RoomId::of("reg-thin-bp");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id));

    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 1,
    })
    .expect("pool");
    let thin_selector = Arc::new(move |info: &nativeview_sync_server::PeerConnectInfo| {
        (info.bearer_token == "thin-peer").then(|| (room_id, simple_factory()))
    });
    let wire_cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        "",
    )
    .with_token_verifier(Arc::new(|tok: &str| {
        tok == "thin-peer" || tok == "crdt-peer"
    }))
    .with_peer_outbound_cap(2)
    .with_slow_peer_timeout(Duration::from_millis(200));

    let wire = Arc::new(NvWireServer::bind_async(wire_cfg).await.expect("bind"));
    let sync_srv = SyncWireServer::attach(
        Arc::clone(&wire),
        registry.clone(),
        Some(pool.clone()),
        SyncWireServerConfig::default()
            .with_presence_tick_interval(Duration::from_millis(20))
            .with_thin_client_selector(thin_selector),
    )
    .expect("attach");

    // 1. Connect stalled thin client over raw WS and STOP reading after HelloAck.
    let ws_url = format!("ws://{}/nativeview-wire", wire.wss_addr());
    let (mut ws_stalled, _) = tokio_tungstenite::connect_async(&ws_url).await.expect("ws");
    let hello = NvWireFrame::new(
        NvWireKind::Hello,
        0,
        nativeview_wire::NvWireHello::new("thin-peer", "stalled-thin")
            .encode()
            .expect("hello"),
    )
    .encode()
    .expect("enc");
    ws_stalled
        .send(tokio_tungstenite::tungstenite::Message::Binary(
            hello.into(),
        ))
        .await
        .expect("send hello");
    let _ack = tokio::time::timeout(Duration::from_secs(2), ws_stalled.next())
        .await
        .expect("ack");

    let wait_permit = Instant::now() + Duration::from_secs(2);
    while pool.available_permits() != 0 && Instant::now() < wait_permit {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(pool.available_permits(), 0);

    // 2. While pool is saturated (0 permits), connect a SECOND thin client -> MUST be evicted
    //    cleanly by off-loop `attach_thin_client_session` without blocking a CRDT peer!
    let thin2 = NvWireClient::connect_ws(
        &ws_url,
        &NvWireClientConfig::new("thin-peer", "rejected-thin"),
    )
    .await
    .expect("ws connect thin2");

    let crdt_room = RoomHandle::from_client(nativeview_sync::SyncClient::with_peer_id(
        room_id,
        PeerId::new(42),
    ));
    let mut crdt = WireSyncTransport::connect_sync(
        crdt_room.clone(),
        quic_uri(wire.quic_addr().port(), "crdt-peer", wire.cert_sha256()),
        NvWireClientConfig::new("crdt-peer", "crdt").with_cert_sha256(wire.cert_sha256()),
        ReconnectConfig::default(),
        None,
    )
    .expect("crdt connect");
    let join_deadline = Instant::now() + Duration::from_secs(2);
    while crdt_room.status() != RoomStatus::Connected && Instant::now() < join_deadline {
        let _ = crdt.pump(now_ms());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(crdt_room.status(), RoomStatus::Connected);

    let evict_thin2 = Instant::now() + Duration::from_secs(2);
    while thin2.is_connected() && Instant::now() < evict_thin2 {
        let _ = thin2.recv_frame_async(Duration::from_millis(25)).await;
    }
    assert!(
        !thin2.is_connected(),
        "PoolOverloaded thin client must be evicted"
    );

    // 3. Flood 64 KiB mutations while stalled thin1 never reads so the loopback TCP buffer fills,
    //    backpressure coalesces without spinning, and thin1 evicts at slow_peer_timeout!
    //    How much the kernel buffers differs (Linux grows a loopback socket to about 10 MiB), so the
    //    flood lasts until the eviction, within a bound far above every such buffer.
    let pad = "F".repeat(64 * 1024);
    for i in 0..1_000usize {
        if wire.metrics().slow_peers_evicted > 0 {
            break;
        }
        let val = format!("{pad}-{i:04}");
        let _ = sync_srv.mutate_room_doc(room_id, |doc| {
            Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &val, now_ms())?])
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let evict_deadline = Instant::now() + Duration::from_secs(3);
    while (wire.metrics().slow_peers_evicted < 1 || pool.available_permits() != 1)
        && Instant::now() < evict_deadline
    {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        wire.metrics().slow_peers_evicted,
        1,
        "stalled thin client must increment slow_peers_evicted exactly once"
    );
    assert_eq!(
        pool.available_permits(),
        1,
        "evicted thin client must release UiHostPool permit"
    );

    drop(ws_stalled);
    let _ = crdt.disconnect_graceful(now_ms());
    sync_srv.shutdown();
    wire.shutdown();
}
