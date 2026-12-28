//! Live loopback integration tests for Slice 4:
//! - Zero-RTT WebSocket HTTP Upgrade authentication (`Cookie` + `Sec-WebSocket-Protocol: nv.v2, nv.auth.<ticket>`)
//! - Ensuring `101 Switching Protocols` echoes ONLY `nv.v2` (never `nv.auth.<ticket>`)
//! - Fail-closed `401 Unauthorized` before upgrade on invalid/duplicate credentials
//! - `NvWireHello` handshake pipelining (`[Hello, AppFrame]` succeeds in 1 flight; `[BadHello, AppFrame]` fails closed)

use super::*;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use nativeview_wire::{
    encode_ws_auth_subprotocols, ws_http, NvWireHello, NvWireHelloAck, NvWireRejectReason,
    NvWireServerEvent, WsUpgradeDecision, WsUpgradePolicy, NV_WS_SUBPROTOCOL,
};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{COOKIE, ORIGIN, SEC_WEBSOCKET_PROTOCOL};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

#[tokio::test]
async fn ws_upgrade_cookie_auth_accepts_valid_and_rejects_invalid_with_401() {
    let token = generate_bearer_token();
    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token.clone(),
    )
    .with_auth_cookie_name("nv_session");
    cfg.allow_plain_loopback_ws = true;
    let server = NvWireServer::bind_async(cfg).await.expect("bind server");
    let mut events = server.take_server_events().expect("server events");
    let ws_url = format!("ws://{}/nativeview-wire", server.wss_addr());

    // 1. Invalid cookie must be rejected with HTTP 401 BEFORE 101 Switching Protocols.
    let mut bad_req = ws_url.as_str().into_client_request().unwrap();
    bad_req
        .headers_mut()
        .insert(COOKIE, HeaderValue::from_static("nv_session=wrong_secret"));
    bad_req.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_static(NV_WS_SUBPROTOCOL),
    );
    match tokio_tungstenite::connect_async(bad_req).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected HTTP 401 rejection, got {other:?}"),
    }

    // 2. Valid cookie + empty Hello.bearer_token succeeds and propagates verified token.
    let mut ok_req = ws_url.as_str().into_client_request().unwrap();
    ok_req.headers_mut().insert(
        COOKIE,
        HeaderValue::from_str(&format!("theme=dark; nv_session={token}")).unwrap(),
    );
    ok_req.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_static(NV_WS_SUBPROTOCOL),
    );
    let (mut ws, resp) = tokio_tungstenite::connect_async(ok_req)
        .await
        .expect("cookie-authed WS upgrade must succeed");
    assert_eq!(
        resp.headers()
            .get(SEC_WEBSOCKET_PROTOCOL)
            .and_then(|v| v.to_str().ok()),
        Some(NV_WS_SUBPROTOCOL)
    );
    let hello = NvWireFrame::new(
        NvWireKind::Hello,
        1,
        NvWireHello::new("", "cookie-client").encode().unwrap(),
    )
    .encode()
    .unwrap();
    ws.send(Message::Binary(Bytes::from(hello))).await.unwrap();
    let ack_raw = match ws.next().await.unwrap().unwrap() {
        Message::Binary(b) => b,
        other => panic!("expected HelloAck binary frame, got {other:?}"),
    };
    let ack_frame = NvWireFrame::decode(&ack_raw, 64 * 1024).unwrap();
    assert_eq!(ack_frame.kind, NvWireKind::HelloAck);
    let ack = NvWireHelloAck::decode(&ack_frame.payload).unwrap();
    assert!(ack.session_id.0 > 0);

    let connected = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("PeerConnected timeout")
        .expect("PeerConnected event");
    match connected {
        NvWireServerEvent::PeerConnected {
            session_id,
            bearer_token,
            ..
        } => {
            assert_eq!(session_id, ack.session_id.0);
            assert_eq!(bearer_token, token);
        }
        other => panic!("expected PeerConnected, got {other:?}"),
    }
    let _ = ws.close(None).await;

    // 3. Valid cookie + mismatched non-empty Hello.bearer_token must fail closed with Reject(Unauthorized).
    let mut mismatch_req = ws_url.as_str().into_client_request().unwrap();
    mismatch_req.headers_mut().insert(
        COOKIE,
        HeaderValue::from_str(&format!("nv_session={token}")).unwrap(),
    );
    let (mut ws_bad, _) = tokio_tungstenite::connect_async(mismatch_req)
        .await
        .expect("upgrade with valid cookie succeeds");
    let bad_hello = NvWireFrame::new(
        NvWireKind::Hello,
        1,
        NvWireHello::new("different_token", "mismatch-client")
            .encode()
            .unwrap(),
    )
    .encode()
    .unwrap();
    ws_bad
        .send(Message::Binary(Bytes::from(bad_hello)))
        .await
        .unwrap();
    let rej_raw = match ws_bad.next().await.unwrap().unwrap() {
        Message::Binary(b) => b,
        other => panic!("expected Reject frame, got {other:?}"),
    };
    let rej_frame = NvWireFrame::decode(&rej_raw, 64 * 1024).unwrap();
    assert_eq!(rej_frame.kind, NvWireKind::Reject);
    let (reason, _) = NvWireRejectReason::decode(&rej_frame.payload).unwrap();
    assert_eq!(reason, NvWireRejectReason::Unauthorized);
}

#[tokio::test]
async fn ws_upgrade_subprotocol_ticket_auth_never_echoes_ticket_and_rejects_invalid_with_401() {
    let token = generate_bearer_token();
    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token.clone(),
    );
    cfg.allow_plain_loopback_ws = true;
    let server = NvWireServer::bind_async(cfg).await.expect("bind server");
    let mut events = server.take_server_events().expect("server events");
    let ws_url = format!("ws://{}/nativeview-wire", server.wss_addr());

    // 1. Invalid ticket -> HTTP 401 before upgrade.
    let [p0, p1_bad] = encode_ws_auth_subprotocols("wrong_ticket").unwrap();
    let mut bad_req = ws_url.as_str().into_client_request().unwrap();
    bad_req.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_str(&format!("{p0}, {p1_bad}")).unwrap(),
    );
    match tokio_tungstenite::connect_async(bad_req).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected HTTP 401 on invalid ticket, got {other:?}"),
    }

    // 2. Duplicate nv.auth.* tokens -> HTTP 401 before upgrade.
    let mut dup_req = ws_url.as_str().into_client_request().unwrap();
    dup_req.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_str(&format!("nv.v2, nv.auth.{token}, nv.auth.{token}")).unwrap(),
    );
    match tokio_tungstenite::connect_async(dup_req).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected HTTP 401 on duplicate nv.auth.*, got {other:?}"),
    }

    // 3. Valid ticket -> 101 echoes ONLY `nv.v2` (NEVER `nv.auth.<ticket>`), empty Hello accepted.
    let [p0, p1] = encode_ws_auth_subprotocols(&token).unwrap();
    let mut ok_req = ws_url.as_str().into_client_request().unwrap();
    ok_req.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_str(&format!("{p0}, {p1}")).unwrap(),
    );
    let (mut ws, resp) = tokio_tungstenite::connect_async(ok_req)
        .await
        .expect("ticket-authed WS upgrade must succeed");
    let echoed = resp
        .headers()
        .get(SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok());
    assert_eq!(echoed, Some(NV_WS_SUBPROTOCOL));
    assert!(
        !echoed.unwrap().contains(&token),
        "101 response must NEVER echo the auth ticket"
    );

    let hello = NvWireFrame::new(
        NvWireKind::Hello,
        1,
        NvWireHello::new("", "ticket-client").encode().unwrap(),
    )
    .encode()
    .unwrap();
    ws.send(Message::Binary(Bytes::from(hello))).await.unwrap();
    let ack_raw = match ws.next().await.unwrap().unwrap() {
        Message::Binary(b) => b,
        other => panic!("expected HelloAck, got {other:?}"),
    };
    let ack_frame = NvWireFrame::decode(&ack_raw, 64 * 1024).unwrap();
    assert_eq!(ack_frame.kind, NvWireKind::HelloAck);

    let connected = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap();
    match connected {
        NvWireServerEvent::PeerConnected { bearer_token, .. } => assert_eq!(bearer_token, token),
        other => panic!("expected PeerConnected, got {other:?}"),
    }
    let _ = ws.close(None).await;

    // 4. Native NvWireClient::connect_ws with `.with_ws_auth_ticket(token)` and empty bearer_token.
    let client_cfg = NvWireClientConfig::new("", "native-ticket-client")
        .with_ws_auth_ticket(token.clone());
    let client = NvWireClient::connect_ws(&ws_url, &client_cfg)
        .await
        .expect("NvWireClient ticket auth must succeed");
    assert!(client.session_id() > 0);
    client.close();
}

#[tokio::test]
async fn ws_pipelined_hello_and_app_frame_succeeds_and_bad_hello_fails_closed() {
    let token = generate_bearer_token();
    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token.clone(),
    );
    cfg.allow_plain_loopback_ws = true;
    let server = NvWireServer::bind_async(cfg).await.expect("bind server");
    let mut events = server.take_server_events().expect("server events");
    let ws_url = format!("ws://{}/nativeview-wire", server.wss_addr());

    // 1. Valid pipelined flight: [Hello(valid), CrdtDelta("pipelined-ok")] sent before reading HelloAck.
    let (mut ws_ok, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("WS connect");
    let hello_ok = NvWireFrame::new(
        NvWireKind::Hello,
        1,
        NvWireHello::new(&token, "pipe-ok").encode().unwrap(),
    )
    .encode()
    .unwrap();
    let app_ok = NvWireFrame::new(NvWireKind::CrdtDelta, 2, b"pipelined-ok".to_vec())
        .with_channel(NvWireChannel::StateSync)
        .encode()
        .unwrap();
    ws_ok
        .feed(Message::Binary(Bytes::from(hello_ok)))
        .await
        .unwrap();
    ws_ok
        .feed(Message::Binary(Bytes::from(app_ok)))
        .await
        .unwrap();
    ws_ok.flush().await.unwrap();

    let ack_raw = match ws_ok.next().await.unwrap().unwrap() {
        Message::Binary(b) => b,
        other => panic!("expected HelloAck, got {other:?}"),
    };
    let ack_frame = NvWireFrame::decode(&ack_raw, 64 * 1024).unwrap();
    assert_eq!(ack_frame.kind, NvWireKind::HelloAck);

    let ev1 = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(ev1, NvWireServerEvent::PeerConnected { .. }));
    let ev2 = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap();
    match ev2 {
        NvWireServerEvent::Frame { frame, .. } => {
            assert_eq!(frame.kind, NvWireKind::CrdtDelta);
            assert_eq!(frame.payload, b"pipelined-ok");
        }
        other => panic!("expected pipelined CrdtDelta frame, got {other:?}"),
    }
    let _ = ws_ok.close(None).await;
    // Drain PeerDisconnected.
    let _ = tokio::time::timeout(Duration::from_secs(2), events.recv()).await;

    // 2. Bad pipelined flight: [Hello(bad), CrdtDelta("must-not-dispatch")] must fail closed!
    let (mut ws_bad, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("WS connect");
    let hello_bad = NvWireFrame::new(
        NvWireKind::Hello,
        1,
        NvWireHello::new("invalid-secret", "pipe-bad")
            .encode()
            .unwrap(),
    )
    .encode()
    .unwrap();
    let app_bad = NvWireFrame::new(NvWireKind::CrdtDelta, 2, b"must-not-dispatch".to_vec())
        .with_channel(NvWireChannel::StateSync)
        .encode()
        .unwrap();
    ws_bad
        .feed(Message::Binary(Bytes::from(hello_bad)))
        .await
        .unwrap();
    ws_bad
        .feed(Message::Binary(Bytes::from(app_bad)))
        .await
        .unwrap();
    ws_bad.flush().await.unwrap();

    let rej_raw = match ws_bad.next().await.unwrap().unwrap() {
        Message::Binary(b) => b,
        other => panic!("expected Reject frame, got {other:?}"),
    };
    let rej_frame = NvWireFrame::decode(&rej_raw, 64 * 1024).unwrap();
    assert_eq!(rej_frame.kind, NvWireKind::Reject);
    let (reason, _) = NvWireRejectReason::decode(&rej_frame.payload).unwrap();
    assert_eq!(reason, NvWireRejectReason::Unauthorized);

    // Server must NOT emit PeerConnected or Frame for the rejected pipelined connection.
    assert!(
        tokio::time::timeout(Duration::from_millis(120), events.recv())
            .await
            .is_err(),
        "rejected pipelined app frame must NEVER be dispatched"
    );
}

#[tokio::test]
async fn ws_cookie_upgrade_enforces_default_cswsh_and_rejects_malformed_or_conflicting_creds() {
    let token = generate_bearer_token();
    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token.clone(),
    )
    .with_auth_cookie_name("nv_session");
    cfg.allow_plain_loopback_ws = true;
    let server = NvWireServer::bind_async(cfg).await.expect("bind server");
    let addr = server.wss_addr();
    let ws_url = format!("ws://{addr}/nativeview-wire");
    let cookie_val = HeaderValue::from_str(&format!("nv_session={token}")).unwrap();

    // 1. Cross-site Sec-Fetch-Site -> 403 Forbidden.
    for bad_sfs in ["cross-site", "same-site"] {
        let mut req = ws_url.as_str().into_client_request().unwrap();
        req.headers_mut().insert(COOKIE, cookie_val.clone());
        req.headers_mut()
            .insert("sec-fetch-site", HeaderValue::from_static(bad_sfs));
        match tokio_tungstenite::connect_async(req).await {
            Err(WsError::Http(resp)) => assert_eq!(
                resp.status().as_u16(),
                403,
                "Sec-Fetch-Site: {bad_sfs} must reject with 403"
            ),
            other => panic!("expected 403 for Sec-Fetch-Site={bad_sfs}, got {other:?}"),
        }
    }

    // 2. Duplicate Sec-Fetch-Site -> 403 Forbidden.
    let mut dup_sfs = ws_url.as_str().into_client_request().unwrap();
    dup_sfs.headers_mut().insert(COOKIE, cookie_val.clone());
    dup_sfs
        .headers_mut()
        .append("sec-fetch-site", HeaderValue::from_static("same-origin"));
    dup_sfs
        .headers_mut()
        .append("sec-fetch-site", HeaderValue::from_static("same-origin"));
    match tokio_tungstenite::connect_async(dup_sfs).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 403),
        other => panic!("expected 403 on duplicate Sec-Fetch-Site, got {other:?}"),
    }

    // 3. Mismatched Origin host or port -> 403 Forbidden.
    for bad_origin in [
        "http://evil.example",
        &format!("http://127.0.0.1:{}", addr.port().wrapping_add(1).max(1)),
    ] {
        let mut req = ws_url.as_str().into_client_request().unwrap();
        req.headers_mut().insert(COOKIE, cookie_val.clone());
        req.headers_mut()
            .insert(ORIGIN, HeaderValue::from_str(bad_origin).unwrap());
        match tokio_tungstenite::connect_async(req).await {
            Err(WsError::Http(resp)) => assert_eq!(
                resp.status().as_u16(),
                403,
                "Origin {bad_origin} must reject with 403"
            ),
            other => panic!("expected 403 for Origin={bad_origin}, got {other:?}"),
        }
    }

    // 4. Non-UTF-8 Cookie, duplicate configured cookie, and empty configured cookie -> 401.
    let mut bad_utf8 = ws_url.as_str().into_client_request().unwrap();
    bad_utf8
        .headers_mut()
        .insert(COOKIE, HeaderValue::from_bytes(b"nv_session=\xff\xfe").unwrap());
    match tokio_tungstenite::connect_async(bad_utf8).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected 401 on non-UTF-8 Cookie, got {other:?}"),
    }

    let mut dup_cookie = ws_url.as_str().into_client_request().unwrap();
    dup_cookie.headers_mut().insert(
        COOKIE,
        HeaderValue::from_str(&format!("nv_session={token}; nv_session={token}")).unwrap(),
    );
    match tokio_tungstenite::connect_async(dup_cookie).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected 401 on duplicate configured cookie, got {other:?}"),
    }

    let mut empty_cookie = ws_url.as_str().into_client_request().unwrap();
    empty_cookie
        .headers_mut()
        .insert(COOKIE, HeaderValue::from_static("nv_session="));
    match tokio_tungstenite::connect_async(empty_cookie).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected 401 on empty configured cookie, got {other:?}"),
    }

    // 5. Conflicting Cookie + nv.auth.<other> subprotocol ticket -> 401.
    let [p0, p1_other] = encode_ws_auth_subprotocols("different_ticket_999").unwrap();
    let mut conflict = ws_url.as_str().into_client_request().unwrap();
    conflict.headers_mut().insert(COOKIE, cookie_val.clone());
    conflict.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_str(&format!("{p0}, {p1_other}")).unwrap(),
    );
    match tokio_tungstenite::connect_async(conflict).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected 401 on conflicting cookie + ticket, got {other:?}"),
    }

    // 6. Same-origin Sec-Fetch-Site + matching Origin + matching cookie & ticket -> 101 OK.
    let [p0, p1_same] = encode_ws_auth_subprotocols(&token).unwrap();
    let mut ok_req = ws_url.as_str().into_client_request().unwrap();
    ok_req.headers_mut().insert(COOKIE, cookie_val);
    ok_req
        .headers_mut()
        .insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
    ok_req.headers_mut().insert(
        ORIGIN,
        HeaderValue::from_str(&format!("http://{addr}")).unwrap(),
    );
    ok_req.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_str(&format!("{p0}, {p1_same}")).unwrap(),
    );
    let (mut ws, resp) = tokio_tungstenite::connect_async(ok_req)
        .await
        .expect("same-origin cookie + matching ticket must succeed");
    assert_eq!(
        resp.headers()
            .get(SEC_WEBSOCKET_PROTOCOL)
            .and_then(|v| v.to_str().ok()),
        Some(NV_WS_SUBPROTOCOL)
    );
    let _ = ws.close(None).await;
}

#[tokio::test]
async fn ws_custom_upgrade_policy_still_rejects_non_utf8_cookie_with_401() {
    struct AllowAllPolicy;
    impl WsUpgradePolicy for AllowAllPolicy {
        fn check_upgrade(&self, _uri: &str, _headers: &ws_http::HeaderMap) -> WsUpgradeDecision {
            WsUpgradeDecision::Accept(None)
        }
    }

    let token = generate_bearer_token();
    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        token,
    )
    .with_auth_cookie_name("nv_session")
    .with_ws_upgrade_policy(std::sync::Arc::new(AllowAllPolicy));
    cfg.allow_plain_loopback_ws = true;
    let server = NvWireServer::bind_async(cfg).await.expect("bind server");
    let ws_url = format!("ws://{}/nativeview-wire", server.wss_addr());

    let mut req = ws_url.as_str().into_client_request().unwrap();
    req.headers_mut()
        .insert(COOKIE, HeaderValue::from_bytes(b"nv_session=\x80bad").unwrap());
    match tokio_tungstenite::connect_async(req).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status().as_u16(), 401),
        other => panic!("expected 401 on non-UTF-8 Cookie even with custom policy, got {other:?}"),
    }
}
