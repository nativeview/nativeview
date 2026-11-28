//! Real 3-tier Aether Studio multiplayer sync server serving **one shared `Room`** across:
//! 1. **Tier 1 (Browser WASM CRDT peers)**: `nve-sync-web` over WSS / WebTransport + static Studio assets.
//! 2. **Tier 2 (Native CRDT & Thin `NVE2` peers)**: `WireSyncTransport` / `ReconnectingWireClient` over QUIC/WSS.
//! 3. **Tier 3 (0-JS HTML DSD browser peers)**: `SyncLiveHttpService` (`HtmlDsdProjection`) over real
//!    TLS 1.3 + HTTP/2 (`h2`) with `<LiveSlot>`, `<Form method="post" target="nve-sink">` (`204 No Content`),
//!    strict `CsrfPolicy` (`Origin` / `Sec-Fetch-Site`), and `PresenceSubscription::MetaOnly`.
//!
//! Also includes a `--native-peer` mode connecting a real Native Rust `WireSyncTransport` peer over
//! QUIC into the running server so E2E suites drive all 3 tiers simultaneously.

mod native_peer;
mod static_files;

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use std::io::{self, Write as _};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http::{Method, Request, Response, StatusCode};
use hyper::body::Incoming;
use hyper::service::Service;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use nve_backend_web::WebBackend;
use nve_http_hyper::HttpBody;
use nve_rpc::{CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, RpcStatus, procedures};
use nve_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};
use nve_sync::{RoomConfig, RoomId};
use nve_sync_server::{
    HtmlDsdConfig, RoomRegistry, SyncLiveHttpConfig, SyncLiveHttpService, SyncWireServer,
    SyncWireServerConfig, UiHostAppFactory, UiHostPool, UiHostPoolConfig,
};
use nve_wire::{
    NveDevCertificate, NveWireServer, NveWireServerConfig, WsUpgradeDecision, WsUpgradePolicy,
    ensure_crypto_provider, generate_bearer_token, ws_http,
};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use nve_studio_workspace::{
    DEFAULT_STUDIO_ROOM_NAME, LIVE_ADD_NOTE_PATH, LIVE_UPDATE_TITLE_PATH, SHARED_NOTES_KEY,
    STUDIO_ROOM_ID, SYNC_EDITS_COUNTER_KEY, WORKSPACE_TITLE_KEY, make_studio_live_room_surface,
    register_web_systems,
};

// ============================================================================
// FormRoute RPC Procedures (0-JS `<form method="POST" target="nve-sink">`)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct UpdateTitleReq {
    #[n(0)]
    title: String,
}

impl FormDecode for UpdateTitleReq {
    fn from_form(form: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = form.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "title must not be empty");
        }
        errs.into_result(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct AddNoteReq {
    #[n(0)]
    note: String,
}

impl FormDecode for AddNoteReq {
    fn from_form(form: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let note = form.get("note").unwrap_or("").trim().to_owned();
        if note.is_empty() {
            errs.push("note", "note must not be empty");
        }
        errs.into_result(Self { note })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct MutationOkRes {
    #[n(0)]
    ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum StudioServerErr {
    #[n(0)]
    RoomUnavailable,
}

impl DomainStatus for StudioServerErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unavailable
    }
}

procedures! {
    action UpdateStudioTitle = "studio.v1.Room/UpdateTitle" (UpdateTitleReq) -> MutationOkRes, StudioServerErr;
    action AddStudioNote = "studio.v1.Room/AddNote" (AddNoteReq) -> MutationOkRes, StudioServerErr;
}

#[derive(Clone)]
struct StudioHttpState {
    sync_wire: Arc<SyncWireServer>,
    room_id: RoomId,
}

/// Origin allowlist guard for WSS upgrades so cross-origin CSWSH upgrades are rejected before `101`
/// while permitting loopback connections from the paired HTTPS origin.
struct LoopbackOriginWsPolicy {
    allowed_origins: Vec<String>,
}

impl WsUpgradePolicy for LoopbackOriginWsPolicy {
    fn check_upgrade(&self, _uri: &str, headers: &ws_http::HeaderMap) -> WsUpgradeDecision {
        if let Some(origin_hdr) = headers.get(http::header::ORIGIN) {
            let Ok(origin) = origin_hdr.to_str() else {
                return WsUpgradeDecision::Reject {
                    status: 403,
                    reason: "invalid Origin header".to_owned(),
                };
            };
            let trimmed = origin.trim().trim_end_matches('/');
            if !self
                .allowed_origins
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(trimmed))
            {
                return WsUpgradeDecision::Reject {
                    status: 403,
                    reason: "Origin not permitted for Studio sync WebSocket".to_owned(),
                };
            }
        }
        WsUpgradeDecision::Accept(None)
    }
}

/// Combined HTTPS/2 service routing static Studio WASM assets, `/health`, and `SyncLiveHttpService`
/// (`GET /rooms/live`, `POST /rooms/update-title`, `POST /rooms/add-note`).
#[derive(Clone)]
struct StudioCompositeService {
    live: SyncLiveHttpService<StudioHttpState, (), AnonymousAuth>,
    web_dir: Option<Arc<PathBuf>>,
    room_name: Arc<String>,
}

impl Service<Request<Incoming>> for StudioCompositeService {
    type Response = Response<HttpBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, req: Request<Incoming>) -> Self::Future {
        let this = self.clone();
        Box::pin(async move {
            let path = req.uri().path();
            if req.method() == Method::GET && path == "/health" {
                return Ok(static_files::text_response(
                    StatusCode::OK,
                    format!("ok room={}\n", this.room_name),
                ));
            }
            if path == "/rooms/live"
                || path == LIVE_UPDATE_TITLE_PATH
                || path == LIVE_ADD_NOTE_PATH
                || path.starts_with("/rpc/")
            {
                return this.live.call(req).await;
            }
            if req.method() == Method::GET
                && let Some(dir) = this.web_dir.as_deref()
            {
                if let Some(resp) = static_files::serve_static_file(dir, path).await {
                    return Ok(resp);
                }
                eprintln!("[studio-sync-server] static 404 path={path}");
            }
            Ok(static_files::text_response(
                StatusCode::NOT_FOUND,
                "not found\n",
            ))
        })
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

fn build_https_h2_tls_config(cert: &NveDevCertificate) -> Result<Arc<rustls::ServerConfig>, String> {
    let provider = ensure_crypto_provider();
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| format!("TLS protocol config failed: {e}"))?
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert_der.clone()], cert.private_key())
        .map_err(|e| format!("TLS cert config failed: {e}"))?;
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(tls))
}

fn parse_hex32(raw: &str) -> Result<[u8; 32], String> {
    let s = raw.trim().strip_prefix("0x").unwrap_or(raw.trim());
    if s.len() != 64 {
        return Err(format!("expected 64 hex chars for cert sha256, got {}", s.len()));
    }
    let mut out = [0u8; 32];
    for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hex = core::str::from_utf8(chunk).map_err(|_| "non-utf8 hex".to_owned())?;
        out[i] = u8::from_str_radix(hex, 16).map_err(|_| "invalid hex byte".to_owned())?;
    }
    Ok(out)
}

fn make_studio_web_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    register_web_systems(backend.table_registry_mut());
    backend
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("[studio-sync-server] {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--native-peer") {
        return run_native_peer_cli(&args).await;
    }

    let mut https_bind: SocketAddr = "127.0.0.1:0"
        .parse()
        .map_err(|e| format!("invalid default https bind: {e}"))?;
    let mut wss_bind: SocketAddr = "127.0.0.1:0"
        .parse()
        .map_err(|e| format!("invalid default wss bind: {e}"))?;
    let mut quic_bind: SocketAddr = "127.0.0.1:0"
        .parse()
        .map_err(|e| format!("invalid default quic bind: {e}"))?;
    let mut web_dir: Option<PathBuf> = std::env::var_os("NVE_STUDIO_WEB_DIR").map(PathBuf::from);
    let mut token = std::env::var("NVE_STUDIO_SYNC_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(generate_bearer_token);
    let mut thin_token = format!("{token}-thin");
    let mut room_name = DEFAULT_STUDIO_ROOM_NAME.to_owned();
    let mut max_live_updates: usize = 128;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--https-bind" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --https-bind")?;
                https_bind = v.parse().map_err(|e| format!("invalid --https-bind: {e}"))?;
            }
            "--wss-bind" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --wss-bind")?;
                wss_bind = v.parse().map_err(|e| format!("invalid --wss-bind: {e}"))?;
            }
            "--quic-bind" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --quic-bind")?;
                quic_bind = v.parse().map_err(|e| format!("invalid --quic-bind: {e}"))?;
            }
            "--web-dir" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --web-dir")?;
                web_dir = Some(PathBuf::from(v));
            }
            "--token" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --token")?;
                token = v.clone();
                thin_token = format!("{token}-thin");
            }
            "--thin-token" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --thin-token")?;
                thin_token = v.clone();
            }
            "--room" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --room")?;
                room_name = v.clone();
            }
            "--max-live-updates" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --max-live-updates")?;
                max_live_updates = v
                    .parse()
                    .map_err(|e| format!("invalid --max-live-updates: {e}"))?;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }

    let room_id = if room_name == DEFAULT_STUDIO_ROOM_NAME {
        STUDIO_ROOM_ID
    } else {
        RoomId::of(&room_name)
    };

    // Bind HTTPS/2 listener first so we know its exact canonical origin for CsrfPolicy & WS Origin checks.
    let https_listener = TcpListener::bind(https_bind)
        .await
        .map_err(|e| format!("failed to bind HTTPS listener {https_bind}: {e}"))?;
    let https_addr = https_listener
        .local_addr()
        .map_err(|e| format!("failed to query HTTPS local addr: {e}"))?;
    let https_origin = format!("https://127.0.0.1:{}", https_addr.port());
    let localhost_origin = format!("https://localhost:{}", https_addr.port());

    // Optional plain loopback HTTP/1.1 static-asset listener (W3C Secure Context on 127.0.0.1)
    // avoids Chromium's self-signed HTTP/2 ES-module socket-pool race when loading 13+ parallel
    // wasm-bindgen snippet chunks, while Tab 3 `/rooms/live` runs strictly on TLS 1.3 HTTP/2 (`h2`)
    // and Tab 1/Tab 2 sync strictly over TLS 1.3 WSS (`wss://`).
    let http_static = if web_dir.is_some() {
        let l = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("failed to bind HTTP static listener: {e}"))?;
        let addr = l
            .local_addr()
            .map_err(|e| format!("failed to query HTTP local addr: {e}"))?;
        Some((l, addr))
    } else {
        None
    };
    let mut ws_allowed_origins = vec![https_origin.clone(), localhost_origin.clone()];
    if let Some((_, addr)) = &http_static {
        ws_allowed_origins.push(format!("http://127.0.0.1:{}", addr.port()));
        ws_allowed_origins.push(format!("http://localhost:{}", addr.port()));
    }

    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id).with_max_peers(64));

    let ui_pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 2,
        max_sessions_per_worker: 64,
    })
    .map_err(|e| format!("failed to initialize UiHostPool: {e}"))?;

    let app_factory: UiHostAppFactory = Arc::new(make_studio_live_room_surface);
    let thin_factory = Arc::clone(&app_factory);
    let expected_tok = token.clone();
    let expected_thin = thin_token.clone();
    let ws_policy = Arc::new(LoopbackOriginWsPolicy {
        allowed_origins: ws_allowed_origins,
    });

    let wire_cfg = NveWireServerConfig::new(quic_bind, wss_bind, token.clone())
        .with_ws_upgrade_policy(ws_policy)
        .with_token_verifier(Arc::new(move |tok| {
            tok == expected_tok || tok == expected_thin
        }));
    let wire_server = Arc::new(
        NveWireServer::bind_async(wire_cfg)
            .await
            .map_err(|e| format!("failed to bind NveWireServer: {e}"))?,
    );
    let https_cert = wire_server.dev_certificate();
    let https_tls = TlsAcceptor::from(build_https_h2_tls_config(https_cert)?);

    let thin_tok_match = thin_token.clone();
    let sync_wire = Arc::new(
        SyncWireServer::attach(
            Arc::clone(&wire_server),
            registry.clone(),
            Some(ui_pool.clone()),
            SyncWireServerConfig::default()
                .with_presence_tick_interval(Duration::from_millis(25))
                .with_thin_client_selector(Arc::new(move |info| {
                    (info.bearer_token == thin_tok_match)
                        .then(|| (room_id, Arc::clone(&thin_factory)))
                })),
        )
        .map_err(|e| format!("failed to attach SyncWireServer: {e}"))?,
    );

    let mut rpc_builder = RpcRegistry::<StudioHttpState, (), CborCodec>::builder();
    rpc_builder.register_with_form::<UpdateStudioTitle, _, _>(
        |cx: Cx<StudioHttpState, ()>, req: UpdateTitleReq| async move {
            let state = cx.state.clone();
            let title = req.title;
            let res = state.sync_wire.mutate_room_doc(state.room_id, |doc| {
                let r1 = doc.set_lww(WORKSPACE_TITLE_KEY.state_key(), &title, now_ms())?;
                let r2 = doc.pn_increment(SYNC_EDITS_COUNTER_KEY.state_key(), 1)?;
                Ok(vec![r1, r2])
            });
            match res {
                Ok(_) => Ok(MutationOkRes { ok: true }),
                Err(_) => Err(StudioServerErr::RoomUnavailable),
            }
        },
    );
    rpc_builder.register_with_form::<AddStudioNote, _, _>(
        |cx: Cx<StudioHttpState, ()>, req: AddNoteReq| async move {
            let state = cx.state.clone();
            let note = req.note;
            let res = state.sync_wire.mutate_room_doc(state.room_id, |doc| {
                let (_, r1) = doc.rga_push(SHARED_NOTES_KEY.state_key(), &note)?;
                let r2 = doc.pn_increment(SYNC_EDITS_COUNTER_KEY.state_key(), 1)?;
                Ok(vec![r1, r2])
            });
            match res {
                Ok(_) => Ok(MutationOkRes { ok: true }),
                Err(_) => Err(StudioServerErr::RoomUnavailable),
            }
        },
    );

    let csrf = CsrfPolicy::try_allow_origins([https_origin.clone(), localhost_origin])
        .map_err(|e| format!("CsrfPolicy init failed: {e}"))?;
    let http_server = Server::new(
        StudioHttpState {
            sync_wire: Arc::clone(&sync_wire),
            room_id,
        },
        rpc_builder.build(),
        AnonymousAuth,
        csrf,
        ServerConfig::default()
            .with_form_route::<UpdateStudioTitle>(LIVE_UPDATE_TITLE_PATH, "/rooms/live")
            .with_form_route::<AddStudioNote>(LIVE_ADD_NOTE_PATH, "/rooms/live"),
    );

    let mut live_cfg = SyncLiveHttpConfig::new("/rooms/live", room_id).with_secure_cookies(true);
    live_cfg.dsd_config = HtmlDsdConfig::default()
        .with_title("Aether Studio · 0-JS Live Room")
        .with_max_live_updates(max_live_updates)
        .with_keepalive_interval(Duration::from_secs(15))
        .try_with_compaction_redirect("/rooms/live")
        .map_err(|e| format!("invalid compaction redirect: {e}"))?;

    let live_service = SyncLiveHttpService::new(
        http_server,
        registry,
        ui_pool,
        app_factory,
        Arc::new(make_studio_web_backend),
        live_cfg,
    );

    let composite = StudioCompositeService {
        live: live_service,
        web_dir: web_dir.map(Arc::new),
        room_name: Arc::new(room_name.clone()),
    };

    let quic_port = wire_server.quic_addr().port();
    let wss_port = wire_server.wss_addr().port();
    let wire_cert_hex = wire_server.cert_sha256_hex();
    let https_cert_der_hex: String = {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let bytes = https_cert.cert_der.as_ref();
        let mut s = String::with_capacity(bytes.len() * 2);
        for &b in bytes {
            s.push(HEX[(b >> 4) as usize] as char);
            s.push(HEX[(b & 0x0f) as usize] as char);
        }
        s
    };

    if let Some((http_listener, http_addr)) = http_static {
        let http_svc = composite.clone();
        println!("HTTP_ORIGIN=http://127.0.0.1:{}", http_addr.port());
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = http_listener.accept().await else {
                    continue;
                };
                let _ = stream.set_nodelay(true);
                let svc = http_svc.clone();
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let mut b = hyper::server::conn::http1::Builder::new();
                    b.timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(15));
                    let _ = b.serve_connection(io, svc).await;
                });
            }
        });
    }

    println!("HTTPS_ORIGIN={https_origin}");
    println!("HTTPS_CERT_DER_HEX={https_cert_der_hex}");
    println!("LIVE_DSD_URL={https_origin}/rooms/live");
    println!("WSS_URL=wss://127.0.0.1:{wss_port}/wire");
    println!("QUIC_PORT={quic_port}");
    println!("WT_URL=https://127.0.0.1:{quic_port}/wire");
    println!("WIRE_CERT_SHA256={wire_cert_hex}");
    println!("SYNC_TOKEN={token}");
    println!("THIN_TOKEN={thin_token}");
    println!("ROOM_NAME={room_name}");
    println!("READY=1");
    let _ = io::stdout().flush();

    loop {
        let Ok((stream, _peer)) = https_listener.accept().await else {
            continue;
        };
        let _ = stream.set_nodelay(true);
        let acceptor = https_tls.clone();
        let svc = composite.clone();
        tokio::spawn(async move {
            let tls_stream = match acceptor.accept(stream).await {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("[studio-sync-server] tls accept error: {err}");
                    return;
                }
            };
            let io = TokioIo::new(tls_stream);
            let mut builder = auto::Builder::new(TokioExecutor::new());
            builder
                .http1()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(15));
            builder
                .http2()
                .timer(TokioTimer::new())
                .adaptive_window(true)
                .max_concurrent_streams(256);
            if let Err(err) = builder.serve_connection(io, svc).await {
                let msg = err.to_string();
                if !msg.contains("unexpected EOF") && !msg.contains("connection closed") {
                    eprintln!("[studio-sync-server] https conn error: {msg}");
                }
            }
        });
    }
}

async fn run_native_peer_cli(args: &[String]) -> Result<(), String> {
    let mut host = "127.0.0.1".to_owned();
    let mut quic_port: Option<u16> = None;
    let mut cert_sha256: Option<[u8; 32]> = None;
    let mut token = String::new();
    let mut room_name = DEFAULT_STUDIO_ROOM_NAME.to_owned();
    let mut peer_id: u64 = 301;
    let mut peer_name = "NativeRust".to_owned();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--native-peer" => {}
            "--host" => {
                i += 1;
                host = args.get(i).ok_or("missing --host")?.clone();
            }
            "--quic-port" => {
                i += 1;
                let v = args.get(i).ok_or("missing --quic-port")?;
                quic_port = Some(v.parse().map_err(|e| format!("invalid --quic-port: {e}"))?);
            }
            "--cert-sha256" => {
                i += 1;
                let v = args.get(i).ok_or("missing --cert-sha256")?;
                cert_sha256 = Some(parse_hex32(v)?);
            }
            "--token" => {
                i += 1;
                token = args.get(i).ok_or("missing --token")?.clone();
            }
            "--room" => {
                i += 1;
                room_name = args.get(i).ok_or("missing --room")?.clone();
            }
            "--peer-id" => {
                i += 1;
                let v = args.get(i).ok_or("missing --peer-id")?;
                peer_id = v.parse().map_err(|e| format!("invalid --peer-id: {e}"))?;
            }
            "--peer-name" => {
                i += 1;
                peer_name = args.get(i).ok_or("missing --peer-name")?.clone();
            }
            other => return Err(format!("unknown --native-peer arg: {other}")),
        }
        i += 1;
    }

    native_peer::run_native_peer(native_peer::NativePeerArgs {
        host,
        quic_port: quic_port.ok_or("missing required --quic-port")?,
        cert_sha256: cert_sha256.ok_or("missing required --cert-sha256")?,
        token,
        room_name,
        peer_id,
        peer_name,
    })
    .await
}
