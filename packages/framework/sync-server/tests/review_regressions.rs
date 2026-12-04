#![cfg(feature = "dioxus")]
//! Targeted regression tests covering every P0/P1/P2 finding from the Slice 3 4-lens review.

use core::pin::Pin;
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::{Context, Poll};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use dioxus_core::Element;
use futures_util::{SinkExt as _, StreamExt as _};
use http::header::{
    ACCESS_CONTROL_ALLOW_ORIGIN, AUTHORIZATION, CONTENT_TYPE, COOKIE, LOCATION, ORIGIN, SET_COOKIE,
};
use http::{HeaderMap, Method, Request, StatusCode, Version};
use http_body_util::Full;
use hyper::body::{Body, Frame};
use hyper::service::Service;
use nativeview_abi::SurfaceId;
use nativeview_backend_web::{StreamingError, StreamingMode, WebBackend};
use nativeview_dioxus::prelude::*;
use nativeview_interop::crdt::{
    CrdtRecord, CrdtValue, HlcTimestamp, NvCrdtDelta, OpId, PeerId, VersionVector,
};
use nativeview_rpc::{
    procedures, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, RpcStatus,
    CONTENT_TYPE_FORM_URLENCODED,
};
use nativeview_server::{
    AnonymousAuth, AuthError, AuthResolver, CorsPolicy, CsrfPolicy, Cx, RpcRegistry, Server,
    ServerConfig,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_sync::{
    encode_single_presence_into, PeerRole, PresenceEntryHeader, PresenceEntryRef,
    PresenceFrameView, PresenceOp, RoomConfig, RoomId, RoomStatus, SessionId, SyncBody, SyncError,
    SyncFrame, SyncKey, PRESENCE_SINGLE_UPDATE_BUF_LEN, RESERVED_SERVER_PEER_MIN,
    SYNC_FLAG_FULL_SNAPSHOT,
};
use nativeview_sync_dioxus::{use_synced_state, LiveSlot, RoomHandle, RoomProvider};
use nativeview_sync_server::{
    HtmlDsdConfig, HtmlDsdProjection, PresenceSubscription, RoomRegistry, RoomUiEvent,
    SyncLiveHttpConfig, SyncLiveHttpService, SyncPresenceTickScratch, SyncWireServer,
    SyncWireServerConfig, UiHostAppFactory, UiHostControl, UiHostPool, UiHostPoolConfig,
    UiProjection, WireSyncTransport, DEFAULT_LIVE_SESSION_COOKIE, DEFAULT_LIVE_SESSION_QUERY,
};
use nativeview_tables::tables::{DebugId, TextContent, Visual};
use nativeview_web_html::{StreamBoundary, StreamSlotRole};
use nativeview_wire::{
    generate_bearer_token, NvWireChannel, NvWireClient, NvWireClientConfig, NvWireFrame,
    NvWireKind, NvWireServer, NvWireServerConfig, NvWireTransportKind, NvWireUri,
    ReconnectConfig,
};

const TITLE_KEY: SyncKey<String> = SyncKey::of("reg.title");

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

fn quic_uri(port: u16, token: &str, cert_sha: [u8; 32]) -> NvWireUri {
    NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(port),
        wss_port: None,
        token: token.to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/nativeview-wire".to_owned(),
        width: None,
        height: None,
    }
}

#[derive(Clone)]
struct SimpleProps {
    room: RoomHandle,
}

impl PartialEq for SimpleProps {
    fn eq(&self, other: &Self) -> bool {
        self.room == other.room
    }
}

fn simple_root(props: SimpleProps) -> Element {
    rsx! {
        RoomProvider {
            room: props.room,
            SimpleView {}
        }
    }
}

#[component]
fn SimpleView() -> Element {
    let title = use_synced_state(TITLE_KEY, || "Init".to_owned());
    let cur = title.get();
    rsx! {
        view {
            LiveSlot {
                id: "main".to_owned(),
                text { "title={cur}" }
            }
        }
    }
}

fn simple_factory() -> UiHostAppFactory {
    Arc::new(|room| {
        DioxusSurface::new_with_props(
            SurfaceId::from_raw(1).expect("surface 1"),
            simple_root,
            SimpleProps { room },
        )
    })
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct TitleForm {
    #[n(0)]
    title: String,
}

impl FormDecode for TitleForm {
    fn from_form(form: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = form.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "required");
        }
        errs.into_result(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct OkRes {
    #[n(0)]
    ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DemoErr {
    #[n(0)]
    Failed,
}

impl DomainStatus for DemoErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unavailable
    }
}

procedures! {
    action UpdateTitle = "reg.v1.Room/UpdateTitle" (TitleForm) -> OkRes, DemoErr;
    action PingRpc = "reg.v1.Room/Ping" (TitleForm) -> OkRes, DemoErr;
}

/// Body recording whether any server code attempted to poll a single byte from it.
struct TrackedUnpolledBody {
    polled: Arc<AtomicBool>,
}

impl Body for TrackedUnpolledBody {
    type Data = Bytes;
    type Error = &'static str;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        self.polled.store(true, Ordering::Release);
        Poll::Ready(Some(Err("body must not be polled when preflight fails")))
    }
}

fn extract_set_cookie_value(
    resp: &http::Response<nativeview_http_hyper::HttpBody>,
    name: &str,
) -> Option<String> {
    let prefix = format!("{name}=");
    for val in resp.headers().get_all(SET_COOKIE) {
        if let Ok(s) = val.to_str()
            && let Some(rest) = s.strip_prefix(&prefix)
        {
            let value = rest.split(';').next().unwrap_or("");
            return Some(value.to_owned());
        }
    }
    None
}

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
        ) -> Pin<Box<dyn core::future::Future<Output = Result<String, AuthError>> + Send + 'a>> {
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
    assert_eq!(pool.available_permits(), 2, "401 must not allocate a UiHostPool session");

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
                |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &req.title, now_ms())?]),
                &mut out,
            );
            Ok(OkRes { ok: true })
        },
    );
    let rpc = rpc_builder.build();
    let cfg =
        ServerConfig::default().with_form_route::<UpdateTitle>("/rooms/update-title", "/rooms/live");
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
                .uri(format!("/rooms/update-title?{DEFAULT_LIVE_SESSION_QUERY}={tok_b}"))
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
    assert_eq!(pool.available_permits(), 3, "dropped HTTP/2 stream must reclaim UiHostPool permit");
    assert_eq!(svc.live_sessions().len(), 1, "dropped HTTP/2 stream must unregister live token");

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
        .open_ui_subscription(room_id, PresenceSubscription::None, now_ms())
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
        if handle.control_tx.try_send(UiHostControl::KeyframeRequest).is_err() {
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
    .with_token_verifier(Arc::new(|tok: &str| tok == "thin-peer" || tok == "crdt-peer"))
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
        .send(tokio_tungstenite::tungstenite::Message::Binary(hello.into()))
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

    let crdt_room = RoomHandle::local_client(room_id, PeerId::new(42));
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
    assert!(!thin2.is_connected(), "PoolOverloaded thin client must be evicted");

    // 3. Flood 64 KiB mutations while stalled thin1 never reads so the loopback TCP buffer fills,
    //    backpressure coalesces without spinning, and thin1 evicts at slow_peer_timeout!
    let pad = "F".repeat(64 * 1024);
    for i in 0..40usize {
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
    assert_eq!(pool.available_permits(), 1, "evicted thin client must release UiHostPool permit");

    drop(ws_stalled);
    let _ = crdt.disconnect_graceful(now_ms());
    sync_srv.shutdown();
    wire.shutdown();
}

// ============================================================================
// P1 #6, #8, #11, #14: Registry overflow resync, multi-room switch, MetaOnly hygiene, OOO CRDT & PeerId
// ============================================================================

#[test]
fn p1_6_p1_8_p1_11_p1_14_registry_correctness_and_security_invariants() {
    let room_a = RoomId::of("reg-room-a");
    let room_b = RoomId::of("reg-room-b");
    let reg = RoomRegistry::new();
    let mut cfg_a = RoomConfig::new(room_a);
    cfg_a.presence_ttl_ms = 100;
    reg.create_default_room(cfg_a);
    reg.create_default_room(RoomConfig::new(room_b));

    let t0 = 10_000u64;
    let mut out = Vec::new();

    // P1 #14 (part 2): Reject client JoinRoom claiming reserved server PeerId range.
    for bad_peer in [
        RESERVED_SERVER_PEER_MIN,
        RESERVED_SERVER_PEER_MIN + 7,
        u64::MAX - 1,
        u64::MAX,
    ] {
        let bad_join = SyncFrame::new(
            room_a,
            SyncBody::JoinRoom {
                peer_id: PeerId::new(bad_peer),
                role: PeerRole::CrdtPeer,
                token: String::new(),
                version_vector: VersionVector::new(),
            },
        )
        .encode_bytes()
        .expect("enc");
        let err = reg
            .handle_sync_frame_bytes(SessionId::new(99).expect("s"), &bad_join, t0, &mut out)
            .expect_err("reserved server PeerId MUST be rejected");
        assert!(
            matches!(err, nativeview_sync_server::SyncServerError::Sync(SyncError::Unauthorized(_))),
            "expected Unauthorized for {bad_peer:#x}, got {err:?}"
        );
    }

    // P1 #11: Join peer 1 and peer 2 BEFORE any MetaOnly subscriber exists, let peer 2 TTL-expire
    // in tick_presence_into, then subscribe MetaOnly and send 10 pure cursor moves -> 0 wakes!
    let s1 = SessionId::new(1).expect("s1");
    let s2 = SessionId::new(2).expect("s2");
    for (sid, pid) in [(s1, 10u64), (s2, 20u64)] {
        let join = SyncFrame::new(
            room_a,
            SyncBody::JoinRoom {
                peer_id: PeerId::new(pid),
                role: PeerRole::CrdtPeer,
                token: String::new(),
                version_vector: VersionVector::new(),
            },
        )
        .encode_bytes()
        .expect("enc");
        reg.handle_sync_frame_bytes(sid, &join, t0, &mut out).expect("join");
    }

    let mut cursor_buf = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    // Peer 2 establishes a presence slot at `t0`, then goes silent past `presence_ttl_ms` (100ms).
    let n2 = encode_single_presence_into(
        room_a,
        PresenceOp::Update,
        t0 as u32,
        PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id: PeerId::new(20),
                seq: 1,
                cursor_x_bits: 1.0f32.to_bits(),
                cursor_y_bits: 2.0f32.to_bits(),
                flags: 0,
                meta_len: 0,
            },
            meta: &[],
        },
        &mut cursor_buf,
    )
    .expect("enc p2");
    reg.handle_presence_bytes(s2, &cursor_buf[..n2], t0, &mut out)
        .expect("p2 presence");
    let n = encode_single_presence_into(
        room_a,
        PresenceOp::Update,
        (t0 + 60) as u32,
        PresenceEntryRef {
            header: PresenceEntryHeader {
                peer_id: PeerId::new(10),
                seq: 1,
                cursor_x_bits: 10.0f32.to_bits(),
                cursor_y_bits: 20.0f32.to_bits(),
                flags: 0,
                meta_len: 0,
            },
            meta: &[],
        },
        &mut cursor_buf,
    )
    .expect("enc cursor");
    reg.handle_presence_bytes(s1, &cursor_buf[..n], t0 + 60, &mut out)
        .expect("cursor keepalive");
    let mut scratch = SyncPresenceTickScratch::with_capacity(8);
    let (_, any_expired) = reg
        .tick_presence_into(t0 + 130, &mut scratch, |_, _, _| {})
        .expect("tick expire");
    assert!(any_expired, "peer 2 should have expired");

    let mut meta_sub = reg
        .open_ui_subscription(room_a, PresenceSubscription::MetaOnly, t0 + 130)
        .expect("meta sub");
    assert!(
        meta_sub.host_peer.as_u64() >= RESERVED_SERVER_PEER_MIN
            && meta_sub.host_peer.as_u64() < u64::MAX,
        "host_peer must lie in reserved server PeerId range"
    );
    for seq in 2..12u32 {
        let n = encode_single_presence_into(
            room_a,
            PresenceOp::Update,
            (t0 + 130 + u64::from(seq)) as u32,
            PresenceEntryRef {
                header: PresenceEntryHeader {
                    peer_id: PeerId::new(10),
                    seq,
                    cursor_x_bits: (seq as f32 * 5.0).to_bits(),
                    cursor_y_bits: (seq as f32 * 3.0).to_bits(),
                    flags: 0,
                    meta_len: 0,
                },
                meta: &[],
            },
            &mut cursor_buf,
        )
        .expect("enc cursor");
        reg.handle_presence_bytes(s1, &cursor_buf[..n], t0 + 130 + u64::from(seq), &mut out)
            .expect("cursor");
    }
    assert!(
        meta_sub.rx.try_recv().is_err(),
        "MetaOnly subscriber MUST NOT wake on pure cursor moves even after pre-sub joins/TTL expiry"
    );

    // P1 #14 (part 1): Out-of-order CRDT record (seq = 3 without 1, 2 -> version_vector stays 0)
    // MUST still immediately notify UI subscribers!
    let ooo_op = OpId::new(PeerId::new(10), 3);
    let ooo_rec = CrdtRecord::LwwSet {
        namespace: 0,
        entity_id: TITLE_KEY.state_key().raw(),
        field_id: 0,
        op_id: ooo_op,
        timestamp: HlcTimestamp::new(t0 + 200, 0, 10),
        value: CrdtValue::Utf8("OutOfOrderTitle".to_owned()),
    };
    let ooo_frame = SyncFrame::new(
        room_a,
        SyncBody::SyncDelta {
            room_epoch: 1,
            delta: NvCrdtDelta::new(PeerId::new(10), VersionVector::new(), vec![ooo_rec]),
        },
    )
    .encode_bytes()
    .expect("enc ooo");
    reg.handle_sync_frame_bytes(s1, &ooo_frame, t0 + 200, &mut out)
        .expect("handle ooo");
    match meta_sub.rx.try_recv() {
        Ok(RoomUiEvent::SyncDelta(raw)) => {
            let decoded = SyncFrame::decode(&raw, 1024 * 1024).expect("dec");
            // P1 #6: Incremental deltas MUST NOT set SYNC_FLAG_FULL_SNAPSHOT.
            assert_eq!(
                decoded.flags & SYNC_FLAG_FULL_SNAPSHOT,
                0,
                "incremental UI delta must NOT set SYNC_FLAG_FULL_SNAPSHOT"
            );
            meta_sub
                .room_handle
                .ingest_sync_frame(decoded, t0 + 200)
                .expect("ingest ooo");
            let val = meta_sub
                .room_handle
                .with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned));
            assert_eq!(val.as_deref(), Some("OutOfOrderTitle"));
        }
        other => panic!("expected immediate SyncDelta for out-of-order CRDT record, got {other:?}"),
    }

    // P1 #6: Overflow UI subscriber queue (>128 deltas) -> resync_if_needed converges to #160!
    for i in 1..=160u32 {
        out.clear();
        let val = format!("Burst-{i}");
        reg.mutate_room_doc(
            room_a,
            |doc| Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &val, t0 + 300 + u64::from(i))?]),
            &mut out,
        )
        .expect("mutate");
    }
    while let Ok(ev) = meta_sub.rx.try_recv() {
        if let RoomUiEvent::SyncDelta(raw) = ev {
            let frame = SyncFrame::decode(&raw, 1024 * 1024).expect("dec");
            let _ = meta_sub.room_handle.ingest_sync_frame(frame, t0 + 500);
        }
    }
    let before_resync = meta_sub
        .room_handle
        .with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned));
    assert_ne!(
        before_resync.as_deref(),
        Some("Burst-160"),
        "bounded queue should have shed tail mutations before resync"
    );
    let did_resync = meta_sub.resync_if_needed(t0 + 501).expect("resync");
    assert!(did_resync, "overflowed subscriber must trigger causal resync");
    let after_resync = meta_sub
        .room_handle
        .with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()).map(str::to_owned));
    assert_eq!(after_resync.as_deref(), Some("Burst-160"));

    // P1 #8: Switching s1 from room_a to room_b MUST cleanly evict s1 from room_a & notify UI!
    let s3 = SessionId::new(3).expect("s3");
    let join_s3 = SyncFrame::new(
        room_a,
        SyncBody::JoinRoom {
            peer_id: PeerId::new(30),
            role: PeerRole::CrdtPeer,
            token: String::new(),
            version_vector: VersionVector::new(),
        },
    )
    .encode_bytes()
    .expect("enc");
    reg.handle_sync_frame_bytes(s3, &join_s3, t0 + 600, &mut out)
        .expect("join s3");
    assert_eq!(reg.room_peer_count(room_a), 3);
    out.clear();
    let join_b = SyncFrame::new(
        room_b,
        SyncBody::JoinRoom {
            peer_id: PeerId::new(10),
            role: PeerRole::CrdtPeer,
            token: String::new(),
            version_vector: VersionVector::new(),
        },
    )
    .encode_bytes()
    .expect("enc");
    reg.handle_sync_frame_bytes(s1, &join_b, t0 + 610, &mut out)
        .expect("join room_b");
    assert_eq!(reg.room_peer_count(room_a), 2, "s1 must be evicted from room_a");
    assert_eq!(reg.room_peer_count(room_b), 1, "s1 must now belong to room_b");
    assert!(
        reg.with_room_presence(room_a, |p| p.get_by_session(s1).is_none())
            .unwrap_or(false),
        "s1 presence slot in room_a must be freed"
    );
    assert!(
        out.iter().any(|(sid, pkt)| {
            *sid == s3
                && pkt.channel == nativeview_sync::OutboundChannel::ReliablePresence
                && PresenceFrameView::decode(&pkt.payload)
                    .is_ok_and(|v| v.header.op == PresenceOp::PeerLeft)
        }),
        "room_a remaining peer s3 must receive reliable PeerLeft when s1 switches rooms"
    );
    let mut saw_ui_peer_left = false;
    while let Ok(ev) = meta_sub.rx.try_recv() {
        if let RoomUiEvent::Presence(raw) = ev
            && PresenceFrameView::decode(&raw).is_ok_and(|v| v.header.op == PresenceOp::PeerLeft)
        {
            saw_ui_peer_left = true;
        }
    }
    assert!(saw_ui_peer_left, "room_a UI subscriber must receive PeerLeft on room switch");
}

// ============================================================================
// P1 #7: Reliable PeerLeft retried on Presence lane (not CrdtDelta) after Backpressure
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p1_7_reliable_peer_left_retried_on_presence_lane_after_backpressure() {
    let room_id = RoomId::of("reg-peer-left-retry");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id));
    let token = generate_bearer_token();
    let wire = Arc::new(
        NvWireServer::bind_async(
            NvWireServerConfig::new(
                "127.0.0.1:0".parse().expect("quic"),
                "127.0.0.1:0".parse().expect("wss"),
                token.clone(),
            )
            .with_peer_outbound_cap(2)
            .with_slow_peer_timeout(Duration::from_secs(5)),
        )
        .await
        .expect("bind"),
    );
    let sync_srv = SyncWireServer::attach(
        Arc::clone(&wire),
        registry.clone(),
        None,
        SyncWireServerConfig::default().with_presence_tick_interval(Duration::from_millis(20)),
    )
    .expect("attach");

    // Peer 1 connects over raw WS so we can pause reading to induce exact outbound Backpressure.
    let ws_url = format!("ws://{}/nativeview-wire", wire.wss_addr());
    let (mut ws1, _) = tokio_tungstenite::connect_async(&ws_url).await.expect("ws1");
    let hello1 = NvWireFrame::new(
        NvWireKind::Hello,
        0,
        nativeview_wire::NvWireHello::new(&token, "peer1")
            .encode()
            .expect("hello1"),
    )
    .encode()
    .expect("enc");
    ws1.send(tokio_tungstenite::tungstenite::Message::Binary(hello1.into()))
        .await
        .expect("send hello1");
    let _ack1 = tokio::time::timeout(Duration::from_secs(2), ws1.next())
        .await
        .expect("ack1");
    let join1 = SyncFrame::new(
        room_id,
        SyncBody::JoinRoom {
            peer_id: PeerId::new(101),
            role: PeerRole::CrdtPeer,
            token: String::new(),
            version_vector: VersionVector::new(),
        },
    )
    .encode_bytes()
    .expect("join1");
    let join1_wire = NvWireFrame::new(NvWireKind::CrdtDelta, 1, join1.to_vec())
        .with_channel(NvWireChannel::StateSync)
        .encode()
        .expect("enc");
    ws1.send(tokio_tungstenite::tungstenite::Message::Binary(join1_wire.into()))
        .await
        .expect("send join1");

    let wait_p1 = Instant::now() + Duration::from_secs(2);
    while registry.room_peer_count(room_id) < 1 && Instant::now() < wait_p1 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(40), ws1.next()).await {}

    // Peer 2 joins via WireSyncTransport.
    let p2_room = RoomHandle::local_client(room_id, PeerId::new(202));
    let mut p2 = WireSyncTransport::connect_sync(
        p2_room.clone(),
        quic_uri(wire.quic_addr().port(), &token, wire.cert_sha256()),
        NvWireClientConfig::new(token.clone(), "peer2").with_cert_sha256(wire.cert_sha256()),
        ReconnectConfig::default(),
        None,
    )
    .expect("c2");
    let wait_p2 = Instant::now() + Duration::from_secs(2);
    while p2_room.status() != RoomStatus::Connected && Instant::now() < wait_p2 {
        let _ = p2.pump(now_ms());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(registry.room_peer_count(room_id), 2);

    // Fill Peer 1's outbound queue with large mutations while ws1 is NOT reading, then disconnect Peer 2!
    let big = "X".repeat(64 * 1024);
    for i in 0..16usize {
        let val = format!("{big}-{i}");
        let _ = sync_srv.mutate_room_doc(room_id, |doc| {
            Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &val, now_ms())?])
        });
    }
    let _ = p2.disconnect_graceful(now_ms());

    // Now resume reading ws1 and verify PeerLeft arrives on channel=Presence / kind=Presence!
    let mut saw_peer_left_on_presence = false;
    let deadline = Instant::now() + Duration::from_secs(4);
    while !saw_peer_left_on_presence && Instant::now() < deadline {
        if let Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(bin)))) =
            tokio::time::timeout(Duration::from_millis(150), ws1.next()).await
            && let Ok(frame) = NvWireFrame::decode(&bin, 4 * 1024 * 1024)
            && frame.kind == NvWireKind::Presence
            && frame.channel == NvWireChannel::Presence
            && PresenceFrameView::decode(&frame.payload)
                .is_ok_and(|v| v.header.op == PresenceOp::PeerLeft)
        {
            saw_peer_left_on_presence = true;
        }
    }
    assert!(
        saw_peer_left_on_presence,
        "retried reliable PeerLeft MUST arrive on NvWireChannel::Presence / NvWireKind::Presence"
    );

    sync_srv.shutdown();
    wire.shutdown();
}

// ============================================================================
// P1 #13: Zero-body-read FormRoute preflight + 413 on form & CORS 413 on RPC
// ============================================================================

#[tokio::test]
async fn p1_13_form_preflight_zero_body_read_and_cors_413_parity() {
    let room_id = RoomId::of("reg-preflight");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id));
    let pool = UiHostPool::with_config(UiHostPoolConfig::default()).expect("pool");

    let mut rpc_builder = RpcRegistry::<(), (), CborCodec>::builder();
    rpc_builder.register_with_form::<UpdateTitle, _, _>(|_, _| async { Ok(OkRes { ok: true }) });
    rpc_builder.register::<PingRpc, _, _>(|_, _| async { Ok(OkRes { ok: true }) });
    let rpc = rpc_builder.build();

    let cfg = ServerConfig {
        max_body_bytes: 64,
        ..ServerConfig::default()
    }
    .with_form_route::<UpdateTitle>("/rooms/update-title", "/rooms/live")
    .with_cors(CorsPolicy::allow_origins(["https://app.example"]));
    let server = Server::new(
        (),
        rpc,
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://app.example"]),
        cfg,
    );
    let svc = SyncLiveHttpService::new(
        server,
        registry,
        pool,
        simple_factory(),
        Arc::new(WebBackend::new),
        SyncLiveHttpConfig::new("/rooms/live", room_id),
    );

    // 1. Disallowed Origin on FormRoute with TrackedUnpolledBody -> 403 WITHOUT polling body!
    let body_polled = Arc::new(AtomicBool::new(false));
    let csrf_req = Request::builder()
        .method(Method::POST)
        .uri("/rooms/update-title")
        .header(ORIGIN, "https://evil.example")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .body(TrackedUnpolledBody {
            polled: Arc::clone(&body_polled),
        })
        .expect("req");
    let csrf_resp = svc.call(csrf_req).await.expect("infallible");
    assert_eq!(csrf_resp.status(), StatusCode::FORBIDDEN);
    assert!(
        !body_polled.load(Ordering::Acquire),
        "body MUST NOT be polled when FormRoute preflight rejects"
    );

    // 2. Oversized FormRoute body -> 413 Payload Too Large.
    let big_form = format!("title={}", "a".repeat(256));
    let big_form_req = Request::builder()
        .method(Method::POST)
        .uri("/rooms/update-title")
        .header(ORIGIN, "https://app.example")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .body(Full::new(Bytes::from(big_form)))
        .expect("req");
    let big_form_resp = svc.call(big_form_req).await.expect("infallible");
    assert_eq!(big_form_resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // 3. Oversized CORS RPC body -> 413 Payload Too Large WITH Access-Control-Allow-Origin header!
    let big_rpc_req = Request::builder()
        .method(Method::POST)
        .uri("/rpc/reg.v1.Room/Ping")
        .header(ORIGIN, "https://app.example")
        .header(CONTENT_TYPE, "application/cbor")
        .body(Full::new(Bytes::from(vec![0u8; 256])))
        .expect("req");
    let big_rpc_resp = svc.call(big_rpc_req).await.expect("infallible");
    assert_eq!(big_rpc_resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        big_rpc_resp
            .headers()
            .get(ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("https://app.example"),
        "413 body-read error on CORS RPC must preserve Access-Control-Allow-Origin"
    );
}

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
    registry.create_default_room(RoomConfig::new(room_id));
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

    let room = RoomHandle::local_client(room_id, PeerId::new(77));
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
            Ok(vec![doc.set_lww(TITLE_KEY.state_key(), &after_val, now_ms())?])
        })
        .expect("mutate");

    let mut total_malformed = 0usize;
    let wait_val = Instant::now() + Duration::from_secs(2);
    while Instant::now() < wait_val {
        let stats = transport.pump(now_ms()).expect("pump must survive malformed frame");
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
    registry.create_default_room(RoomConfig::new(room_id));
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
        let room = RoomHandle::local_client(room_id, PeerId::new(500 + round));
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
    registry.create_default_room(RoomConfig::new(room_id));

    // Part A: UiHostSessionHandle::close() while `output_tx` is 100% saturated and receiver is held.
    let pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 1,
        max_sessions_per_worker: 1,
    })
    .expect("pool");
    let sub = registry
        .open_ui_subscription(room_id, PresenceSubscription::None, now_ms())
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
    registry.create_default_room(RoomConfig::new(room_id));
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
