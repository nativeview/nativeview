use super::*;

#[tokio::test]
async fn hub_outbound_backpressure_coalesces_into_pending_invalidate_all() {
    let token = format!("tok_{}", generate_bearer_token());
    let wire_server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    ))
    .await
    .expect("bind");
    let mut events = wire_server.take_peer_events().expect("take events");
    let hub = TagInvalidationHub::new(TagInvalidationHubConfig::default());
    assert!(hub.attach_wire(wire_server.rpc_handle()));

    // Connect a TCP WSS client that completes handshake and then stops reading so its socket +
    // bounded `PEER_RPC_OUTBOUND_CAP` (512) fills up under heavy push volume.
    let client = NvWireClient::connect_ws(
        &format!("ws://127.0.0.1:{}/nativeview-wire", wire_server.wss_addr().port()),
        &NvWireClientConfig::new(token, "slow-peer"),
    )
    .await
    .expect("connect ws");
    let ev = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    let nativeview_wire::NvWirePeerEvent::PeerConnected { session_id, .. } = ev else {
        unreachable!("expected PeerConnected, got {ev:?}");
    };

    let tag = Tag64::of("hot.tag");
    hub.on_peer_connected(session_id, "tok".to_owned());
    hub.subscribe(session_id, [tag]);

    // Flood synchronously until the bounded 512-slot per-peer `rpc_tx` reports Backpressure.
    let mut hit_backpressure = false;
    for _ in 0..4000 {
        let res = hub.publish(&[tag], false, None);
        if res.backpressured > 0 {
            hit_backpressure = true;
            break;
        }
    }
    assert!(
        hit_backpressure,
        "bursting >512 pushes without draining must hit per-peer Backpressure"
    );
    assert!(
        hub.peer_has_pending_invalidate_all(session_id),
        "backpressured peer must coalesce into pending_invalidate_all"
    );

    // Drain inbound frames on the client and verify a coalesced INVALIDATE_ALL arrives once flushed.
    let mut lane = client.take_rpc_lane().expect("rpc lane");
    let saw_all = Arc::new(AtomicBool::new(false));
    let saw_all_bg = Arc::clone(&saw_all);
    let drain_task = tokio::spawn(async move {
        while let Some(ev) = lane.events.recv().await {
            if let nativeview_wire::RpcLaneEvent::Frame(f) = ev
                && let Ok(view) = PushInvalidateView::decode(&f.payload)
                && view.invalidate_all
            {
                saw_all_bg.store(true, Ordering::Release);
                break;
            }
        }
    });

    // Passive subscriber: NEVER call `hub.flush_peer(session_id)` manually — the hub's background
    // backpressure flusher must deliver the coalesced INVALIDATE_ALL automatically once the client
    // drains its inbound socket!
    assert!(
        wait_until(Duration::from_secs(3), || {
            saw_all.load(Ordering::Acquire) && !hub.peer_has_pending_invalidate_all(session_id)
        })
        .await,
        "passive drained peer must automatically receive the coalesced INVALIDATE_ALL frame"
    );

    drain_task.abort();
    client.close();
    wire_server.shutdown();
}

#[test]
fn adversarial_malformed_wire_payloads_rejected_cleanly() {
    let mut buf = Vec::new();
    let proc_id = ProcId::of("demo.v1.Svc/Op");

    // 1. `RpcOp::Reply` MUST reject `HAS_MORE_CHUNKS` in v1.
    encode_rpc_reply_into(1, 200, ReplyKind::Ok, &[], false, b"ok", &mut buf).expect("enc");
    buf[2] |= RPC_REPLY_FLAG_HAS_MORE_CHUNKS;
    assert_eq!(
        RpcReplyView::decode(&buf, 1024),
        Err(WireCodecError::UnsupportedChunkedReply)
    );

    // 2. `RpcOp::Reply` rejects unknown flags, non-zero reserved, >128 tags, INVALIDATE_ALL+tags.
    encode_rpc_reply_into(1, 200, ReplyKind::Ok, &[], false, b"ok", &mut buf).expect("enc");
    buf[2] = 0x80;
    assert_eq!(
        RpcReplyView::decode(&buf, 1024),
        Err(WireCodecError::UnsupportedFlags(0x80))
    );

    encode_rpc_reply_into(1, 200, ReplyKind::Ok, &[], false, b"ok", &mut buf).expect("enc");
    buf[10] = 1;
    assert_eq!(
        RpcReplyView::decode(&buf, 1024),
        Err(WireCodecError::NonZeroReserved(1))
    );

    encode_rpc_reply_into(1, 200, ReplyKind::Ok, &[], false, b"ok", &mut buf).expect("enc");
    buf[3] = (MAX_RPC_REPLY_TAGS + 1) as u8;
    assert_eq!(
        RpcReplyView::decode(&buf, 1024),
        Err(WireCodecError::TooManyTags {
            count: MAX_RPC_REPLY_TAGS + 1,
            max: MAX_RPC_REPLY_TAGS,
        })
    );

    encode_rpc_reply_into(1, 200, ReplyKind::Ok, &[Tag64::of("a")], false, b"", &mut buf)
        .expect("enc");
    buf[2] |= RPC_REPLY_FLAG_INVALIDATE_ALL;
    assert_eq!(
        RpcReplyView::decode(&buf, 1024),
        Err(WireCodecError::TagsWithInvalidateAll)
    );

    // 3. `RpcOp::Call` header/body/flag/reserved/UTF-8/trailing bounds.
    let too_many: Vec<(&str, &[u8])> = vec![("x", b"1"); MAX_RPC_CALL_HEADERS + 1];
    assert!(matches!(
        encode_rpc_call_into(1, proc_id, &too_many, b"", &mut buf),
        Err(WireCodecError::TooManyHeaders { .. })
    ));
    assert!(matches!(
        encode_rpc_call_into(1, proc_id, &[("", b"1")], b"", &mut buf),
        Err(WireCodecError::EmptyHeaderName)
    ));
    let long_name = "a".repeat(MAX_RPC_HEADER_NAME_BYTES + 1);
    assert!(matches!(
        encode_rpc_call_into(1, proc_id, &[(&long_name, b"1")], b"", &mut buf),
        Err(WireCodecError::HeaderNameTooLong { .. })
    ));
    let long_val = vec![b'v'; MAX_RPC_HEADER_VALUE_BYTES + 1];
    assert!(matches!(
        encode_rpc_call_into(1, proc_id, &[("x", &long_val)], b"", &mut buf),
        Err(WireCodecError::HeaderValueTooLong { .. })
    ));

    encode_rpc_call_into(1, proc_id, &[("x-a", b"1")], b"abc", &mut buf).expect("enc");
    buf.push(0xFF);
    assert!(matches!(
        RpcCallView::decode(&buf, 1024),
        Err(WireCodecError::Codec(_))
    ));
    encode_rpc_call_into(1, proc_id, &[], b"12345", &mut buf).expect("enc");
    assert_eq!(
        RpcCallView::decode(&buf, 4),
        Err(WireCodecError::BodyTooLarge { len: 5, max: 4 })
    );

    // 4. `RpcOp::Cancel` exact 8-byte layout.
    let mut cancel = encode_rpc_cancel(42).to_vec();
    assert_eq!(
        RpcMessageView::decode(&cancel, 64),
        Ok(RpcMessageView::Cancel { call_id: 42 })
    );
    cancel.push(0);
    assert!(RpcMessageView::decode(&cancel, 64).is_err());

    // 5. `PushOp::*` bounds & flag checks.
    let too_many_delta = vec![Tag64::of("x"); MAX_PUSH_DELTA_TAGS + 1];
    assert!(matches!(
        encode_push_subscribe_into(&too_many_delta, &mut buf),
        Err(WireCodecError::TooManyTags { .. })
    ));
    let too_many_sync = vec![Tag64::of("x"); MAX_PUSH_SYNC_TAGS + 1];
    assert!(matches!(
        encode_push_sync_into(1, 0, false, &too_many_sync, &mut buf),
        Err(WireCodecError::TooManyTags { .. })
    ));

    // Encoding >256 invalidate tags safely collapses to INVALIDATE_ALL.
    let overflow_inv = vec![Tag64::of("x"); MAX_PUSH_INVALIDATE_TAGS + 5];
    encode_push_invalidate_into(5, 9, false, &overflow_inv, &mut buf).expect("collapse");
    let inv = PushInvalidateView::decode(&buf).expect("dec");
    assert!(inv.invalidate_all);
    assert_eq!(inv.tag_count(), 0);

    // Corrupted PushOp::Invalidate with both INVALIDATE_ALL and non-zero tag_count rejected.
    encode_push_invalidate_into(5, 9, false, &[Tag64::of("x")], &mut buf).expect("enc");
    buf[1] |= PUSH_INVALIDATE_FLAG_ALL;
    assert_eq!(
        PushMessageView::decode(&buf),
        Err(WireCodecError::TagsWithInvalidateAll)
    );

    // Unknown opcodes fail closed.
    assert_eq!(
        RpcMessageView::decode(&[99, 0, 0, 0], 64),
        Err(WireCodecError::UnknownRpcOp(99))
    );
    assert_eq!(
        PushMessageView::decode(&[99, 0, 0, 0]),
        Err(WireCodecError::UnknownPushOp(99))
    );

    // Confirm `NvWireFrame` channel helpers remain consistent.
    let f = NvWireFrame::new(NvWireKind::Rpc, 1, encode_rpc_cancel(1).to_vec());
    assert_eq!(f.channel, NvWireChannel::Rpc);
    assert!(f.channel.is_rpc_lane());
}

#[tokio::test]
async fn closure_authorizer_denies_subscribe_all_bypass_live_and_catchup() {
    let public_tag = Tag64::of("public.feed");
    let secret_tag = Tag64::of("secret.admin");
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig {
        max_subscribed_tags_per_peer: 64,
        authorizer: Some(Arc::new(move |_sid: u32, tok: &str, tag: Tag64| {
            tag == public_tag || tok == "user_admin"
        })),
        server_epoch: None,
    }));

    // Unit proof: closure `TagAuthorizer` MUST default `can_subscribe_all` to `false` so
    // `PushOp::Sync { subscribe_all: true }` receives neither live nor catch-up secret tags.
    hub.on_peer_connected(1, "user_guest".to_owned());
    let base = hub.sync_peer(1, [public_tag, secret_tag], true, 0, 0);
    let CatchUpOutcome::Baseline {
        server_epoch,
        seq: seq0,
    } = base
    else {
        unreachable!("expected Baseline, got {base:?}");
    };
    assert_eq!(
        hub.peer_tag_count(1),
        1,
        "only public_tag may be subscribed for guest"
    );

    let mut targets = Vec::new();
    hub.collect_targets_into(&[secret_tag], false, None, &mut targets);
    assert!(
        targets.is_empty(),
        "guest requesting subscribe_all=true must NEVER match live secret_tag publishes"
    );

    // Publish both secret_tag and public_tag, then reconnect with `subscribe_all = true`.
    let _ = hub.publish(&[secret_tag], false, None);
    let _ = hub.publish(&[public_tag], false, None);
    let replay = hub.sync_peer(1, [public_tag, secret_tag], true, server_epoch, seq0);
    assert_eq!(
        replay,
        CatchUpOutcome::MissedTags {
            server_epoch,
            seq: seq0 + 2,
            tags: vec![public_tag],
        },
        "catch-up replay must exclude secret_tag when closure authorizer denies subscribe_all"
    );

    // Live wire E2E proof: untrusted WS client sends raw `PushOp::Sync { subscribe_all: true }`.
    let state = AppState::default();
    let rpc_server = build_demo_server(state, ServerConfig::default());
    let wire_server = NvWireServer::bind_async(
        NvWireServerConfig::new(
            "127.0.0.1:0".parse().expect("quic"),
            "127.0.0.1:0".parse().expect("wss"),
            "unused".to_owned(),
        )
        .with_token_verifier(Arc::new(|tok: &str| tok.starts_with("user_"))),
    )
    .await
    .expect("bind");
    let wire_rpc = WireRpcServer::attach_with_hub(
        &wire_server,
        rpc_server,
        Arc::clone(&hub),
        WireRpcServerConfig::default(),
    )
    .expect("attach");

    let ws_url = format!("ws://127.0.0.1:{}/nativeview-wire", wire_server.wss_addr().port());
    let guest_client =
        NvWireClient::connect_ws(&ws_url, &NvWireClientConfig::new("user_guest", "guest"))
            .await
            .expect("connect guest");
    let mut guest_lane = guest_client.take_rpc_lane().expect("lane");

    // Send raw `PushOp::Sync` with `subscribe_all = true` and `[public_tag, secret_tag]`.
    let mut sync_payload = Vec::new();
    encode_push_sync_into(0, 0, true, &[public_tag, secret_tag], &mut sync_payload)
        .expect("encode sync");
    let mut sync_frame = Vec::new();
    nativeview_rpc_wire::frame_push_payload_into(1, &sync_payload, &mut sync_frame).expect("frame");
    guest_lane
        .sender
        .send(guest_lane.initial_epoch, bytes::Bytes::from(sync_frame))
        .await
        .expect("send sync");

    // Await baseline watermark from server.
    let baseline_ok = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(ev) = guest_lane.events.recv().await {
            if let nativeview_wire::RpcLaneEvent::Frame(f) = ev
                && PushInvalidateView::decode(&f.payload).is_ok()
            {
                return true;
            }
        }
        false
    })
    .await
    .expect("baseline timeout");
    assert!(baseline_ok);

    // Publish secret_tag then public_tag: guest MUST receive ONLY public_tag, NEVER secret_tag!
    let _ = hub.publish(&[secret_tag], false, None);
    let _ = hub.publish(&[public_tag], false, None);
    let got_tags = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(ev) = guest_lane.events.recv().await {
            if let nativeview_wire::RpcLaneEvent::Frame(f) = ev
                && let Ok(view) = PushInvalidateView::decode(&f.payload)
            {
                assert!(!view.invalidate_all);
                let mut out = Vec::new();
                view.copy_tags_into(&mut out);
                return out;
            }
        }
        Vec::new()
    })
    .await
    .expect("push timeout");
    assert_eq!(
        got_tags,
        vec![public_tag],
        "unauthorized secret_tag must never leak over PushOp::Invalidate to subscribe_all guest"
    );

    guest_client.close();
    wire_rpc.shutdown();
    wire_server.shutdown();
}

#[tokio::test]
async fn ui_only_client_survives_invalidate_all_flood_and_oversize_replies_and_auth_reject_fail_fast(
) {
    let state = AppState::default();
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let rpc_server = build_demo_server(state, ServerConfig::default());
    let token = format!("tok_{}", generate_bearer_token());
    let mut server_cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    );
    // Small 2 KiB wire frame cap to test server reply max_frame_bytes enforcement cleanly.
    server_cfg.max_frame_bytes = 2048;
    let wire_server = NvWireServer::bind_async(server_cfg).await.expect("bind");
    let wire_rpc = WireRpcServer::attach_with_hub(
        &wire_server,
        rpc_server,
        Arc::clone(&hub),
        WireRpcServerConfig::default(),
    )
    .expect("attach");
    let ws_url = format!("ws://127.0.0.1:{}/nativeview-wire", wire_server.wss_addr().port());

    // 1. Standalone UI-only NvWireClient (NEVER calls `take_rpc_lane()`): must NOT receive
    //    unsolicited `invalidate_all` blasts and must NEVER freeze WSS/WS stream 0 even after
    //    1,500 `invalidate_all` publishes!
    let ui_only =
        NvWireClient::connect_ws(&ws_url, &NvWireClientConfig::new(token.clone(), "ui-only"))
            .await
            .expect("connect ui-only");
    assert!(wait_until(Duration::from_secs(2), || wire_server.peer_count() >= 1).await);
    for _ in 0..1500 {
        let res = hub.publish(&[], true, None);
        assert_eq!(
            res.matched_peers, 0,
            "UI-only peer without Push opt-in must never be targeted by invalidate_all"
        );
    }
    wire_server
        .broadcast_command_delta(77, &[1, 2, 3, 4])
        .expect("broadcast ui delta");
    let ui_frame = ui_only
        .recv_frame_async(Duration::from_secs(2))
        .await
        .expect("UI-only stream 0 must remain unblocked and receive UI frames");
    assert_eq!(ui_frame.sequence, 77);
    ui_only.close();

    // 2. Server reply exceeding `wire.max_frame_bytes()` (2048 B) returns `PayloadTooLarge`
    //    protocol error without killing the connection; follow-up RPC succeeds!
    let c_rpc = NvWireClient::connect_ws(&ws_url, &NvWireClientConfig::new(token.clone(), "rpc"))
        .await
        .expect("connect rpc");
    let tx_srv_cap = WireTransport::from_owned_wire_client(
        c_rpc,
        WireTransportConfig::default().with_timeout(Duration::from_secs(10)),
    )
    .expect("tx");
    let oversize_err = call::<BigReply>(&tx_srv_cap, &3000u32)
        .await
        .expect_err("reply exceeding server max_frame_bytes must return Protocol PayloadTooLarge");
    assert!(
        matches!(
            oversize_err,
            RpcError::Protocol {
                status: RpcStatus::PayloadTooLarge,
                ..
            }
        ),
        "expected Protocol PayloadTooLarge, got {oversize_err:?}"
    );
    let ok_followup = call::<WhoAmI>(&tx_srv_cap, &())
        .await
        .expect("multiplexed connection must stay healthy after oversize reply rejection");
    assert_eq!(ok_followup.value, token);
    drop(tx_srv_cap);

    // 3. Client `max_reply_body_bytes` exceeded fails fast (<500ms) with `ResponseTooLarge`
    //    instead of hanging for the 30s default timeout!
    let c_cli_cap =
        NvWireClient::connect_ws(&ws_url, &NvWireClientConfig::new(token.clone(), "cli-cap"))
            .await
            .expect("connect cli-cap");
    let tx_cli_cap = WireTransport::from_owned_wire_client(
        c_cli_cap,
        WireTransportConfig::default()
            .with_timeout(Duration::from_secs(30))
            .with_max_reply_body_bytes(128),
    )
    .expect("tx cli cap");
    let started = Instant::now();
    let cli_cap_err = call::<BigReply>(&tx_cli_cap, &512u32)
        .await
        .expect_err("reply exceeding client max_reply_body_bytes must fail immediately");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "BodyTooLarge must fail fast without waiting for 30s timeout (elapsed {:?})",
        started.elapsed()
    );
    assert!(
        matches!(
            cli_cap_err,
            RpcError::Transport(ref te) if te.kind == TransportErrorKind::ResponseTooLarge
        ),
        "expected Transport ResponseTooLarge, got {cli_cap_err:?}"
    );
    drop(tx_cli_cap);

    // 4. Terminal auth rejection in `ReconnectingWireClient`: calling `take_rpc_lane()` AFTER
    //    auth rejection must return `initial_epoch == 0` and an immediately-closed `events` rx.
    let bad_uri = NvWireUri {
        transport: NvWireTransportKind::Ws,
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(wire_server.wss_addr().port()),
        path: "/nativeview-wire".to_owned(),
        token: "tok_wrong_secret".to_owned(),
        cert_sha256: None,
        width: None,
        height: None,
    };
    let recon_bad = ReconnectingWireClient::spawn(
        bad_uri,
        NvWireClientConfig::new("tok_wrong_secret", "bad-auth"),
        ReconnectConfig {
            initial_backoff: Duration::from_millis(15),
            max_backoff: Duration::from_millis(30),
        },
        None,
    )
    .expect("spawn bad auth");
    assert!(
        wait_until(Duration::from_secs(2), || recon_bad.auth_rejections() >= 1).await,
        "bad token must hit terminal auth rejection"
    );
    // Give worker loop a tick to reach `close_rpc_lane()` after `auth_rejections` bump.
    tokio::time::sleep(Duration::from_millis(30)).await;
    let mut closed_lane = recon_bad.take_rpc_lane().expect("take rpc lane");
    assert_eq!(closed_lane.initial_epoch, 0);
    let ev = tokio::time::timeout(Duration::from_millis(500), closed_lane.events.recv())
        .await
        .expect("closed lane recv must resolve immediately, not hang");
    assert!(ev.is_none(), "closed lane must yield None, got {ev:?}");

    drop(recon_bad);
    wire_rpc.shutdown();
    wire_server.shutdown();
}

#[tokio::test]
async fn invalidation_bridge_promotes_above_4096_tags_without_sync_thrash() {
    let state = AppState::default();
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let rpc_server = build_demo_server(state, ServerConfig::default());
    let token = format!("tok_{}", generate_bearer_token());
    let wire_server = NvWireServer::bind_async(NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic"),
        "127.0.0.1:0".parse().expect("wss"),
        token.clone(),
    ))
    .await
    .expect("bind");
    let wire_rpc = WireRpcServer::attach_with_hub(
        &wire_server,
        rpc_server,
        Arc::clone(&hub),
        WireRpcServerConfig::default(),
    )
    .expect("attach");
    let ws_url = format!("ws://127.0.0.1:{}/nativeview-wire", wire_server.wss_addr().port());
    let client = NvWireClient::connect_ws(&ws_url, &NvWireClientConfig::new(token, "many-tags"))
        .await
        .expect("connect");
    let tx = WireTransport::from_owned_wire_client(client, WireTransportConfig::default())
        .expect("tx");
    let query = QueryClient::new(tx.clone());
    let bridge = attach_query_client(&tx, query.clone()).expect("bridge");

    assert!(
        wait_until(Duration::from_secs(2), || {
            bridge
                .last_watermark()
                .is_some_and(|(ep, _)| ep == hub.server_epoch())
        })
        .await
    );

    // Subscribe to 4,100 distinct item tags live (crossing `MAX_PUSH_SYNC_TAGS = 4096`).
    let mut last_handle = None;
    for id in 0..4100u64 {
        let h = query
            .subscribe::<GetItem>(&id, QueryOptions::default())
            .expect("sub");
        if id == 4099 {
            last_handle = Some(h);
        }
    }
    let h_last = last_handle.expect("handle 4099");
    let _ = query
        .fetch_handle::<GetItem>(h_last)
        .await
        .expect("fetch 4099");

    // Once promoted to `subscribe_all`, hub clears per-tag edges to 0 and subscribes the peer as
    // wildcard so tag #4099 (beyond the 4,096 per-tag cap) MUST still receive live invalidation!
    assert!(
        wait_until(Duration::from_secs(3), || {
            let mut out = Vec::new();
            hub.collect_targets_into(&[Tag64::keyed("item", 4099)], false, None, &mut out);
            !out.is_empty() && hub.live_edge_count() == 0
        })
        .await,
        "crossing 4096 active tags live must promote peer to subscribe_all on the hub"
    );

    // Adding more tags past 4,100 must NOT thrash `PushOp::Sync` (no extra server watermark bumps).
    let frames_before = wire_server.metrics().frames_received;
    for id in 4100..4110u64 {
        let _ = query
            .subscribe::<GetItem>(&id, QueryOptions::default())
            .expect("sub extra");
    }
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(
        wire_server.metrics().frames_received,
        frames_before,
        "additional tag deltas while already promoted above 4096 must not thrash PushOp::Sync"
    );

    // Publish tag #4099 -> must invalidate `h_last`!
    let _ = hub.publish(&[Tag64::keyed("item", 4099)], false, None);
    assert!(
        wait_until(Duration::from_secs(2), || {
            query.read::<GetItem>(h_last).is_invalidated
        })
        .await,
        "promoted peer must receive live invalidation for tag #4099"
    );

    drop(bridge);
    drop(query);
    drop(tx);
    wire_rpc.shutdown();
    wire_server.shutdown();
}
