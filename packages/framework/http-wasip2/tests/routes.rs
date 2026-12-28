#![cfg(not(target_arch = "wasm32"))]
use bytes::Bytes;
use http::Method;
use nativeview_http_wasip2::{
    WasiHttpConfig, WasiMethod, handle_exchange, testing::MockWasiExchange,
};
use nativeview_server::{CsrfPolicy, RpcRegistry, Server, ServerConfig};

#[test]
fn extension_method_streams_ndjson() {
    use nativeview_server::{AnonymousAuth, HttpRouter, ResponseBody};
    let method = Method::from_bytes(b"PROPFIND").unwrap();
    let router = HttpRouter::default().route(method, "/calendar", |_| async {
        let mut chunks = [Bytes::from_static(b"1\n"), Bytes::from_static(b"2\n")].into_iter();
        ResponseBody::ndjson(move |_| std::task::Poll::Ready(chunks.next()))
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_http_router(router),
    );
    let (ex, h) = MockWasiExchange::new(WasiMethod::Other("PROPFIND".into()), Some("/calendar"));
    handle_exchange(&server, ex, WasiHttpConfig::default()).unwrap();
    let rep = h.report();
    assert!(rep.invariant_violations().is_empty());
    assert_eq!(rep.status, Some(200));
    assert_eq!(rep.body, b"1\n2\n");
}

#[test]
fn upgrade_header_alone_cannot_skip_a_webhook_body() {
    use nativeview_server::{AnonymousAuth, HttpRouter};
    let router = HttpRouter::default().route(Method::POST, "/hook", |request| async move {
        http::Response::new(request.into_body())
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_http_router(router),
    );
    for protocol in ["websocket", "h2c"] {
        let (exchange, handle) =
            MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/hook"));
        let exchange = exchange
            .with_header("upgrade", protocol)
            .with_body(b"signature input".to_vec());
        handle_exchange(&server, exchange, WasiHttpConfig::default()).unwrap();
        let report = handle.report();
        assert_eq!(report.status, Some(200));
        assert_eq!(report.body, b"signature input");
        assert!(report.invariant_violations().is_empty());
    }
}

#[test]
fn upgrade_requires_a_switching_response_and_preserves_every_hook() {
    use http::{Response, StatusCode};
    use nativeview_server::{AnonymousAuth, HttpRouter, RequestEvent};
    use std::sync::{Arc, Mutex};
    let events = Arc::new(Mutex::new(Vec::new()));
    let lifecycle = events.clone();
    let errors = events.clone();
    let router = HttpRouter::default()
        .before(|head| {
            Box::pin(async move {
                head.extensions.insert(17u32);
                None
            })
        })
        .after(|resp| {
            let status = resp.status().as_u16();
            resp.headers_mut().insert("x-final-status", status.into());
        })
        .route(Method::GET, "/download", |request| async move {
            assert_eq!(request.extensions().get::<u32>(), Some(&17));
            Response::new(Bytes::from_static(b"content"))
        })
        .route(Method::GET, "/ws", |request| async move {
            assert_eq!(request.extensions().get::<u32>(), Some(&17));
            assert_eq!(request.headers()["upgrade"], "websocket");
            Response::builder()
                .status(101)
                .header("upgrade", "websocket")
                .header("connection", "upgrade")
                .body(Bytes::new())
                .unwrap()
        });
    let config = ServerConfig::default()
        .with_http_router(router)
        .on_request(move |_, _, event| lifecycle.lock().unwrap().push(event))
        .on_request_error(move |_, _, status| {
            errors.lock().unwrap().push(RequestEvent::Responded(status))
        });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        config,
    );
    for (path, status) in [("/download", 200), ("/ws", 501)] {
        let (exchange, handle) =
            MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some(path));
        let exchange = exchange
            .with_header("upgrade", "websocket")
            .with_header("connection", "Upgrade")
            .with_header("sec-websocket-version", "13")
            .with_header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        handle_exchange(&server, exchange, WasiHttpConfig::default()).unwrap();
        let report = handle.report();
        assert_eq!(report.status, Some(status));
        assert_eq!(
            report.header_values("x-final-status"),
            vec![status.to_string().as_bytes()]
        );
        assert!(report.header_values("upgrade").is_empty());
        assert!(report.header_values("connection").is_empty());
        if status == 200 {
            assert_eq!(report.body, b"content");
        }
        assert!(report.invariant_violations().is_empty());
    }
    use RequestEvent::{Responded, Started};
    assert_eq!(
        *events.lock().unwrap(),
        [
            Started,
            Responded(StatusCode::OK),
            Started,
            Responded(StatusCode::NOT_IMPLEMENTED),
            Responded(StatusCode::NOT_IMPLEMENTED)
        ]
    );
}
