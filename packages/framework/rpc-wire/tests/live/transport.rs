use super::*;

#[tokio::test]
async fn live_quic_webtransport_wss_roundtrip_out_of_order_auth_override_and_cancel() {
    let state = AppState::default();
    let rpc_server = build_demo_server(state.clone(), ServerConfig::default());
    let wire_cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic addr"),
        "127.0.0.1:0".parse().expect("wss addr"),
        "unused-static",
    )
    .with_token_verifier(Arc::new(|tok: &str| {
        tok.starts_with("user_") || tok.starts_with("tok_")
    }));
    let wire_server = NvWireServer::bind_async(wire_cfg)
        .await
        .expect("bind wire server");
    let wire_rpc = WireRpcServer::attach(
        &wire_server,
        rpc_server,
        WireRpcServerConfig {
            max_concurrent_calls_per_peer: 4,
            ..WireRpcServerConfig::default()
        },
    )
    .expect("attach wire rpc");

    let cert = wire_server.cert_sha256();
    let client_cfg = NvWireClientConfig::new("user_alice", "test-client").with_cert_sha256(cert);

    // 1. Raw QUIC (`nv-wire-2` dedicated stream 1)
    let quic_client = NvWireClient::connect_quic(wire_server.quic_addr(), &client_cfg)
        .await
        .expect("connect quic");
    assert!(
        quic_client.has_dedicated_rpc_stream(),
        "QUIC must negotiate dedicated stream 1"
    );
    let quic_tx =
        WireTransport::from_owned_wire_client(quic_client, WireTransportConfig::default())
            .expect("quic transport");

    // Per-peer default Bearer auth (`user_alice`)
    let who = call::<WhoAmI>(&quic_tx, &()).await.expect("whoami quic");
    assert_eq!(who.value, "user_alice");

    // Typed domain error round-trip
    let domain_err = call::<CreateIssue>(
        &quic_tx,
        &CreateIssueReq {
            title: "   ".to_owned(),
        },
    )
    .await
    .expect_err("empty title must return domain error");
    assert!(matches!(
        domain_err,
        RpcError::Domain {
            status: RpcStatus::Unprocessable,
            error: DemoErr::EmptyTitle
        }
    ));

    // Concurrent out-of-order `call_id`s: fast call #2 finishes before slow call #1.
    let order = Arc::new(Mutex::new(Vec::<u64>::new()));
    let o1 = Arc::clone(&order);
    let o2 = Arc::clone(&order);
    let tx1 = quic_tx.clone();
    let tx2 = quic_tx.clone();
    let (r1, r2) = tokio::join!(
        async move {
            let r = call::<SlowEcho>(&tx1, &SlowReq { id: 1, delay_ms: 140 })
                .await
                .expect("slow 1");
            o1.lock().unwrap_or_else(|e| e.into_inner()).push(r.value);
            r.value
        },
        async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            let r = call::<SlowEcho>(&tx2, &SlowReq { id: 2, delay_ms: 0 })
                .await
                .expect("fast 2");
            o2.lock().unwrap_or_else(|e| e.into_inner()).push(r.value);
            r.value
        }
    );
    assert_eq!((r1, r2), (1, 2));
    assert_eq!(
        *order.lock().unwrap_or_else(|e| e.into_inner()),
        vec![2, 1],
        "fast call must complete ahead of slow call on multiplexed stream"
    );

    // Drop-cancellation (`RpcOp::Cancel`) aborts server handler task promptly.
    let started_before = state.slow_started.load(Ordering::Acquire);
    let aborted_before = state.slow_aborted.load(Ordering::Acquire);
    let finished_before = state.slow_finished.load(Ordering::Acquire);
    {
        let cancel_fut = call::<SlowEcho>(
            &quic_tx,
            &SlowReq {
                id: 99,
                delay_ms: 5_000,
            },
        );
        tokio::pin!(cancel_fut);
        // Poll until the server actually begins executing the handler, then drop the future.
        let started = tokio::select! {
            _ = &mut cancel_fut => false,
            ok = wait_until(Duration::from_secs(2), || {
                state.slow_started.load(Ordering::Acquire) > started_before
            }) => ok,
        };
        assert!(started, "slow handler must start before cancel drop");
    }
    assert!(
        wait_until(Duration::from_secs(2), || {
            state.slow_aborted.load(Ordering::Acquire) > aborted_before
        })
        .await,
        "dropping client future must send RpcOp::Cancel and abort server task"
    );
    assert_eq!(
        state.slow_finished.load(Ordering::Acquire),
        finished_before,
        "cancelled server task must not run to completion"
    );

    // Per-peer concurrency limit (`max_concurrent_calls_per_peer = 4`) rejects 5th with 429.
    let mut slow_futs = Vec::new();
    for id in 10..14u64 {
        let tx = quic_tx.clone();
        slow_futs.push(tokio::spawn(async move {
            call::<SlowEcho>(&tx, &SlowReq { id, delay_ms: 250 }).await
        }));
    }
    let started_target = state.slow_started.load(Ordering::Acquire) + 4;
    assert!(
        wait_until(Duration::from_secs(2), || {
            state.slow_started.load(Ordering::Acquire) >= started_target
        })
        .await
    );
    let overflow_err = call::<WhoAmI>(&quic_tx, &())
        .await
        .expect_err("5th concurrent call must fail with 429 TooManyRequests");
    assert!(matches!(
        overflow_err,
        RpcError::Protocol {
            status: RpcStatus::TooManyRequests,
            ..
        }
    ));
    for h in slow_futs {
        assert!(h.await.expect("join").is_ok());
    }

    // 2. HTTP/3 WebTransport (`h3` dedicated stream 1) + per-call `Authorization` override
    let wt_url = format!("https://127.0.0.1:{}/nativeview-wire", wire_server.quic_addr().port());
    let wt_client = NvWireClient::connect_webtransport(&wt_url, &client_cfg)
        .await
        .expect("connect webtransport");
    assert!(
        wt_client.has_dedicated_rpc_stream(),
        "WebTransport must negotiate dedicated stream 1"
    );
    let wt_cfg = WireTransportConfig::default()
        .with_bearer_token("user_bob_override")
        .expect("bearer override");
    let wt_tx = WireTransport::from_owned_wire_client(wt_client, wt_cfg).expect("wt transport");
    let wt_who = call::<WhoAmI>(&wt_tx, &()).await.expect("whoami wt");
    assert_eq!(wt_who.value, "user_bob_override");

    // 3. TLS WebSocket (`wss://`) + short timeout cancellation
    let wss_url = format!("wss://127.0.0.1:{}/nativeview-wire", wire_server.wss_addr().port());
    let wss_client = NvWireClient::connect_ws(&wss_url, &client_cfg)
        .await
        .expect("connect wss");
    assert!(
        !wss_client.has_dedicated_rpc_stream(),
        "WSS has no second stream"
    );
    let wss_cfg = WireTransportConfig::default().with_timeout(Duration::from_millis(80));
    let wss_tx = WireTransport::from_owned_wire_client(wss_client, wss_cfg).expect("wss transport");
    let wss_who = call::<WhoAmI>(&wss_tx, &()).await.expect("whoami wss");
    assert_eq!(wss_who.value, "user_alice");

    let aborted_pre_timeout = state.slow_aborted.load(Ordering::Acquire);
    let timeout_err = call::<SlowEcho>(
        &wss_tx,
        &SlowReq {
            id: 77,
            delay_ms: 5_000,
        },
    )
    .await
    .expect_err("slow call must time out");
    assert!(matches!(
        timeout_err,
        RpcError::Transport(ref te) if te.kind == TransportErrorKind::Timeout
    ));
    assert!(
        wait_until(Duration::from_secs(2), || {
            state.slow_aborted.load(Ordering::Acquire) > aborted_pre_timeout
        })
        .await,
        "client timeout must send RpcOp::Cancel to abort server task"
    );

    drop(quic_tx);
    drop(wt_tx);
    drop(wss_tx);
    wire_rpc.shutdown();
    wire_server.shutdown();
}

#[tokio::test]
async fn live_nv02_ui_overflow_flood_never_drops_rpc_or_push_on_dedicated_stream1() {
    let state = AppState::default();
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let rpc_server = build_demo_server(
        state,
        ServerConfig::default().with_invalidation_hook(hub.invalidation_hook()),
    );
    let token = format!("tok_{}", generate_bearer_token());
    let wire_server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    ))
    .await
    .expect("bind server");
    let wire_rpc = WireRpcServer::attach_with_hub(
        &wire_server,
        rpc_server,
        Arc::clone(&hub),
        WireRpcServerConfig::default(),
    )
    .expect("attach rpc");

    let uri = NvWireUri {
        transport: NvWireTransportKind::Quic,
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire_server.quic_addr().port()),
        wss_port: None,
        path: "/nativeview-wire".to_owned(),
        token: token.clone(),
        cert_sha256: Some(wire_server.cert_sha256()),
        width: None,
        height: None,
    };
    let wire_cfg = NvWireClientConfig::new(token, "flood-client")
        .with_cert_sha256(wire_server.cert_sha256());
    let reconnecting = tokio::task::spawn_blocking(move || {
        ReconnectingWireClient::connect_sync(uri, wire_cfg, ReconnectConfig::default(), None)
    })
    .await
    .expect("join connect")
    .expect("connect reconnecting");
    assert!(reconnecting.has_dedicated_rpc_stream());

    let transport =
        WireTransport::attach(&reconnecting, WireTransportConfig::default()).expect("attach");
    let query = QueryClient::new(transport.clone());
    let bridge = attach_query_client(&transport, query.clone()).expect("attach bridge");

    let handle = query
        .subscribe::<ListIssues>(&0, QueryOptions::default())
        .expect("sub");
    let _ = query.fetch_handle::<ListIssues>(handle).await.expect("fetch");
    assert!(
        wait_until(Duration::from_secs(2), || hub.live_edge_count() >= 1).await,
        "client tag subscription must reach server hub"
    );

    // Flood 700 NV02 CommandDelta frames (overflowing the combined 256+256=512-slot lossy UI
    // pipeline!) while running 32 concurrent RPCs and publishing tag invalidations simultaneously.
    let payload = vec![0x5Au8; 1024];
    let mut rpc_tasks = Vec::with_capacity(32);
    for i in 0..32u64 {
        let tx = transport.clone();
        rpc_tasks.push(tokio::spawn(async move {
            call::<SlowEcho>(&tx, &SlowReq { id: i, delay_ms: 5 }).await
        }));
    }
    for seq in 1..=700u32 {
        wire_server
            .broadcast_command_delta(seq, &payload)
            .expect("broadcast delta");
        if seq == 350 {
            let _ = hub.publish(&[Tag64::of("issues.list")], false, None);
        }
    }

    // All 32 concurrent RPCs MUST succeed with 0 drops.
    for (idx, task) in rpc_tasks.into_iter().enumerate() {
        let reply = task.await.expect("join rpc").expect("rpc must not drop");
        assert_eq!(reply.value, idx as u64);
    }

    // Tag push MUST arrive cleanly despite the 700-frame UI overflow flood.
    assert!(
        wait_until(Duration::from_secs(2), || {
            query.read::<ListIssues>(handle).is_invalidated
        })
        .await,
        "PushOp::Invalidate must never be dropped by UI queue overflow"
    );

    // Wait for Stream 0 burst to finish arriving and prove the lossy UI queue genuinely overflowed.
    assert!(
        wait_until(Duration::from_secs(3), || reconnecting.dropped_inbound() > 0).await,
        "700-frame UI burst must overflow the bounded 256+256 lossy UI queue while RPC lane stays lossless"
    );
    let mut saw_overflow = false;
    while let Some(item) = reconnecting.try_recv_item() {
        if matches!(item, WireInboundItem::Overflowed { .. }) {
            saw_overflow = true;
        }
    }
    assert!(
        saw_overflow || reconnecting.dropped_inbound() > 0,
        "UI queue should surface Overflowed or dropped_inbound > 0"
    );

    drop(bridge);
    drop(query);
    drop(transport);
    drop(reconnecting);
    wire_rpc.shutdown();
    wire_server.shutdown();
}

#[tokio::test]
async fn live_multi_client_invalidation_wire_and_hyper_http_with_zero_self_echo() {
    let state = AppState::default();
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let rpc_server = build_demo_server(
        state,
        ServerConfig::default().with_invalidation_hook(hub.invalidation_hook()),
    );

    // Start Hyper HTTP/1.1 server sharing the exact same `nativeview_server::Server` + `hub`.
    let http_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind http");
    let http_addr = http_listener.local_addr().expect("http addr");
    let (http_shutdown_tx, http_shutdown_rx) = oneshot::channel::<()>();
    let http_server = rpc_server.clone();
    let http_task = tokio::spawn(async move {
        let _ = serve_rpc_with_shutdown(http_listener, http_server, async {
            let _ = http_shutdown_rx.await;
        })
        .await;
    });

    // Start `nativeview-wire` server + `WireRpcServer` sharing `rpc_server` + `hub`.
    let wire_server = NvWireServer::bind_async(
        NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic"),
            "127.0.0.1:0".parse().expect("wss"),
            "unused",
        )
        .with_token_verifier(Arc::new(|t| t.starts_with("user_"))),
    )
    .await
    .expect("bind wire");
    let wire_rpc = WireRpcServer::attach_with_hub(
        &wire_server,
        rpc_server,
        Arc::clone(&hub),
        WireRpcServerConfig::default(),
    )
    .expect("attach wire rpc");

    let cert = wire_server.cert_sha256();
    let client_a = NvWireClient::connect_quic(
        wire_server.quic_addr(),
        &NvWireClientConfig::new("user_alice", "client-a").with_cert_sha256(cert),
    )
    .await
    .expect("connect a");
    let client_b = NvWireClient::connect_quic(
        wire_server.quic_addr(),
        &NvWireClientConfig::new("user_bob", "client-b").with_cert_sha256(cert),
    )
    .await
    .expect("connect b");

    let tx_a =
        WireTransport::from_owned_wire_client(client_a, WireTransportConfig::default()).expect("a");
    let tx_b =
        WireTransport::from_owned_wire_client(client_b, WireTransportConfig::default()).expect("b");
    let query_a = QueryClient::new(tx_a.clone());
    let query_b = QueryClient::new(tx_b.clone());
    let _bridge_a = attach_query_client(&tx_a, query_a.clone()).expect("bridge a");
    let _bridge_b = attach_query_client(&tx_b, query_b.clone()).expect("bridge b");

    let ha = query_a
        .subscribe::<ListIssues>(&0, QueryOptions::default())
        .expect("sub a");
    let hb = query_b
        .subscribe::<ListIssues>(&0, QueryOptions::default())
        .expect("sub b");
    let _ = query_a.fetch_handle::<ListIssues>(ha).await.expect("fetch a");
    let _ = query_b.fetch_handle::<ListIssues>(hb).await.expect("fetch b");
    assert!(wait_until(Duration::from_secs(2), || hub.live_edge_count() == 2).await);

    // Client A mutates over WireTransport -> Client A invalidates ONCE locally (zero self-echo!),
    // Client B receives real-time PushOp::Invalidate.
    let wake_a_hits = Arc::new(AtomicUsize::new(0));
    let wake_a_clone = Arc::clone(&wake_a_hits);
    let _wake_tok = query_a.set_wake_callback(Arc::new(move || {
        wake_a_clone.fetch_add(1, Ordering::AcqRel);
    }));
    let inv_ver_before_a = query_a.read::<ListIssues>(ha).invalidation_version;

    let (created, to_refetch_a) = query_a
        .execute_action::<CreateIssue>(&CreateIssueReq {
            title: "Wire issue 1".to_owned(),
        })
        .await
        .expect("create via wire");
    assert_eq!(created.value.title, "Wire issue 1");
    assert_eq!(to_refetch_a, vec![ha]);
    let inv_ver_after_action_a = query_a.read::<ListIssues>(ha).invalidation_version;
    let wake_a_after_action = wake_a_hits.load(Ordering::Acquire);
    assert_eq!(
        inv_ver_after_action_a,
        inv_ver_before_a + 1,
        "Client A must invalidate exactly once from its own RPC reply"
    );
    assert!(
        wake_a_after_action >= 1,
        "Client A wake callback must fire on its own committed action invalidation"
    );

    // Client B receives push invalidation automatically.
    assert!(
        wait_until(Duration::from_secs(2), || {
            query_b.read::<ListIssues>(hb).is_invalidated
        })
        .await,
        "Client B must receive real-time PushOp::Invalidate"
    );

    // Wait briefly and prove Client A did NOT receive a self-echo invalidation bump or wake!
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        query_a.read::<ListIssues>(ha).invalidation_version,
        inv_ver_after_action_a,
        "exclude_session must suppress self-echo double invalidation on Client A"
    );
    assert_eq!(
        wake_a_hits.load(Ordering::Acquire),
        wake_a_after_action,
        "exclude_session must not trigger any spurious self-echo wakeups on Client A"
    );

    // Refetch both clients so both are fresh again.
    let list_a = query_a
        .fetch_handle::<ListIssues>(ha)
        .await
        .expect("refetch a")
        .expect("data a");
    let list_b = query_b
        .fetch_handle::<ListIssues>(hb)
        .await
        .expect("refetch b")
        .expect("data b");
    assert_eq!(list_a.len(), 1);
    assert_eq!(list_b.len(), 1);
    assert!(!query_a.read::<ListIssues>(ha).is_invalidated);
    assert!(!query_b.read::<ListIssues>(hb).is_invalidated);

    // Now mutate via Hyper HTTP POST -> BOTH Wire Client A and Wire Client B get pushed!
    let wake_a_before_http = wake_a_hits.load(Ordering::Acquire);
    let http_tx = HyperTransport::new(format!("http://{http_addr}"))
        .with_bearer_token("user_http_poster")
        .expect("bearer");
    let http_created = call::<CreateIssue>(
        &http_tx,
        &CreateIssueReq {
            title: "HTTP issue 2".to_owned(),
        },
    )
    .await
    .expect("create via hyper http");
    assert_eq!(http_created.value.id, 2);

    assert!(
        wait_until(Duration::from_secs(2), || {
            query_a.read::<ListIssues>(ha).is_invalidated
                && query_b.read::<ListIssues>(hb).is_invalidated
                && wake_a_hits.load(Ordering::Acquire) > wake_a_before_http
        })
        .await,
        "HTTP POST Action must fire ServerConfig::invalidation_hook, wake Client A, and invalidate all subscribed wire clients"
    );

    let list_a2 = query_a
        .fetch_handle::<ListIssues>(ha)
        .await
        .expect("refetch a2")
        .expect("data a2");
    assert_eq!(list_a2.len(), 2);
    assert_eq!(list_a2[1].author, "user_http_poster");

    drop(_bridge_a);
    drop(_bridge_b);
    drop(query_a);
    drop(query_b);
    drop(tx_a);
    drop(tx_b);
    wire_rpc.shutdown();
    wire_server.shutdown();
    let _ = http_shutdown_tx.send(());
    let _ = http_task.await;
}

