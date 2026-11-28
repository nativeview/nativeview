//! Live loopback E2E, concurrency, cancellation, multi-client push invalidation, reconnect
//! catch-up, backpressure coalescing, authorization, and adversarial wire-codec suites for
//! `nve-rpc-wire`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nve_http_hyper::{serve_rpc_with_shutdown, HyperTransport};
use nve_query::{QueryClient, QueryOptions};
use nve_rpc::{
    call, procedures, DomainStatus, ProcId, ReplyKind, RpcError, RpcStatus, Tag64,
    TransportErrorKind,
};
use nve_rpc_wire::{
    attach_query_client, encode_push_invalidate_into, encode_push_subscribe_into,
    encode_push_sync_into, encode_rpc_call_into, encode_rpc_cancel, encode_rpc_reply_into,
    CatchUpOutcome, PushInvalidateView, PushMessageView, RpcCallView, RpcMessageView, RpcReplyView,
    TagInvalidationHub, TagInvalidationHubConfig, WireCodecError, WireRpcServer,
    WireRpcServerConfig, WireTransport, WireTransportConfig, CATCHUP_RING_LEN,
    MAX_PUSH_DELTA_TAGS, MAX_PUSH_INVALIDATE_TAGS, MAX_PUSH_SYNC_TAGS, MAX_RPC_CALL_HEADERS,
    MAX_RPC_HEADER_NAME_BYTES, MAX_RPC_HEADER_VALUE_BYTES, MAX_RPC_REPLY_TAGS,
    PUSH_INVALIDATE_FLAG_ALL, RPC_REPLY_FLAG_HAS_MORE_CHUNKS, RPC_REPLY_FLAG_INVALIDATE_ALL,
};
use nve_server::{
    extract_bearer_token_strict, AuthError, AuthResolver, CsrfPolicy, Cx, RpcRegistry, Server,
    ServerConfig,
};
use nve_wire::{
    generate_bearer_token, NveWireChannel, NveWireClient, NveWireClientConfig, NveWireFrame,
    NveWireKind, NveWireServer, NveWireServerConfig, NveWireTransportKind, NveWireUri,
    ReconnectConfig, ReconnectingWireClient, WireInboundItem,
};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct Issue {
    #[n(0)]
    id: u64,
    #[n(1)]
    title: String,
    #[n(2)]
    author: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct SlowReq {
    #[n(0)]
    id: u64,
    #[n(1)]
    delay_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct CreateIssueReq {
    #[n(0)]
    title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DemoErr {
    #[n(0)]
    EmptyTitle,
}

impl DomainStatus for DemoErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unprocessable
    }
}

procedures! {
    query ListIssues = "demo.v1.Issues/List" (u64) -> Vec<Issue>, DemoErr,
        tags |_req, sink| { sink.push(Tag64::of("issues.list")); };
    query GetItem = "demo.v1.Items/Get" (u64) -> String, DemoErr,
        tags |id, sink| { sink.push(Tag64::keyed("item", *id)); };
    query SlowEcho = "demo.v1.Test/SlowEcho" (SlowReq) -> u64, DemoErr;
    query WhoAmI = "demo.v1.Auth/WhoAmI" (()) -> String, DemoErr;
    action CreateIssue = "demo.v1.Issues/Create" (CreateIssueReq) -> Issue, DemoErr,
        invalidates |_req, sink| { sink.push(Tag64::of("issues.list")); };
}

#[derive(Clone, Default)]
struct AppState {
    issues: Arc<Mutex<Vec<Issue>>>,
    slow_started: Arc<AtomicUsize>,
    slow_aborted: Arc<AtomicUsize>,
    slow_finished: Arc<AtomicUsize>,
}

struct AbortProbe {
    aborted: Arc<AtomicUsize>,
    completed: bool,
}

impl Drop for AbortProbe {
    fn drop(&mut self) {
        if !self.completed {
            self.aborted.fetch_add(1, Ordering::AcqRel);
        }
    }
}

#[derive(Clone)]
struct BearerPrincipalAuth;

impl AuthResolver<AppState, String> for BearerPrincipalAuth {
    fn try_resolve_sync(
        &self,
        _state: &AppState,
        headers: &http::HeaderMap,
    ) -> Option<Result<String, AuthError>> {
        match extract_bearer_token_strict(headers) {
            Ok(Some(tok)) if tok.starts_with("user_") || tok.starts_with("tok_") => {
                Some(Ok(tok.to_owned()))
            }
            Ok(Some(_)) => Some(Err(AuthError::unauthenticated("unknown bearer principal"))),
            Ok(None) => Some(Err(AuthError::unauthenticated("missing bearer token"))),
            Err(_) => Some(Err(AuthError::unauthenticated("malformed bearer header"))),
        }
    }

    fn resolve<'a>(
        &'a self,
        state: &'a AppState,
        headers: &'a http::HeaderMap,
    ) -> nve_rpc::BoxFuture<'a, Result<String, AuthError>> {
        let res = self
            .try_resolve_sync(state, headers)
            .unwrap_or_else(|| Err(AuthError::unauthenticated("missing bearer token")));
        Box::pin(async move { res })
    }
}

fn build_demo_server(
    state: AppState,
    config: ServerConfig,
) -> Server<AppState, String, BearerPrincipalAuth> {
    let mut reg = RpcRegistry::<AppState, String>::builder();
    reg.register::<ListIssues, _, _>(|cx: Cx<AppState, String>, _page: u64| async move {
        Ok(cx
            .state
            .issues
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    });
    reg.register::<GetItem, _, _>(|cx: Cx<AppState, String>, id: u64| async move {
        Ok(format!("item-{id}-{}", cx.principal))
    });
    reg.register::<WhoAmI, _, _>(|cx: Cx<AppState, String>, (): ()| async move {
        Ok(cx.principal)
    });
    reg.register::<SlowEcho, _, _>(|cx: Cx<AppState, String>, req: SlowReq| async move {
        cx.state.slow_started.fetch_add(1, Ordering::AcqRel);
        let mut probe = AbortProbe {
            aborted: Arc::clone(&cx.state.slow_aborted),
            completed: false,
        };
        if req.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(req.delay_ms)).await;
        }
        probe.completed = true;
        cx.state.slow_finished.fetch_add(1, Ordering::AcqRel);
        Ok(req.id)
    });
    reg.register::<CreateIssue, _, _>(|cx: Cx<AppState, String>, req: CreateIssueReq| async move {
        if req.title.trim().is_empty() {
            return Err(DemoErr::EmptyTitle);
        }
        let mut guard = cx.state.issues.lock().unwrap_or_else(|e| e.into_inner());
        let id = (guard.len() as u64) + 1;
        let issue = Issue {
            id,
            title: req.title,
            author: cx.principal,
        };
        guard.push(issue.clone());
        Ok(issue)
    });
    Server::new(
        state,
        reg.build(),
        BearerPrincipalAuth,
        CsrfPolicy::allow_origins(["http://127.0.0.1"]),
        config,
    )
}

async fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pred()
}

#[tokio::test]
async fn live_quic_webtransport_wss_roundtrip_out_of_order_auth_override_and_cancel() {
    let state = AppState::default();
    let rpc_server = build_demo_server(state.clone(), ServerConfig::default());
    let wire_cfg = NveWireServerConfig::new(
        "127.0.0.1:0".parse().expect("quic addr"),
        "127.0.0.1:0".parse().expect("wss addr"),
        "unused-static",
    )
    .with_token_verifier(Arc::new(|tok: &str| {
        tok.starts_with("user_") || tok.starts_with("tok_")
    }));
    let wire_server = NveWireServer::bind_async(wire_cfg)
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
    let client_cfg = NveWireClientConfig::new("user_alice", "test-client").with_cert_sha256(cert);

    // 1. Raw QUIC (`nve-wire-2` dedicated stream 1)
    let quic_client = NveWireClient::connect_quic(wire_server.quic_addr(), &client_cfg)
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
    let wt_url = format!("https://127.0.0.1:{}/nve-wire", wire_server.quic_addr().port());
    let wt_client = NveWireClient::connect_webtransport(&wt_url, &client_cfg)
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
    let wss_url = format!("wss://127.0.0.1:{}/nve-wire", wire_server.wss_addr().port());
    let wss_client = NveWireClient::connect_ws(&wss_url, &client_cfg)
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
async fn live_nve2_ui_overflow_flood_never_drops_rpc_or_push_on_dedicated_stream1() {
    let state = AppState::default();
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let rpc_server = build_demo_server(
        state,
        ServerConfig::default().with_invalidation_hook(hub.invalidation_hook()),
    );
    let token = format!("tok_{}", generate_bearer_token());
    let wire_server = NveWireServer::bind_async(NveWireServerConfig::new(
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

    let uri = NveWireUri {
        transport: NveWireTransportKind::Quic,
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire_server.quic_addr().port()),
        wss_port: None,
        path: "/nve-wire".to_owned(),
        token: token.clone(),
        cert_sha256: Some(wire_server.cert_sha256()),
        width: None,
        height: None,
    };
    let wire_cfg = NveWireClientConfig::new(token, "flood-client")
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
    let _bridge = attach_query_client(&transport, query.clone()).expect("attach bridge");

    let handle = query
        .subscribe::<ListIssues>(&0, QueryOptions::default())
        .expect("sub");
    let _ = query.fetch_handle::<ListIssues>(handle).await.expect("fetch");
    assert!(
        wait_until(Duration::from_secs(2), || hub.live_edge_count() >= 1).await,
        "client tag subscription must reach server hub"
    );

    // Flood 700 NVE2 CommandDelta frames (overflowing the combined 256+256=512-slot lossy UI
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

    drop(_bridge);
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

    // Start Hyper HTTP/1.1 server sharing the exact same `nve_server::Server` + `hub`.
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

    // Start `nve-wire` server + `WireRpcServer` sharing `rpc_server` + `hub`.
    let wire_server = NveWireServer::bind_async(
        NveWireServerConfig::new(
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
    let client_a = NveWireClient::connect_quic(
        wire_server.quic_addr(),
        &NveWireClientConfig::new("user_alice", "client-a").with_cert_sha256(cert),
    )
    .await
    .expect("connect a");
    let client_b = NveWireClient::connect_quic(
        wire_server.quic_addr(),
        &NveWireClientConfig::new("user_bob", "client-b").with_cert_sha256(cert),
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
    assert_eq!(
        inv_ver_after_action_a,
        inv_ver_before_a + 1,
        "Client A must invalidate exactly once from its own RPC reply"
    );

    // Client B receives push invalidation automatically.
    assert!(
        wait_until(Duration::from_secs(2), || {
            query_b.read::<ListIssues>(hb).is_invalidated
        })
        .await,
        "Client B must receive real-time PushOp::Invalidate"
    );

    // Wait briefly and prove Client A did NOT receive a self-echo invalidation bump!
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        query_a.read::<ListIssues>(ha).invalidation_version,
        inv_ver_after_action_a,
        "exclude_session must suppress self-echo double invalidation on Client A"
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
        })
        .await,
        "HTTP POST Action must fire ServerConfig::invalidation_hook and invalidate all subscribed wire clients"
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

#[tokio::test]
async fn live_disconnect_fail_fast_and_reconnect_ring_catchup_wrap_and_restart() {
    let state = AppState::default();
    let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig::default()));
    let rpc_server = build_demo_server(
        state.clone(),
        ServerConfig::default().with_invalidation_hook(hub.invalidation_hook()),
    );
    let token = format!("tok_{}", generate_bearer_token());
    let wire_server = NveWireServer::bind_async(NveWireServerConfig::new(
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
    let c1 = NveWireClient::connect_quic(
        wire_server.quic_addr(),
        &NveWireClientConfig::new(token.clone(), "ff-client")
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
    let ws_uri = NveWireUri {
        transport: NveWireTransportKind::Ws,
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(wss_port),
        path: "/nve-wire".to_owned(),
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
                NveWireClientConfig::new(tok, "catchup-client"),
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
    let _bridge = attach_query_client(&tx_recon, query.clone()).expect("attach bridge");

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
    // Give baseline watermark from Server 1 a moment to land on `query`'s bridge, then shut down
    // Server 1 and bring up Server 2 on the exact same WS port with a brand-new `hub2` (new epoch).
    tokio::time::sleep(Duration::from_millis(80)).await;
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
    let wire_server2 = NveWireServer::bind_async(NveWireServerConfig::new(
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

    drop(_bridge);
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
    let wire_server = NveWireServer::bind_async(NveWireServerConfig::new(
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

    let ws_uri = NveWireUri {
        transport: NveWireTransportKind::Ws,
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(proxy_port),
        path: "/nve-wire".to_owned(),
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
            NveWireClientConfig::new(token, "proxy-client"),
            recon_cfg,
            None,
        )
    })
    .await
    .expect("join")
    .expect("connect via proxy");

    let tx = WireTransport::attach(&recon, WireTransportConfig::default()).expect("attach");
    let query = QueryClient::new(tx.clone());
    let _bridge = attach_query_client(&tx, query.clone()).expect("bridge");

    let h1 = query
        .subscribe::<GetItem>(&1, QueryOptions::default())
        .expect("sub 1");
    let h2 = query
        .subscribe::<GetItem>(&2, QueryOptions::default())
        .expect("sub 2");
    let _ = query.fetch_handle::<GetItem>(h1).await.expect("fetch 1");
    let _ = query.fetch_handle::<GetItem>(h2).await.expect("fetch 2");
    assert!(wait_until(Duration::from_secs(2), || hub.live_edge_count() == 2).await);
    // Let baseline watermark arrive on client bridge.
    tokio::time::sleep(Duration::from_millis(80)).await;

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
    drop(_bridge);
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

#[tokio::test]
async fn hub_outbound_backpressure_coalesces_into_pending_invalidate_all() {
    let token = format!("tok_{}", generate_bearer_token());
    let wire_server = NveWireServer::bind_async(NveWireServerConfig::new(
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
    let client = NveWireClient::connect_ws(
        &format!("ws://127.0.0.1:{}/nve-wire", wire_server.wss_addr().port()),
        &NveWireClientConfig::new(token, "slow-peer"),
    )
    .await
    .expect("connect ws");
    let ev = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    let nve_wire::NveWirePeerEvent::PeerConnected { session_id, .. } = ev else {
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
            if let nve_wire::RpcLaneEvent::Frame(f) = ev
                && let Ok(view) = PushInvalidateView::decode(&f.payload)
                && view.invalidate_all
            {
                saw_all_bg.store(true, Ordering::Release);
                break;
            }
        }
    });

    assert!(
        wait_until(Duration::from_secs(3), || {
            let _ = hub.flush_peer(session_id);
            saw_all.load(Ordering::Acquire)
        })
        .await,
        "flushing a drained peer must deliver the coalesced INVALIDATE_ALL frame"
    );
    assert!(!hub.peer_has_pending_invalidate_all(session_id));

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

    // Confirm `NveWireFrame` channel helpers remain consistent.
    let f = NveWireFrame::new(NveWireKind::Rpc, 1, encode_rpc_cancel(1).to_vec());
    assert_eq!(f.channel, NveWireChannel::Rpc);
    assert!(f.channel.is_rpc_lane());
}
