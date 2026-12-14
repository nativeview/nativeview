//! Live loopback tests for Slice 4: zero-RTT WS upgrade ticket auth + pipelined `[Hello, RpcCall]`
//! succeeding in 1 flight and `[BadHello, RpcCall]` failing closed without dispatching RPC.

use super::*;
use bytes::Bytes;
use nativeview_rpc::Procedure;
use nativeview_wire::{
    encode_ws_auth_subprotocols, NvWireHello, NvWireRejectReason, NV_WS_SUBPROTOCOL,
};
use tokio_tungstenite::tungstenite;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn ws_pipelined_hello_and_rpc_call_succeeds_and_bad_hello_fails_closed() {
    let state = AppState::default();
    let rpc_server = build_demo_server(state.clone(), ServerConfig::default());
    let mut wire_cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        "",
    )
    .with_token_verifier(Arc::new(|tok: &str| tok.starts_with("tok_")));
    wire_cfg.allow_plain_loopback_ws = true;
    let wire_server = NvWireServer::bind_async(wire_cfg).await.expect("bind wire");
    let _rpc_handle = WireRpcServer::attach(
        &wire_server,
        rpc_server,
        WireRpcServerConfig::default(),
    )
    .expect("attach wire rpc server");

    let ws_url = format!("ws://{}/nativeview-wire", wire_server.wss_addr());

    // 1. Upgrade with valid opaque ticket + pipeline [Hello(""), RpcCall(WhoAmI)] in one flight.
    let ws_url_ok = ws_url.clone();
    let who = tokio::task::spawn_blocking(move || {
        let [p0, p1] = encode_ws_auth_subprotocols("tok_alice").unwrap();
        let mut req = ws_url_ok.as_str().into_client_request().unwrap();
        req.headers_mut().insert(
            SEC_WEBSOCKET_PROTOCOL,
            HeaderValue::from_str(&format!("{p0}, {p1}")).unwrap(),
        );
        let (mut ws, resp) = tungstenite::connect(req).expect("ticket WS upgrade must succeed");
        assert_eq!(
            resp.headers()
                .get(SEC_WEBSOCKET_PROTOCOL)
                .and_then(|v| v.to_str().ok()),
            Some(NV_WS_SUBPROTOCOL)
        );

        let hello = NvWireFrame::new(
            NvWireKind::Hello,
            1,
            NvWireHello::new("", "rpc-pipe-ok").encode().unwrap(),
        )
        .encode()
        .unwrap();
        let mut call_payload = Vec::new();
        let empty_cbor = minicbor::to_vec(()).unwrap();
        encode_rpc_call_into(1, WhoAmI::ID, &[], &empty_cbor, &mut call_payload).unwrap();
        let rpc_frame = NvWireFrame::new(NvWireKind::Rpc, 2, call_payload)
            .with_channel(NvWireChannel::Rpc)
            .encode()
            .unwrap();

        ws.write(Message::Binary(Bytes::from(hello))).unwrap();
        ws.write(Message::Binary(Bytes::from(rpc_frame))).unwrap();
        ws.flush().unwrap();

        let ack_raw = match ws.read().unwrap() {
            Message::Binary(b) => b,
            other => panic!("expected HelloAck, got {other:?}"),
        };
        let ack_frame = NvWireFrame::decode(&ack_raw, 64 * 1024).unwrap();
        assert_eq!(ack_frame.kind, NvWireKind::HelloAck);

        let reply_raw = match ws.read().unwrap() {
            Message::Binary(b) => b,
            other => panic!("expected Rpc reply, got {other:?}"),
        };
        let reply_frame = NvWireFrame::decode(&reply_raw, 64 * 1024).unwrap();
        assert_eq!(reply_frame.kind, NvWireKind::Rpc);
        let who: String = match RpcMessageView::decode(&reply_frame.payload, 64 * 1024).unwrap() {
            RpcMessageView::Reply(reply) => {
                assert_eq!(reply.call_id, 1);
                assert_eq!(reply.kind, ReplyKind::Ok);
                minicbor::decode(reply.body).unwrap()
            }
            other => panic!("expected Rpc Reply, got {other:?}"),
        };
        let _ = ws.close(None);
        who
    })
    .await
    .unwrap();
    assert_eq!(who, "tok_alice");

    // 2. Bad Hello + pipelined CreateIssue must fail closed and NEVER mutate state.
    let ws_url_bad = ws_url.clone();
    tokio::task::spawn_blocking(move || {
        let (mut ws_bad, _) = tungstenite::connect(ws_url_bad).expect("WS connect");
        let bad_hello = NvWireFrame::new(
            NvWireKind::Hello,
            1,
            NvWireHello::new("bad_token", "rpc-pipe-bad")
                .encode()
                .unwrap(),
        )
        .encode()
        .unwrap();
        let mut create_payload = Vec::new();
        let create_cbor = minicbor::to_vec(&CreateIssueReq {
            title: "Must Not Be Created".to_owned(),
        })
        .unwrap();
        encode_rpc_call_into(7, CreateIssue::ID, &[], &create_cbor, &mut create_payload).unwrap();
        let create_frame = NvWireFrame::new(NvWireKind::Rpc, 2, create_payload)
            .with_channel(NvWireChannel::Rpc)
            .encode()
            .unwrap();

        ws_bad
            .write(Message::Binary(Bytes::from(bad_hello)))
            .unwrap();
        ws_bad
            .write(Message::Binary(Bytes::from(create_frame)))
            .unwrap();
        ws_bad.flush().unwrap();

        let rej_raw = match ws_bad.read().unwrap() {
            Message::Binary(b) => b,
            other => panic!("expected Reject frame, got {other:?}"),
        };
        let rej_frame = NvWireFrame::decode(&rej_raw, 64 * 1024).unwrap();
        assert_eq!(rej_frame.kind, NvWireKind::Reject);
        let (reason, _) = NvWireRejectReason::decode(&rej_frame.payload).unwrap();
        assert_eq!(reason, NvWireRejectReason::Unauthorized);
    })
    .await
    .unwrap();

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        state.issues.lock().unwrap().is_empty(),
        "pipelined CreateIssue behind bad Hello must NEVER execute"
    );
}
