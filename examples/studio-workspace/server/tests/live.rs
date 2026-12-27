//! Live 3-tier Studio server integration test:
//! - Tier 2: Native Rust QUIC `WireSyncTransport` CRDT peer
//! - Tier 3: Real HTTP/2 0-JS `HtmlDsdProjection` (`SyncLiveHttpService`) + `FormRoute` (`204 No Content`)
//! - 30 Hz remote cursor burst verified to emit ZERO DSD chunks (`PresenceSubscription::MetaOnly`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::header::{CONTENT_TYPE, ORIGIN};
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt as _, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use nativeview_backend_web::WebBackend;
use nativeview_rpc::{
    CONTENT_TYPE_FORM_URLENCODED, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs,
    RpcStatus, procedures,
};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use nativeview_studio_workspace_app::{
    DEFAULT_WORKSPACE_TITLE, LIVE_ADD_NOTE_PATH, LIVE_UPDATE_TITLE_PATH, STUDIO_ROOM_ID,
    SYNC_EDITS_COUNTER_KEY, WORKSPACE_TITLE_KEY, make_studio_live_room_surface,
    register_web_systems,
};
use nativeview_sync::{RoomConfig, RoomStatus, SystemSyncRandom};
use nativeview_sync_server::{
    HtmlDsdConfig, RoomRegistry, SyncLiveHttpConfig, SyncLiveHttpService, SyncWireServer,
    SyncWireServerConfig, UiHostPool, UiHostPoolConfig, UiHostAppFactory,
    WireSyncTransport,
};
use nativeview_sync_view::RoomHandle;
use nativeview_wire::{
    NvWireClientConfig, NvWireServer, NvWireServerConfig, NvWireTransportKind, NvWireUri,
    ReconnectConfig,
};
use tokio::net::{TcpListener, TcpStream};

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct TestTitleReq {
    #[n(0)]
    title: String,
}

impl FormDecode for TestTitleReq {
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
struct TestOkRes {
    #[n(0)]
    ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum TestRoomErr {
    #[n(0)]
    Unavailable,
}

impl DomainStatus for TestRoomErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unavailable
    }
}

procedures! {
    action TestUpdateTitle = "studio.test.v1.Room/UpdateTitle" (TestTitleReq) -> TestOkRes, TestRoomErr;
}

#[derive(Clone)]
struct TestHttpState {
    sync_wire: Arc<SyncWireServer>,
}

fn make_test_web_backend() -> WebBackend {
    let mut b = WebBackend::new();
    register_web_systems(b.table_registry_mut());
    b
}

async fn read_until_contains(
    body: &mut hyper::body::Incoming,
    needle: &str,
    timeout: Duration,
) -> Option<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut buf = String::new();
    loop {
        if buf.contains(needle) {
            return Some(buf);
        }
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            return None;
        }
        match tokio::time::timeout(rem, body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data()
                    && !data.is_empty()
                {
                    buf.push_str(&String::from_utf8_lossy(&data));
                }
            }
            _ => return None,
        }
    }
}

async fn read_chunk_timeout(
    body: &mut hyper::body::Incoming,
    timeout: Duration,
) -> Option<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            return None;
        }
        match tokio::time::timeout(rem, body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data()
                    && !data.is_empty()
                {
                    return Some(String::from_utf8_lossy(&data).into_owned());
                }
            }
            _ => return None,
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn studio_live_room_three_tier_quic_and_http2_dsd_convergence() {
    let registry = RoomRegistry::new();
    registry
        .create_default_room(RoomConfig::new(STUDIO_ROOM_ID).with_max_peers(32))
        .expect("create room");

    let ui_pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 2,
        max_sessions_per_worker: 16,
    })
    .expect("ui pool");

    let wire_cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("addr"),
        "127.0.0.1:0".parse().expect("addr"),
        "studio-test-token",
    );
    let wire_server = Arc::new(
        NvWireServer::bind_async(wire_cfg)
            .await
            .expect("bind wire"),
    );
    let sync_wire = Arc::new(
        SyncWireServer::attach(
            Arc::clone(&wire_server),
            registry.clone(),
            Some(ui_pool.clone()),
            SyncWireServerConfig::default().with_presence_tick_interval(Duration::from_millis(20)),
        )
        .expect("attach sync wire"),
    );

    let mut rpc = RpcRegistry::<TestHttpState, (), CborCodec>::builder();
    rpc.register_with_form::<TestUpdateTitle, _, _>(
        |cx: Cx<TestHttpState, ()>, req: TestTitleReq| async move {
            let title = req.title;
            let res = cx.state.sync_wire.mutate_room_doc(STUDIO_ROOM_ID, |doc| {
                let r1 = doc.set_lww(WORKSPACE_TITLE_KEY.state_key(), &title, now_ms())?;
                let r2 = doc.pn_increment(SYNC_EDITS_COUNTER_KEY.state_key(), 1)?;
                Ok(vec![r1, r2])
            });
            match res {
                Ok(_) => Ok(TestOkRes { ok: true }),
                Err(_) => Err(TestRoomErr::Unavailable),
            }
        },
    );

    let server = Server::new(
        TestHttpState {
            sync_wire: Arc::clone(&sync_wire),
        },
        rpc.build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["http://localhost", "http://127.0.0.1"]),
        ServerConfig::default().with_form_route::<TestUpdateTitle>(
            LIVE_UPDATE_TITLE_PATH,
            "/rooms/live",
        ),
    );
    let mut live_cfg = SyncLiveHttpConfig::new("/rooms/live", STUDIO_ROOM_ID);
    live_cfg.dsd_config = HtmlDsdConfig::default()
        .with_title("Studio Live DSD Test")
        .with_max_live_updates(16)
        .with_keepalive_interval(Duration::ZERO)
        .try_with_compaction_redirect("/rooms/live")
        .expect("redirect");

    let app_factory: UiHostAppFactory = Arc::new(make_studio_live_room_surface);
    let live_service = SyncLiveHttpService::new(
        server,
        registry.clone(),
        ui_pool.clone(),
        app_factory,
        Arc::new(make_test_web_backend),
        live_cfg,
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind http");
    let http_addr = listener.local_addr().expect("addr");
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let svc_clone = live_service.clone();
    tokio::spawn(async move {
        let _ = nativeview_http_hyper::serve_service_with_shutdown(listener, svc_clone, async move {
            let _ = shutdown_rx.await;
        })
        .await;
    });

    // Connect Native QUIC CRDT peer via WireSyncTransport.
    let native_room = RoomHandle::local_client(STUDIO_ROOM_ID, &SystemSyncRandom).expect("client");
    let quic_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(wire_server.quic_addr().port()),
        wss_port: None,
        token: "studio-test-token".to_owned(),
        cert_sha256: Some(wire_server.cert_sha256()),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let mut native_peer = WireSyncTransport::connect_sync(
        native_room.clone(),
        quic_uri,
        NvWireClientConfig::new("studio-test-token", "native-studio")
            .with_cert_sha256(wire_server.cert_sha256()),
        ReconnectConfig::default(),
        None,
    )
    .expect("native QUIC connect");

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && native_room.status() != RoomStatus::Connected {
        let _ = native_peer.pump(now_ms());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(native_room.status(), RoomStatus::Connected);

    // Connect 0-JS HTTP/2 DSD browser client.
    let tcp = TcpStream::connect(http_addr).await.expect("h2 connect");
    let (mut h2_tx, h2_conn) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(tcp))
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
    let live_resp = h2_tx.send_request(get_live).await.expect("GET live");
    assert_eq!(live_resp.status(), StatusCode::OK);
    let live_cookie = live_resp
        .headers()
        .get_all(http::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|s| s.split(';').next().map(str::to_owned))
        .expect("Set-Cookie");
    let mut live_body = live_resp.into_body();
    let initial_html = read_until_contains(&mut live_body, "</template>", Duration::from_secs(2))
        .await
        .expect("initial DSD HTML");
    assert!(initial_html.contains(DEFAULT_WORKSPACE_TITLE));
    assert!(initial_html.contains("target=\"nv-sink\""));
    assert!(initial_html.contains(LIVE_UPDATE_TITLE_PATH));
    assert!(initial_html.contains(LIVE_ADD_NOTE_PATH));
    assert!(!initial_html.contains("<script"));

    // Native QUIC edit streams directly into 0-JS DSD `<slot>`!
    native_room
        .set_lww(WORKSPACE_TITLE_KEY, &"Native QUIC Title".to_owned())
        .expect("native title");
    let _ = native_peer.pump(now_ms());
    let chunk = read_until_contains(&mut live_body, "Native QUIC Title", Duration::from_secs(2))
        .await
        .expect("DSD chunk for native edit");
    assert!(chunk.contains("Native QUIC Title"), "got: {chunk}");

    // 0-JS FormRoute POST (with valid Origin + Cookie) returns 204 and propagates to Native peer!
    let post_form = Request::builder()
        .method(Method::POST)
        .uri(format!("http://localhost{LIVE_UPDATE_TITLE_PATH}"))
        .version(http::Version::HTTP_2)
        .header(ORIGIN, "http://localhost")
        .header("sec-fetch-site", "same-origin")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(http::header::COOKIE, &live_cookie)
        .body(Full::new(Bytes::from_static(b"title=From+ZeroJS+Studio")))
        .expect("form post");
    let post_resp = h2_tx.send_request(post_form).await.expect("send post");
    assert_eq!(post_resp.status(), StatusCode::NO_CONTENT);

    let dsd_after = read_until_contains(&mut live_body, "From ZeroJS Studio", Duration::from_secs(2))
        .await
        .expect("DSD chunk for 0-JS form");
    assert!(dsd_after.contains("From ZeroJS Studio"), "got: {dsd_after}");

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut native_saw_dsd = false;
    while Instant::now() < deadline {
        let _ = native_peer.pump(now_ms());
        if native_room.with_doc(|d| {
            d.read_lww_str(WORKSPACE_TITLE_KEY.state_key()) == Some("From ZeroJS Studio")
        }) {
            native_saw_dsd = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(native_saw_dsd, "Native QUIC peer must see 0-JS FormRoute update");

    // 30 Hz cursor burst from Native peer emits ZERO DSD chunks (MetaOnly guard!).
    native_room.set_local_cursor(10.0, 20.0);
    let _ = native_peer.pump(now_ms() + 100);
    let _ = read_chunk_timeout(&mut live_body, Duration::from_millis(150)).await;
    let base = now_ms() + 500;
    for step in 1..=12u64 {
        native_room.set_local_cursor(10.0 + step as f32 * 8.0, 20.0 + step as f32 * 4.0);
        let _ = native_peer.pump(base + step * 40);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let spurious = read_chunk_timeout(&mut live_body, Duration::from_millis(150)).await;
    assert!(
        spurious.is_none(),
        "0-JS Studio DSD must emit 0 chunks on 30 Hz cursor bursts, got: {spurious:?}"
    );

    let _ = shutdown_tx.send(());
}
