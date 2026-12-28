#![cfg(all(feature = "server", not(target_arch = "wasm32")))]
use nativeview_http_hyper::{serve_rpc_with_shutdown, websocket_upgrade};
use nativeview_server::{AnonymousAuth, CsrfPolicy, HttpRouter, RpcRegistry, Server, ServerConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn same_listener_dispatches_websocket_upgrades_and_ordinary_downloads() {
    let router = HttpRouter::default()
        .route(http::Method::GET, "/ws", |request| async {
            websocket_upgrade(request, |mut socket| async move {
                socket.write_all(b"\x81\x02ok").await.unwrap();
            })
            .unwrap()
        })
        .route(http::Method::GET, "/llms.txt", |_| async {
            http::Response::new(bytes::Bytes::from_static(b"hello"))
        });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://app.example"]),
        ServerConfig::default().with_http_router(router),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(serve_rpc_with_shutdown(listener, server, async {
        let _ = rx.await;
    }));
    for (path, extra, status, end) in [
        (
            "/ws",
            "Connection: keep-alive\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nOrigin: https://app.example\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
            "101",
            b"\x81\x02ok".as_slice(),
        ),
        ("/llms.txt", "Connection: close", "200", b"hello".as_slice()),
    ] {
        let mut client = tokio::net::TcpStream::connect(addr).await.unwrap();
        client
            .write_all(
                format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{extra}\r\n\r\n").as_bytes(),
            )
            .await
            .unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert!(response.starts_with(format!("HTTP/1.1 {status}").as_bytes()));
        assert!(response.ends_with(end));
    }
    tx.send(()).unwrap();
    task.await.unwrap().unwrap();
}

#[test]
fn websocket_handshake_rejects_bad_keys_repetition_and_missing_upgrade_capability() {
    use http::{Request, StatusCode};
    for (key, duplicate, expected) in [
        ("short", false, StatusCode::BAD_REQUEST),
        ("!!!!!!!!!!!!!!!!!!!!!!!!", false, StatusCode::BAD_REQUEST),
        ("dGhlIHNhbXBsZSBub25jZQ==", true, StatusCode::BAD_REQUEST),
        (
            "dGhlIHNhbXBsZSBub25jZQ==",
            false,
            StatusCode::NOT_IMPLEMENTED,
        ),
    ] {
        let mut request = Request::get("/ws")
            .header("connection", "upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", key)
            .body(bytes::Bytes::new())
            .unwrap();
        if duplicate {
            request
                .headers_mut()
                .append("sec-websocket-key", key.parse().unwrap());
        }
        assert_eq!(
            websocket_upgrade(request, |_| async { panic!("invalid handshake") }).unwrap_err(),
            expected
        );
    }
}

#[tokio::test]
async fn routed_body_polling_propagates_backpressure_and_cancellation() {
    use http_body_util::BodyExt as _;
    use nativeview_http_hyper::HttpBody;
    use nativeview_server::ResponseBody;
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let stream = ResponseBody::from(HttpBody::stream(rx));
    let mut body = HttpBody::from(stream);
    tx.try_send(bytes::Bytes::from_static(b"first")).unwrap();
    assert!(tx.try_send(bytes::Bytes::from_static(b"blocked")).is_err());
    let chunk = body.frame().await.unwrap().unwrap().into_data().unwrap();
    assert_eq!(chunk, b"first".as_slice());
    tx.try_send(bytes::Bytes::from_static(b"second")).unwrap();
    drop(body);
    assert!(tx.is_closed());
}
