use super::*;

// ============================================================================
// 1. Ported Stage-2 HTML DSD Projection Tests
// ============================================================================

#[test]
fn html_dsd_http1_degrades_to_closed_prg_shell_and_303() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let child_id;
    {
        let mut tx = store.tx();
        let slot = tx.create();
        tx.edit::<StreamBoundary>(slot)
            .stream_slot("counter")
            .slot_role(Some(StreamSlotRole::Output));
        child_id = tx.create();
        tx.edit::<TextContent>(child_id).text("Count: 0");
        tx.set_children(slot, &[child_id]);
        tx.set_children(NodeId::ROOT, &[slot]);
        tx.commit_into(&mut changes);
    }

    let cfg = HtmlDsdConfig::negotiated(false, true)
        .with_title("HTTP/1.1 Degrade")
        .try_with_compaction_redirect("/board")
        .expect("valid same-origin redirect");
    assert_eq!(cfg.mode, StreamingMode::AsyncSsrWithPrgFallback);

    let mut proj = HtmlDsdProjection::new(WebBackend::new(), cfg);
    let init = proj
        .emit_initial(&store)
        .expect("emit_initial")
        .expect("initial output");
    let html = std::str::from_utf8(init.as_bytes()).expect("utf8");

    assert!(html.contains("data-nv-stream-host=\"prg-fallback\""));
    assert!(!html.contains("name=\"nv-sink\""));
    assert!(!html.contains("data-nv-live-slots"));
    assert!(html.ends_with(NV_STREAM_END_TRAILER));
    assert!(!html.contains("<script"));
    assert!(!proj.is_live_active());
    assert!(proj.is_closed());
    assert_eq!(proj.form_target_attr(), None);
    assert_eq!(
        proj.form_action_response(),
        FormActionResponse::SeeOther303 {
            location: "/board".to_owned()
        }
    );

    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(child_id).text("Count: 1");
        tx.commit_into(&mut changes);
    }
    assert!(
        proj.emit_commit(&store, &changes)
            .expect("closed commit")
            .is_none()
    );
}

#[test]
fn html_dsd_csp_style_nonce_input_immutability_and_compaction_cap() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let out_child;
    let in_child;
    {
        let mut tx = store.tx();
        let out_slot = tx.create();
        tx.edit::<StreamBoundary>(out_slot)
            .stream_slot("status")
            .slot_role(Some(StreamSlotRole::Output));
        out_child = tx.create();
        tx.edit::<TextContent>(out_child).text("Initial Status");
        tx.set_children(out_slot, &[out_child]);

        let in_slot = tx.create();
        tx.edit::<StreamBoundary>(in_slot)
            .stream_slot("composer")
            .slot_role(Some(StreamSlotRole::Input));
        in_child = tx.create();
        tx.edit::<TextContent>(in_child).text("User Draft");
        tx.set_children(in_slot, &[in_child]);

        tx.set_children(NodeId::ROOT, &[out_slot, in_slot]);
        tx.commit_into(&mut changes);
    }

    let live_flag = Arc::new(AtomicBool::new(false));
    let cfg = HtmlDsdConfig::negotiated(true, true)
        .with_title("CSP Nonce Live")
        .with_style_nonce("nonce-abc123")
        .with_max_live_updates(2)
        .try_with_compaction_redirect("/board/reload")
        .expect("valid redirect");
    let mut proj =
        HtmlDsdProjection::with_live_flag(WebBackend::new(), cfg, Arc::clone(&live_flag));

    let init = proj
        .emit_initial(&store)
        .expect("emit_initial")
        .expect("initial");
    let shell = std::str::from_utf8(init.as_bytes()).expect("utf8");
    assert!(shell.contains("<style data-nv-base nonce=\"nonce-abc123\">"));
    assert!(shell.contains("<style data-nv-live-slots nonce=\"nonce-abc123\">"));
    assert!(shell.contains("name=\"nv-sink\""));
    assert!(!shell.contains("<script"));
    assert!(live_flag.load(Ordering::Acquire));
    assert_eq!(
        proj.form_action_response(),
        FormActionResponse::NoContent204
    );

    // Mutate ONLY the Input slot -> MUST emit None and keep live_update_count == 0.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(in_child).text("User Typed More");
        tx.commit_into(&mut changes);
    }
    assert!(
        proj.emit_commit(&store, &changes)
            .expect("input commit")
            .is_none()
    );
    assert_eq!(proj.live_update_count(), 0);
    assert!(live_flag.load(Ordering::Acquire));

    // Update 1 on Output slot -> emits Commit chunk, still active.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(out_child).text("Status 1");
        tx.commit_into(&mut changes);
    }
    let chunk1 = proj
        .emit_commit(&store, &changes)
        .expect("output commit 1")
        .expect("chunk1");
    let c1_html = std::str::from_utf8(chunk1.as_bytes()).expect("utf8");
    assert!(c1_html.contains("slot=\"nv-slot-status\""));
    assert!(c1_html.contains("Status 1"));
    assert!(!c1_html.contains("composer"));
    assert!(!proj.needs_compaction());
    assert!(live_flag.load(Ordering::Acquire));
    assert_eq!(proj.live_update_count(), 1);

    // Update 2 hits max_live_updates == 2 -> emits Final with trailer and flips live_active -> false!
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(out_child).text("Status 2");
        tx.commit_into(&mut changes);
    }
    let chunk2 = proj
        .emit_commit(&store, &changes)
        .expect("output commit 2")
        .expect("chunk2");
    assert!(matches!(
        chunk2,
        nativeview_sync_server::ProjectionOutput::Final(_)
    ));
    let c2_html = std::str::from_utf8(chunk2.as_bytes()).expect("utf8");
    assert!(c2_html.contains("Status 2"));
    assert!(c2_html.ends_with(NV_STREAM_END_TRAILER));
    assert!(proj.needs_compaction());
    assert!(proj.is_closed());
    assert!(!live_flag.load(Ordering::Acquire));
    assert_eq!(
        proj.form_action_response(),
        FormActionResponse::SeeOther303 {
            location: "/board/reload".to_owned()
        }
    );
}

// ============================================================================
// 2. WebSocket CSWSH + AuthResolver Upgrade Policy Tests
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
struct CookieUser {
    name: String,
}

#[derive(Clone)]
struct CookieAuth;

impl AuthResolver<(), CookieUser> for CookieAuth {
    fn try_resolve_sync(
        &self,
        _state: &(),
        headers: &HeaderMap,
    ) -> Option<Result<CookieUser, AuthError>> {
        match extract_cookie_value(headers, "nv_sid") {
            Some("valid-session") => Some(Ok(CookieUser {
                name: "alice".to_owned(),
            })),
            _ => Some(Err(AuthError::unauthenticated(
                "missing or invalid session cookie",
            ))),
        }
    }

    fn resolve<'a>(
        &'a self,
        state: &'a (),
        headers: &'a HeaderMap,
    ) -> Pin<Box<dyn core::future::Future<Output = Result<CookieUser, AuthError>> + Send + 'a>>
    {
        let res = self
            .try_resolve_sync(state, headers)
            .unwrap_or_else(|| Err(AuthError::unauthenticated("no auth")));
        Box::pin(async move { res })
    }
}

async fn raw_ws_upgrade_status(addr: SocketAddr, extra_headers: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("tcp connect");
    let req = format!(
        "GET /wire HTTP/1.1\r\n\
         Host: localhost\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\
         {extra_headers}\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .await
        .expect("write upgrade");
    let mut buf = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .expect("read status")
        .expect("read ok");
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_upgrade_policy_rejects_cross_origin_cswsh_before_101_and_allows_same_origin() {
    let csrf = CsrfPolicy::allow_origins(["http://localhost", "http://127.0.0.1"]);
    let policy = SyncWsUpgradePolicy::new((), CookieAuth, csrf).into_arc();

    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("addr"),
        "127.0.0.1:0".parse().expect("addr"),
        "wire-hello-token",
    )
    .with_ws_upgrade_policy(policy);
    cfg.allow_plain_loopback_ws = true;

    let server = NvWireServer::bind_async(cfg)
        .await
        .expect("bind wire server");
    let mut events_rx = server.take_server_events().expect("take server events");
    let ws_addr = server.wss_addr();

    // 1. Cross-origin Origin header with valid cookie -> 403 Forbidden BEFORE 101!
    let evil_resp = raw_ws_upgrade_status(
        ws_addr,
        "Origin: https://evil.example\r\nSec-Fetch-Site: cross-site\r\nCookie: nv_sid=valid-session\r\n",
    )
    .await;
    assert!(
        evil_resp.starts_with("HTTP/1.1 403"),
        "expected HTTP 403 on cross-origin CSWSH attempt, got: {evil_resp}"
    );

    // 2. Same-origin Origin but Sec-Fetch-Site: cross-site -> 403 Forbidden BEFORE 101!
    let cross_site_resp = raw_ws_upgrade_status(
        ws_addr,
        "Origin: http://localhost\r\nSec-Fetch-Site: cross-site\r\nCookie: nv_sid=valid-session\r\n",
    )
    .await;
    assert!(
        cross_site_resp.starts_with("HTTP/1.1 403"),
        "expected HTTP 403 on cross-site Fetch-Metadata, got: {cross_site_resp}"
    );

    // 3. Same-origin Origin + invalid cookie -> 401 Unauthorized BEFORE 101!
    let unauth_resp = raw_ws_upgrade_status(
        ws_addr,
        "Origin: http://localhost\r\nSec-Fetch-Site: same-origin\r\nCookie: nv_sid=wrong\r\n",
    )
    .await;
    assert!(
        unauth_resp.starts_with("HTTP/1.1 401"),
        "expected HTTP 401 on invalid cookie, got: {unauth_resp}"
    );
    assert_eq!(server.peer_count(), 0);

    // 4. Same-origin + valid session cookie -> 101 + HelloAck + CookieUser principal attached!
    let uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(ws_addr.port()),
        token: "wire-hello-token".to_owned(),
        cert_sha256: None,
        transport: NvWireTransportKind::Ws,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let client_cfg = NvWireClientConfig::new("wire-hello-token", "ws-cookie-peer")
        .with_ws_header("Origin", "http://localhost")
        .with_ws_header("Sec-Fetch-Site", "same-origin")
        .with_ws_header("Cookie", "nv_sid=valid-session");
    let client = NvWireClient::connect_uri_async(&uri, &client_cfg)
        .await
        .expect("same-origin cookie WS client must connect");

    let ev = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("event timeout")
        .expect("event present");
    match ev {
        NvWireServerEvent::PeerConnected {
            session_id,
            transport,
            bearer_token,
            client_capabilities,
            upgrade_context,
        } => {
            let info = PeerConnectInfo {
                session_id,
                transport,
                bearer_token,
                client_capabilities,
                upgrade_context,
            };
            let user = info.user::<CookieUser>().expect("cookie user attached");
            assert_eq!(user.name, "alice");
            assert!(info.user::<String>().is_none());
        }
        other => panic!("expected PeerConnected, got {other:?}"),
    }

    drop(client);
    server.shutdown();
}
