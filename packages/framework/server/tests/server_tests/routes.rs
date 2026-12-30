use crate::block_on;
use bytes::Bytes;
use http::{Method, Request, Response};
use nativeview_server::{
    AnonymousAuth, CsrfPolicy, HttpRouter, RequestEvent, ResponseBody, RpcRegistry, Server,
    ServerConfig,
};
use std::sync::{Arc, Mutex};

#[test]
fn raw_routes_share_middleware_and_drop_streams_on_disconnect() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let recorded = events.clone();
    let errors = events.clone();
    let life = Arc::new(());
    let sender = life.clone();
    let router = HttpRouter::default()
        .before(|head| {
            Box::pin(async move {
                if head.headers.contains_key("deny") {
                    return Some(
                        Response::builder()
                            .status(403)
                            .body(ResponseBody::default())
                            .unwrap(),
                    );
                }
                head.extensions.insert(42u32);
                None
            })
        })
        .after(|resp| {
            resp.headers_mut().insert("x-checked", "1".parse().unwrap());
        })
        .route(
            Method::from_bytes(b"REPORT").unwrap(),
            "/events/*",
            move |req| {
                let sender = sender.clone();
                async move {
                    assert_eq!(req.extensions().get::<u32>(), Some(&42));
                    assert_eq!(req.body(), b"hello".as_slice());
                    ResponseBody::sse(move |_| {
                        let _hold = &sender;
                        std::task::Poll::Ready(Some(Bytes::from_static(b"data: 1\n\n")))
                    })
                }
            },
        );
    let config = ServerConfig::default()
        .with_http_router(router)
        .on_request(move |_, _, ev| recorded.lock().unwrap().push(ev))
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
    let req = Request::builder()
        .method("REPORT")
        .uri("/events/42")
        .body(Bytes::from_static(b"hello"))
        .unwrap();
    let mut res = block_on(server.handle_http(req));
    assert_eq!(res.headers()["x-checked"], "1");
    assert_eq!(res.headers()["content-type"], "text/event-stream");
    assert_eq!(
        block_on(res.body_mut().next_chunk()).unwrap(),
        b"data: 1\n\n".as_slice()
    );
    assert_eq!(Arc::strong_count(&life), 3);
    drop(res);
    assert_eq!(Arc::strong_count(&life), 2);
    let req = Request::post("/rpc/missing")
        .header("deny", "true")
        .body(Bytes::new())
        .unwrap();
    assert_eq!(block_on(server.handle_http(req)).status(), 403);
    assert_eq!(events.lock().unwrap().len(), 5);
}

#[test]
fn ranges_borrow_the_representation_and_download_names_cannot_escape_headers() {
    use http::header::*;
    use nativeview_server::{attachment, byte_range_response};
    let data = Bytes::from_static(b"0123456789");
    for (range, status, expected) in [
        ("bytes=2-4", 206, "234"),
        ("bytes=6-", 206, "6789"),
        ("bytes=-3", 206, "789"),
        ("bytes=8-99", 206, "89"),
        ("bytes=-99", 206, "0123456789"),
        ("bytes=0-0,4-4", 200, "0123456789"),
        ("items=0-1", 200, "0123456789"),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, range.parse().unwrap());
        let reply = byte_range_response(&headers, data.clone());
        assert_eq!(reply.status(), status);
        assert_eq!(reply.body().as_ref(), expected.as_bytes());
        assert_eq!(reply.headers()[CONTENT_LENGTH], expected.len().to_string());
    }
    for bad in [
        "bytes=0",
        "bytes=-0",
        "bytes=-",
        "bytes=1-0",
        "bytes=+1-",
        "bytes=10-11",
        "bytes=18446744073709551616-",
        "bytes=2-4-5",
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, bad.parse().unwrap());
        let reply = byte_range_response(&headers, data.clone());
        assert_eq!(reply.status(), 416, "{bad}");
        assert_eq!(reply.headers()[CONTENT_RANGE], "bytes */10");
    }
    for bad in ["", "..", "../a", "a\\b", "x\r\nX: b", "x\0"] {
        assert!(attachment(bad).is_err());
    }
    assert_eq!(
        attachment("é\";x").unwrap(),
        "attachment; filename*=UTF-8''%C3%A9%22%3Bx"
    );
}

#[test]
fn multipart_is_binary_safe_bounded_and_requires_an_unambiguous_final_boundary() {
    use nativeview_server::multipart;
    let input=b"--Aa\r\nContent-Disposition: form-data; name=\"part\"; filename=\"a;b\"\r\nContent-Type: text/plain\r\n\r\n\xff\0\r\n--Aax\r\n--Aa\r\nContent-Disposition: form-data; name=\"part\"\r\n\r\n\r\n--Aa--\r\n";
    let content_type = "multipart/form-data; boundary=\"Aa\"";
    let fields = multipart(content_type, input, 2).unwrap();
    assert_eq!(fields[0].filename, Some("a;b"));
    assert_eq!(fields[0].data, b"\xff\0\r\n--Aax");
    assert_eq!(fields[1].data, b"");
    assert_eq!(fields[1].name, "part");
    assert!(multipart(content_type, input, 1).is_err());
    for end in 0..input.len() - 2 {
        assert!(multipart(content_type, &input[..end], 2).is_err(), "{end}");
    }
    for bad in [
        "multipart/form-data",
        "text/plain; boundary=Aa",
        "multipart/form-data; boundary=Aa; boundary=X",
        "multipart/form-data; boundary=Aa\r\n",
        "multipart/form-data; boundary=\"Aa",
    ] {
        assert!(multipart(bad, input, 2).is_err());
    }
    for bad in [
        "name=\"a\"; name=\"b\"",
        "name=\"b",
        "name=a\r\n Content-Type: x",
        "name=a\r\nContent-Disposition: form-data; name=b",
        "filename=a",
        "name=a; filename*=x",
    ] {
        let data = format!("--Aa\r\nContent-Disposition: form-data; {bad}\r\n\r\nX\r\n--Aa--");
        assert!(
            multipart(content_type, data.as_bytes(), 1).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn buffered_dispatch_preserves_middleware_errors_and_webdav_methods() {
    let mut router = HttpRouter::default();
    for method in ["PROPFIND", "REPORT", "MKCALENDAR", "PROPPATCH"] {
        router = router.route(
            Method::from_bytes(method.as_bytes()).unwrap(),
            "/dav",
            move |req| async move {
                assert_eq!(req.method().as_str(), method);
                Response::builder()
                    .status(207)
                    .header("content-type", "application/xml")
                    .body(req.into_body())
                    .unwrap()
            },
        );
    }
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = count.clone();
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default()
            .on_request_error(move |_, _, _| {
                observed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })
            .with_http_router(router),
    );
    for method in ["PROPFIND", "REPORT", "MKCALENDAR", "PROPPATCH"] {
        let req = Request::builder()
            .method(method)
            .uri("/dav?x")
            .body(Bytes::from_static(b"<test/>"))
            .unwrap();
        let res = block_on(server.handle_request(req));
        assert_eq!(res.status(), 207);
        assert_eq!(res.body().as_ref(), b"<test/>");
    }
    let get = block_on(server.handle_request(Request::get("/dav").body(Bytes::new()).unwrap()));
    assert_eq!(get.status(), 405);
    assert_eq!(
        get.headers()["allow"],
        "PROPFIND, REPORT, MKCALENDAR, PROPPATCH"
    );
    assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[test]
fn pending_dispatch_emits_cancelled_and_never_touches_denied_request_body() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let copy = events.clone();
    let router = HttpRouter::default().route(Method::POST, "/upload", |_| async {
        Response::new(Bytes::new())
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://a.example:8080"]),
        ServerConfig::default()
            .with_http_router(router)
            .on_request(move |_, _, ev| copy.lock().unwrap().push(ev)),
    );
    let (parts, _) = Request::post("/upload")
        .header("origin", "https://a.example:8080:443")
        .body(())
        .unwrap()
        .into_parts();
    let response = block_on(
        server.dispatch_http(parts, Default::default(), &mut None, async {
            panic!("body polled before admission")
        }),
    );
    assert_eq!(response.status(), 403);
    {
        let (parts, _) = Request::post("/upload").body(()).unwrap().into_parts();
        let mut token = None;
        let mut future = std::pin::pin!(server.dispatch_http(
            parts,
            Default::default(),
            &mut token,
            std::future::pending()
        ));
        assert!(
            future
                .as_mut()
                .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
                .is_pending()
        );
    }
    assert_eq!(
        events.lock().unwrap().last(),
        Some(&RequestEvent::Cancelled)
    );
}

#[test]
fn exact_routes_do_not_fall_through_to_broader_method_handlers() {
    let router = HttpRouter::default()
        .route(Method::GET, "/*", |_| async { Response::new(Bytes::new()) })
        .route(Method::POST, "/webhook", |_| async {
            Response::new(Bytes::new())
        })
        .route(Method::GET, "/rpc/*", |_| async {
            Response::new(Bytes::new())
        });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_http_router(router),
    );
    for (path, status) in [
        ("/webhook", 405),
        ("/webhook/other", 200),
        ("/rpc/missing?q=AA", 404),
    ] {
        let reply = block_on(server.handle_http(Request::get(path).body(Bytes::new()).unwrap()));
        assert_eq!(reply.status(), status);
    }
}

#[test]
fn pulling_static_chunks_and_eof_never_allocate() {
    let mut chunks = [Bytes::from_static(b"one"), Bytes::from_static(b"two")].into_iter();
    let mut body = ResponseBody::stream(move |_| std::task::Poll::Ready(chunks.next()));
    let (_, allocations) = nativeview_test_support::count_allocs(|| {
        assert_eq!(block_on(body.next_chunk()).unwrap(), b"one".as_slice());
        assert_eq!(block_on(body.next_chunk()).unwrap(), b"two".as_slice());
        assert!(block_on(body.next_chunk()).is_none());
        assert!(block_on(body.next_chunk()).is_none());
    });
    assert_eq!(allocations, 0);
}

#[test]
fn rpc_controls_override_status_and_preserve_distinct_cookies() {
    use crate::Ping;
    use http::{StatusCode, header::LOCATION, header::SET_COOKIE};
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Ping, _, _>(|cx, n| async move {
        cx.set_status(StatusCode::TEMPORARY_REDIRECT).unwrap();
        cx.set_header(LOCATION, "/home".parse().unwrap()).unwrap();
        cx.set_cookie("a=x; Path=/".parse().unwrap()).unwrap();
        cx.set_cookie("b=y; HttpOnly".parse().unwrap()).unwrap();
        assert!(
            cx.set_header(http::header::CONTENT_LENGTH, "100".parse().unwrap())
                .is_err()
        );
        Ok(n)
    });
    let server = Server::new(
        (),
        reg.build(),
        nativeview_server::AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default(),
    );
    let req = Request::post("/rpc/demo.v1.Health/Ping")
        .header("content-type", "application/cbor")
        .body(Bytes::from_static(&[1]))
        .unwrap();
    let response = block_on(server.handle_request(req));
    assert_eq!(response.status(), 307);
    assert_eq!(response.headers()[LOCATION], "/home");
    assert_eq!(response.headers().get_all(SET_COOKIE).iter().count(), 2);
    assert_eq!(response.headers()["cache-control"], "private, no-store");
}

#[test]
fn response_fields_freeze_and_form_redirect_keeps_duplicates() {
    use crate::{Rename, RenameRes};
    use http::header::*;
    let control = nativeview_server::ResponseControl::new(Default::default());
    let retained = control.clone();
    assert!(
        control
            .set_status(http::StatusCode::SWITCHING_PROTOCOLS)
            .is_err()
    );
    for name in [
        CONNECTION,
        CONTENT_LENGTH,
        TRANSFER_ENCODING,
        UPGRADE,
        TE,
        TRAILER,
    ] {
        assert!(control.set_header(name, "0".parse().unwrap()).is_err());
    }
    assert!(HeaderValue::from_bytes(b"session=x\r\nX-Injected: y").is_err());
    control.finish();
    assert!(retained.set_cookie("a=x".parse().unwrap()).is_err());
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register_with_form::<Rename, _, _>(|cx, req| async move {
        cx.set_header(LOCATION, "/signed-in".parse().unwrap())
            .unwrap();
        cx.set_status(http::StatusCode::FOUND).unwrap();
        cx.set_cookie("login=1".parse().unwrap()).unwrap();
        cx.set_cookie("appearance=dark".parse().unwrap()).unwrap();
        Ok(RenameRes {
            id: req.id,
            title: req.title,
            actor: String::new(),
        })
    });
    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://a.example"]),
        ServerConfig::default().with_form_route::<Rename>("/rename", "/ok"),
    );
    let request = Request::post("/rename")
        .header(ORIGIN, "https://a.example")
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Bytes::from_static(b"id=7&title=renamed"))
        .unwrap();
    let response = block_on(server.handle_request(request));
    assert_eq!(response.status(), 302);
    assert_eq!(response.headers()[LOCATION], "/signed-in");
    assert_eq!(response.headers().get_all(SET_COOKIE).iter().count(), 2);
}

#[test]
fn empty_stream_chunks_yield_instead_of_spinning_and_eof_is_fused() {
    let mut items = [Bytes::new(), Bytes::from_static(b"value")].into_iter();
    let mut stream = ResponseBody::stream(move |_| std::task::Poll::Ready(items.next()));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(stream.poll_chunk(&mut cx).is_pending());
    assert_eq!(block_on(stream.next_chunk()).unwrap(), b"value".as_slice());
    assert!(block_on(stream.next_chunk()).is_none());
    assert!(block_on(stream.next_chunk()).is_none());
}

#[test]
fn upgrade_hints_never_discard_post_bodies() {
    let router = HttpRouter::default().route(Method::POST, "/hook", |request| async move {
        Response::new(request.into_body())
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_http_router(router),
    );
    for upgrade in ["websocket", "h2c", "bogus"] {
        let request = Request::post("/hook")
            .header("upgrade", upgrade)
            .header("connection", "upgrade")
            .body(Bytes::from_static(b"signed event"))
            .unwrap();
        assert_eq!(
            block_on(server.handle_request(request)).body().as_ref(),
            b"signed event"
        );
    }
}

#[test]
fn cache_edits_disable_conditional_hits_and_preserve_every_vary_axis() {
    use http::header::*;
    use nativeview_server::ResponseEdits;
    for name in [VARY, CACHE_CONTROL, ETAG] {
        let mut edits = ResponseEdits::default();
        edits.set_header(name, "private".parse().unwrap()).unwrap();
        assert!(edits.overrides_cache());
    }
    let mut edits = ResponseEdits::default();
    edits.set_header(VARY, "X-Region".parse().unwrap()).unwrap();
    edits.set_header(VARY, "X-Tenant".parse().unwrap()).unwrap();
    let mut response = Response::builder()
        .header(VARY, "Cookie, Authorization")
        .body(())
        .unwrap();
    edits.apply(&mut response);
    assert_eq!(
        response
            .headers()
            .get_all(VARY)
            .iter()
            .map(|h| h.to_str().unwrap())
            .collect::<Vec<_>>(),
        ["Cookie, Authorization", "X-Region", "X-Tenant"]
    );
}

#[test]
fn ranges_larger_than_wasm_address_space_clamp_to_the_representation() {
    for raw in [
        "bytes=0-4294967296",
        "bytes=-4294967296",
        "bytes=0-18446744073709551615",
    ] {
        let mut headers = http::HeaderMap::new();
        headers.insert("range", raw.parse().unwrap());
        let reply = nativeview_server::byte_range_response(&headers, Bytes::from_static(b"abc"));
        assert_eq!(reply.status(), 206);
        assert_eq!(reply.headers()["content-range"], "bytes 0-2/3");
    }
    for bad in [" . ", ".. ", " .."] {
        assert!(nativeview_server::attachment(bad).is_err());
    }
}

#[test]
fn no_content_rpc_status_suppresses_wire_type_and_body() {
    for status in [
        http::StatusCode::NO_CONTENT,
        http::StatusCode::RESET_CONTENT,
    ] {
        let mut reg = RpcRegistry::<(), ()>::builder();
        reg.register::<crate::Ping, _, _>(move |cx, n| async move {
            cx.set_status(status).unwrap();
            Ok(n)
        });
        let server = Server::new(
            (),
            reg.build(),
            AnonymousAuth,
            CsrfPolicy::bearer_only(),
            ServerConfig::default(),
        );
        let request = Request::post("/rpc/demo.v1.Health/Ping")
            .header("content-type", "application/cbor")
            .body(Bytes::from_static(&[1]))
            .unwrap();
        let response = block_on(server.handle_request(request));
        assert_eq!(response.status(), status);
        assert!(response.body().is_empty());
        assert!(!response.headers().contains_key("content-type"));
    }
}

#[test]
fn head_dispatches_matching_get_route_preserving_headers_with_empty_body() {
    let router = HttpRouter::default().route(Method::GET, "/doc", |_req| async {
        Response::builder()
            .status(200)
            .header(http::header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(http::header::ETAG, "\"doc-v1\"")
            .body(ResponseBody::from(Bytes::from_static(b"<h1>hello</h1>")))
            .unwrap()
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_http_router(router),
    );
    let head = block_on(
        server.handle_http(
            Request::builder()
                .method(Method::HEAD)
                .uri("/doc")
                .body(Bytes::new())
                .unwrap(),
        ),
    );
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()[http::header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(head.headers()[http::header::ETAG], "\"doc-v1\"");
    assert!(block_on(head.into_body().next_chunk()).is_none());

    let post = block_on(server.handle_http(Request::post("/doc").body(Bytes::new()).unwrap()));
    assert_eq!(post.status(), 405);
    assert_eq!(post.headers()[http::header::ALLOW], "GET, HEAD");
}

#[test]
fn multipart_rejects_ows_around_equals_and_malformed_part_content_type() {
    use nativeview_server::multipart;

    let valid_body =
        b"--Aa\r\nContent-Disposition: form-data; name=\"part\"\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nhi\r\n--Aa--\r\n";
    let parsed = multipart("multipart/form-data; boundary=Aa", valid_body, 2).unwrap();
    assert_eq!(parsed[0].content_type, Some("text/plain; charset=utf-8"));

    // RFC 9110 §5.6.6: no OWS around `=` in multipart Content-Type parameters.
    for bad_ct in [
        "multipart/form-data; boundary = Aa",
        "multipart/form-data; boundary= Aa",
        "multipart/form-data; boundary =\"Aa\"",
        "multipart/form-data; boundary= \"Aa\"",
    ] {
        assert!(
            multipart(bad_ct, valid_body, 2).is_err(),
            "must reject OWS around '=' in {bad_ct:?}"
        );
    }

    // RFC 9110 §5.6.6: no OWS around `=` in Content-Disposition parameters.
    for bad_disp in [
        "name = \"part\"",
        "name= \"part\"",
        "name =part",
        "name= part",
        "name=\"part\"; filename = \"a.txt\"",
        "name=\"part\"; filename= \"a.txt\"",
    ] {
        let body = format!(
            "--Aa\r\nContent-Disposition: form-data; {bad_disp}\r\n\r\nhi\r\n--Aa--\r\n"
        );
        assert!(
            multipart("multipart/form-data; boundary=Aa", body.as_bytes(), 2).is_err(),
            "must reject OWS around '=' in {bad_disp:?}"
        );
    }

    // Part Content-Type syntax must be a valid RFC 9110 media-type.
    for bad_part_ct in [
        "",
        "not-a-mime",
        "text/",
        "/plain",
        "text/plain/extra",
        "text / plain",
        "text/plain, text/html",
        "text/plain; broken",
        "text/plain; charset = utf-8",
        "text/plain; charset=\"unclosed",
    ] {
        let body = format!(
            "--Aa\r\nContent-Disposition: form-data; name=\"p\"\r\nContent-Type: {bad_part_ct}\r\n\r\nhi\r\n--Aa--\r\n"
        );
        assert!(
            multipart("multipart/form-data; boundary=Aa", body.as_bytes(), 2).is_err(),
            "must reject malformed part Content-Type {bad_part_ct:?}"
        );
    }

    // Valid part Content-Type with quoted parameter containing semicolon is accepted.
    let quoted_ct =
        b"--Aa\r\nContent-Disposition: form-data; name=\"p\"\r\nContent-Type: text/plain; label=\"a;b\"\r\n\r\nhi\r\n--Aa--\r\n";
    let ok = multipart("multipart/form-data; boundary=Aa", quoted_ct, 2).unwrap();
    assert_eq!(ok[0].content_type, Some("text/plain; label=\"a;b\""));
}
