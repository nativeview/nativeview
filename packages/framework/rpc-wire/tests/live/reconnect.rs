use super::*;

#[tokio::test]
async fn live_disconnect_fail_fast_and_reconnect_ring_catchup_wrap_and_restart() {
    let state = AppState::default();
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let rpc_server = build_demo_server(
        state.clone(),
        ServerConfig::default().with_invalidation_hook(hub.invalidation_hook()),
    );
    let token = format!("tok_{}", generate_bearer_token());
    let wire_server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    ))
    .await
    .expect("bind wire");
    let wire_rpc = WireRpcServer::attach_with_hub(
        &wire_server,
        rpc_server.clone(),
        Arc::clone(&hub),
        WireRpcServerConfig::default(),
    )
    .expect("attach rpc");

    // 1. Test disconnect fail-fast (`TransportErrorKind::Network`) on an in-flight call.
    let c1 = NvWireClient::connect_quic(
        wire_server.quic_addr(),
        &NvWireClientConfig::new(token.clone(), "ff-client")
            .with_cert_sha256(wire_server.cert_sha256()),
    )
    .await
    .expect("connect c1");
    let tx1 = WireTransport::from_wire_client(&c1, WireTransportConfig::default()).expect("tx1");
    let started_before = state.slow_started.load(Ordering::Acquire);
    let inflight = tokio::spawn({
        let tx = tx1.clone();
        async move {
            call::<SlowEcho>(
                &tx,
                &SlowReq {
                    id: 500,
                    delay_ms: 5_000,
                },
            )
            .await
        }
    });
    assert!(
        wait_until(Duration::from_secs(2), || {
            state.slow_started.load(Ordering::Acquire) > started_before
        })
        .await
    );
    // Drop transport connection underneath the in-flight RPC.
    c1.close();
    let ff_res = tokio::time::timeout(Duration::from_secs(2), inflight)
        .await
        .expect("in-flight call must fail fast without waiting 5s")
        .expect("join");
    assert!(matches!(
        ff_res,
        Err(RpcError::Transport(ref te)) if te.kind == TransportErrorKind::Network
    ));
    drop(tx1);

    // 2. Live reconnect catch-up over ReconnectingWireClient using plain loopback `ws://` so a
    //    restarted server can re-bind the same TCP port without changing the TLS cert pin.
    let wss_port = wire_server.wss_addr().port();
    let ws_uri = NvWireUri {
        transport: NvWireTransportKind::Ws,
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(wss_port),
        path: "/nativeview-wire".to_owned(),
        token: token.clone(),
        cert_sha256: None,
        width: None,
        height: None,
    };
    let recon_cfg = ReconnectConfig {
        initial_backoff: Duration::from_millis(25),
        max_backoff: Duration::from_millis(50),
    };
    let recon_client = tokio::task::spawn_blocking({
        let uri = ws_uri.clone();
        let tok = token.clone();
        move || {
            ReconnectingWireClient::connect_sync(
                uri,
                NvWireClientConfig::new(tok, "catchup-client"),
                recon_cfg,
                None,
            )
        }
    })
    .await
    .expect("join")
    .expect("connect ws reconnecting");

    let tx_recon =
        WireTransport::attach(&recon_client, WireTransportConfig::default()).expect("attach");
    let query = QueryClient::new(tx_recon.clone());
    let bridge = attach_query_client(&tx_recon, query.clone()).expect("attach bridge");

    let h1 = query
        .subscribe::<GetItem>(&1, QueryOptions::default())
        .expect("sub 1");
    let h2 = query
        .subscribe::<GetItem>(&2, QueryOptions::default())
        .expect("sub 2");
    let _ = query.fetch_handle::<GetItem>(h1).await.expect("fetch 1");
    let _ = query.fetch_handle::<GetItem>(h2).await.expect("fetch 2");
    assert!(wait_until(Duration::from_secs(2), || hub.live_edge_count() >= 2).await);

    // Verify in-ring exact replay AND ring-wrap AND server-restart on the hub + live restart!
    // (a) Direct hub unit proof of in-ring exact replay vs ring wrap vs epoch mismatch:
    let unit_hub = TagInvalidationHub::new(TagInvalidationHubConfig::default());
    let t1 = Tag64::keyed("item", 1);
    let t2 = Tag64::keyed("item", 2);
    let t3 = Tag64::keyed("item", 3);
    unit_hub.on_peer_connected(10, "tok_10".to_owned());
    let base = unit_hub.sync_peer(10, [t1, t2], false, 0, 0);
    let CatchUpOutcome::Baseline {
        server_epoch: epoch,
        seq: seq0,
    } = base
    else {
        unreachable!("expected Baseline catch-up outcome, got {base:?}");
    };
    unit_hub.on_peer_disconnected(10);
    assert_eq!(unit_hub.live_edge_count(), 0, "disconnect must unlink O(own tags)");

    // Publish 2 events while disconnected: t1 (subscribed) and t3 (unsubscribed).
    let _ = unit_hub.publish(&[t1], false, None);
    let _ = unit_hub.publish(&[t3], false, None);

    // Reconnect within ring -> exact replay returns ONLY `[t1]` (not t2 or t3).
    unit_hub.on_peer_connected(11, "tok_10".to_owned());
    let replay = unit_hub.sync_peer(11, [t1, t2], false, epoch, seq0);
    assert_eq!(
        replay,
        CatchUpOutcome::MissedTags {
            server_epoch: epoch,
            seq: seq0 + 2,
            tags: vec![t1],
        }
    );

    // Ring wrap (> 1,024 publishes) -> fail-closed `InvalidateAll`.
    let seq_before_wrap = unit_hub.current_seq();
    for i in 0..(CATCHUP_RING_LEN + 10) {
        let _ = unit_hub.publish(&[Tag64::keyed("other", i as u64)], false, None);
    }
    let wrapped = unit_hub.sync_peer(11, [t1, t2], false, epoch, seq_before_wrap);
    assert!(matches!(wrapped, CatchUpOutcome::InvalidateAll { .. }));

    // Server restart (different epoch) -> live E2E proof!
    // Deterministically await baseline watermark from Server 1 before shutting it down and
    // bringing up Server 2 on the exact same WS port with a brand-new `hub2` (new epoch).
    assert!(
        wait_until(Duration::from_secs(2), || {
            bridge
                .last_watermark()
                .is_some_and(|(ep, _)| ep == hub.server_epoch())
        })
        .await,
        "client bridge must observe Server 1 baseline watermark before restart"
    );
    assert!(!query.read::<GetItem>(h1).is_invalidated);
    assert!(!query.read::<GetItem>(h2).is_invalidated);

    wire_rpc.shutdown();
    wire_server.shutdown();
    drop(wire_rpc);
    drop(wire_server);

    assert!(
        wait_until(Duration::from_secs(3), || !recon_client.is_connected()).await,
        "client must observe disconnect after server shutdown"
    );

    let hub2 = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    assert_ne!(hub2.server_epoch(), hub.server_epoch());
    let wire_server2 = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic2"),
        format!("127.0.0.1:{wss_port}").parse().expect("wss2"),
        token.clone(),
    ))
    .await
    .expect("rebind ws port on restarted server");
    let wire_rpc2 = WireRpcServer::attach_with_hub(
        &wire_server2,
        rpc_server,
        Arc::clone(&hub2),
        WireRpcServerConfig::default(),
    )
    .expect("attach rpc2");

    assert!(
        wait_until(Duration::from_secs(4), || {
            recon_client.is_connected()
                && query.read::<GetItem>(h1).is_invalidated
                && query.read::<GetItem>(h2).is_invalidated
        })
        .await,
        "reconnecting to a restarted server (new server_epoch) must trigger INVALIDATE_ALL"
    );

    drop(bridge);
    drop(query);
    drop(tx_recon);
    drop(recon_client);
    wire_rpc2.shutdown();
    wire_server2.shutdown();
}

#[tokio::test]
async fn live_reconnect_same_server_in_ring_exact_replay_and_ring_wrap_invalidate_all() {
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
    .expect("bind wire");
    let wire_rpc = WireRpcServer::attach_with_hub(
        &wire_server,
        rpc_server,
        Arc::clone(&hub),
        WireRpcServerConfig::default(),
    )
    .expect("attach rpc");

    // Controllable loopback TCP proxy to simulate real mid-session network drops against the SAME
    // live server & catch-up ring.
    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind proxy");
    let proxy_port = proxy_listener.local_addr().expect("proxy addr").port();
    let upstream_addr = wire_server.wss_addr();
    let allow_accept = Arc::new(AtomicBool::new(true));
    let drop_notify = Arc::new(tokio::sync::Notify::new());
    let proxy_allow = Arc::clone(&allow_accept);
    let proxy_drop = Arc::clone(&drop_notify);
    let proxy_task = tokio::spawn(async move {
        while let Ok((mut client_tcp, _)) = proxy_listener.accept().await {
            if !proxy_allow.load(Ordering::Acquire) {
                drop(client_tcp);
                continue;
            }
            let Ok(mut server_tcp) = tokio::net::TcpStream::connect(upstream_addr).await else {
                continue;
            };
            let drop_sig = Arc::clone(&proxy_drop);
            tokio::spawn(async move {
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut client_tcp, &mut server_tcp) => {}
                    _ = drop_sig.notified() => {}
                }
            });
        }
    });

    let ws_uri = NvWireUri {
        transport: NvWireTransportKind::Ws,
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(proxy_port),
        path: "/nativeview-wire".to_owned(),
        token: token.clone(),
        cert_sha256: None,
        width: None,
        height: None,
    };
    let recon_cfg = ReconnectConfig {
        initial_backoff: Duration::from_millis(25),
        max_backoff: Duration::from_millis(50),
    };
    let recon = tokio::task::spawn_blocking(move || {
        ReconnectingWireClient::connect_sync(
            ws_uri,
            NvWireClientConfig::new(token, "proxy-client"),
            recon_cfg,
            None,
        )
    })
    .await
    .expect("join")
    .expect("connect via proxy");

    let tx = WireTransport::attach(&recon, WireTransportConfig::default()).expect("attach");
    let query = QueryClient::new(tx.clone());
    let bridge = attach_query_client(&tx, query.clone()).expect("bridge");

    let h1 = query
        .subscribe::<GetItem>(&1, QueryOptions::default())
        .expect("sub 1");
    let h2 = query
        .subscribe::<GetItem>(&2, QueryOptions::default())
        .expect("sub 2");
    let _ = query.fetch_handle::<GetItem>(h1).await.expect("fetch 1");
    let _ = query.fetch_handle::<GetItem>(h2).await.expect("fetch 2");
    assert!(wait_until(Duration::from_secs(2), || hub.live_edge_count() == 2).await);
    // Deterministically await baseline watermark on the client bridge before cutting the proxy.
    assert!(
        wait_until(Duration::from_secs(2), || {
            bridge
                .last_watermark()
                .is_some_and(|(ep, _)| ep == hub.server_epoch())
        })
        .await,
        "client bridge must receive baseline watermark before network drop"
    );

    // 1. Cut network, publish ONLY item-1 + unsubscribed item-99 (within 1,024 ring), restore.
    allow_accept.store(false, Ordering::Release);
    drop_notify.notify_waiters();
    assert!(
        wait_until(Duration::from_secs(2), || !recon.is_connected() && hub.live_edge_count() == 0)
            .await,
        "client and server must both observe the dropped connection"
    );
    let _ = hub.publish(&[Tag64::keyed("item", 1)], false, None);
    let _ = hub.publish(&[Tag64::keyed("item", 99)], false, None);

    allow_accept.store(true, Ordering::Release);
    assert!(
        wait_until(Duration::from_secs(3), || {
            recon.is_connected() && query.read::<GetItem>(h1).is_invalidated
        })
        .await,
        "reconnect PushOp::Sync must replay exact missed tag item-1 from ring"
    );
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        !query.read::<GetItem>(h2).is_invalidated,
        "unmodified subscribed tag item-2 must stay fresh on in-ring replay"
    );

    // Refetch h1 so both h1 and h2 are fresh again.
    let _ = query.fetch_handle::<GetItem>(h1).await.expect("refetch 1");
    assert!(!query.read::<GetItem>(h1).is_invalidated);
    assert!(!query.read::<GetItem>(h2).is_invalidated);

    // 2. Cut network again, overflow the 1,024-entry ring with unrelated tags, restore -> INVALIDATE_ALL.
    allow_accept.store(false, Ordering::Release);
    drop_notify.notify_waiters();
    assert!(
        wait_until(Duration::from_secs(2), || !recon.is_connected() && hub.live_edge_count() == 0)
            .await
    );
    for i in 0..(CATCHUP_RING_LEN + 20) {
        let _ = hub.publish(&[Tag64::keyed("unrelated", i as u64)], false, None);
    }

    allow_accept.store(true, Ordering::Release);
    assert!(
        wait_until(Duration::from_secs(3), || {
            recon.is_connected()
                && query.read::<GetItem>(h1).is_invalidated
                && query.read::<GetItem>(h2).is_invalidated
        })
        .await,
        "ring wrap (>1024 missed events) must fail closed with INVALIDATE_ALL for all cached queries"
    );

    proxy_task.abort();
    drop(bridge);
    drop(query);
    drop(tx);
    drop(recon);
    wire_rpc.shutdown();
    wire_server.shutdown();
}

#[test]
fn hub_authorizer_tag_cap_and_disconnect_cleanup() {
    let allowed_tag = Tag64::of("public.feed");
    let denied_tag = Tag64::of("secret.admin");
    let hub = TagInvalidationHub::new(TagInvalidationHubConfig {
        max_subscribed_tags_per_peer: 8,
        authorizer: Some(Arc::new(move |_sid: u32, tok: &str, tag: Tag64| {
            tag != denied_tag || tok == "admin"
        })),
        server_epoch: None,
    });

    hub.on_peer_connected(1, "guest".to_owned());
    assert_eq!(hub.subscribe(1, [allowed_tag, denied_tag]), 1);
    assert_eq!(hub.peer_tag_count(1), 1);

    let mut targets = Vec::new();
    hub.collect_targets_into(&[denied_tag], false, None, &mut targets);
    assert!(targets.is_empty(), "denied tag must never match guest peer");

    // Hard cap enforcement (`max_subscribed_tags_per_peer = 8`).
    let extra: Vec<Tag64> = (0..20u64).map(|i| Tag64::keyed("k", i)).collect();
    let added = hub.subscribe(1, extra);
    assert_eq!(added, 7);
    assert_eq!(hub.peer_tag_count(1), 8);
    assert_eq!(hub.live_edge_count(), 8);

    // O(own tags) cleanup frees every edge.
    hub.on_peer_disconnected(1);
    assert_eq!(hub.live_edge_count(), 0);
}

