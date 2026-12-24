//! Real 3-tier Aether Studio multiplayer sync server serving **one shared `Room`** across:
//! 1. **Tier 1 (Browser WASM CRDT peers)**: `nativeview-sync-web` over WSS / WebTransport + static Studio assets.
//! 2. **Tier 2 (Native CRDT & Thin `NV02` peers)**: `WireSyncTransport` / `ReconnectingWireClient` over QUIC/WSS.
//! 3. **Tier 3 (0-JS HTML DSD browser peers)**: `SyncLiveHttpService` (`HtmlDsdProjection`) over real
//!    TLS 1.3 + HTTP/2 (`h2`) with `<LiveSlot>`, `<Form method="post" target="nv-sink">` (`204 No Content`),
//!    strict `CsrfPolicy` (`Origin` / `Sec-Fetch-Site`), and `PresenceSubscription::MetaOnly`.
//!
//! Also includes a `--native-peer` mode connecting a real Native Rust `WireSyncTransport` peer over
//! QUIC into the running server so E2E suites drive all 3 tiers simultaneously.

mod http_service;
mod native_peer;
mod static_files;

use std::io::{self, Write as _};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use nativeview_sync::{RoomConfig, RoomId};
use nativeview_sync_server::{
    RoomRegistry, SyncWireServer, SyncWireServerConfig, UiHostPool, UiHostPoolConfig,
    UiHostAppFactory,
};
use nativeview_wire::{NvWireServer, NvWireServerConfig, generate_bearer_token};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use nativeview_studio_workspace_app::{
    DEFAULT_STUDIO_ROOM_NAME, STUDIO_ROOM_ID, demo_login_person, make_studio_live_room_surface, parse_sha256_hex,
};

use http_service::{LoopbackOriginWsPolicy, build_composite_service, build_https_h2_tls_config};

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        if let Ok(mut term) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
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
    let mut web_dir: Option<PathBuf> = std::env::var_os("NV_STUDIO_WEB_DIR").map(PathBuf::from);
    let mut token = std::env::var("NV_STUDIO_SYNC_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(generate_bearer_token);
    let mut thin_token: Option<String> = None;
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
                if v.trim().is_empty() {
                    return Err("--token must not be empty".to_owned());
                }
                token = v.clone();
            }
            "--thin-token" => {
                i += 1;
                let v = args.get(i).ok_or("missing value for --thin-token")?;
                if v.trim().is_empty() {
                    return Err("--thin-token must not be empty".to_owned());
                }
                thin_token = Some(v.clone());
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

    let thin_token = thin_token.unwrap_or_else(|| format!("{token}-thin"));
    let web_dir = match web_dir {
        Some(dir) => Some(Arc::new(
            std::fs::canonicalize(&dir)
                .map_err(|e| format!("failed to canonicalize --web-dir {}: {e}", dir.display()))?,
        )),
        None => None,
    };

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

    let wire_cfg = NvWireServerConfig::new(quic_bind, wss_bind, token.clone())
        .with_ws_upgrade_policy(ws_policy)
        .with_token_verifier(Arc::new(move |tok| {
            tok == expected_thin || demo_login_person(&expected_tok, tok).is_some()
        }));
    let wire_server = Arc::new(
        NvWireServer::bind_async(wire_cfg)
            .await
            .map_err(|e| format!("failed to bind NvWireServer: {e}"))?,
    );
    let https_cert = wire_server.dev_certificate();
    let https_tls = TlsAcceptor::from(build_https_h2_tls_config(https_cert)?);

    let thin_tok_match = thin_token.clone();
    let login_secret = token.clone();
    let sync_wire = Arc::new(
        SyncWireServer::attach(
            Arc::clone(&wire_server),
            registry.clone(),
            Some(ui_pool.clone()),
            SyncWireServerConfig::default()
                .with_presence_tick_interval(Duration::from_millis(25))
                .with_person_resolver(Arc::new(move |info| {
                    demo_login_person(&login_secret, &info.bearer_token)
                }))
                .with_thin_client_selector(Arc::new(move |info| {
                    (info.bearer_token == thin_tok_match)
                        .then(|| (room_id, Arc::clone(&thin_factory)))
                })),
        )
        .map_err(|e| format!("failed to attach SyncWireServer: {e}"))?,
    );

    let room_name_arc = Arc::new(room_name.clone());
    let static_store = web_dir
        .clone()
        .map(|dir| Arc::new(static_files::StaticFileStore::new(dir)));
    let composite = build_composite_service(
        Arc::clone(&sync_wire),
        registry,
        ui_pool,
        app_factory,
        room_id,
        Arc::clone(&room_name_arc),
        static_store.clone(),
        [https_origin.clone(), localhost_origin],
        max_live_updates,
    )?;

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

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    });

    if let Some((http_listener, http_addr)) = http_static
        && let Some(static_store) = static_store.clone()
    {
        let http_svc = static_files::StudioStaticService {
            static_store,
            room_name: Arc::clone(&room_name_arc),
        };
        let mut http_shutdown = shutdown_rx.clone();
        println!("HTTP_ORIGIN=http://127.0.0.1:{}", http_addr.port());
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = http_shutdown.changed() => break,
                    accepted = http_listener.accept() => {
                        let (stream, _) = match accepted {
                            Ok(pair) => pair,
                            Err(err) => {
                                eprintln!("[studio-sync-server] http accept error: {err}");
                                tokio::time::sleep(Duration::from_millis(25)).await;
                                continue;
                            }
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
                }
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
        tokio::select! {
            _ = shutdown_rx.changed() => break,
            accepted = https_listener.accept() => {
                let (stream, _peer) = match accepted {
                    Ok(pair) => pair,
                    Err(err) => {
                        eprintln!("[studio-sync-server] https accept error: {err}");
                        tokio::time::sleep(Duration::from_millis(25)).await;
                        continue;
                    }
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
    }

    drop(composite);
    drop(sync_wire);
    wire_server.shutdown();
    Ok(())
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
                cert_sha256 = Some(
                    parse_sha256_hex(v)
                        .ok_or_else(|| format!("invalid 64-char hex --cert-sha256: {v}"))?,
                );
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
