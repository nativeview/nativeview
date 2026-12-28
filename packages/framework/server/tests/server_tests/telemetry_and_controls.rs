//! Integration tests for Wave 4C server response controls (`append_header`, CRLF-safe string
//! mutators), `SseEvent` framing, combined static+dynamic CORS/CSRF policies, and
//! `on_request_start` / `on_request_end` duration telemetry hooks.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::{
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_REQUEST_METHOD, CONTENT_TYPE, HOST, LINK, ORIGIN,
    SET_COOKIE,
};
use http::{HeaderName, HeaderValue, Method, Request, Response, StatusCode};
use nativeview_server::{
    AnonymousAuth, CorsPolicy, CsrfPolicy, HttpRouter, RequestEvent, ResponseBody, ResponseControl,
    ResponseEdits, RpcRegistry, Server, ServerConfig, SseEvent,
};

use crate::{DemoAuth, Ping, block_on};

#[test]
fn response_controls_append_headers_and_reject_crlf_injection() {
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Ping, _, _>(|cx, n| async move {
        cx.set_status(StatusCode::TOO_MANY_REQUESTS).unwrap();
        cx.set_header_str("retry-after", "30").unwrap();
        cx.append_header_str("link", "</a.css>; rel=preload; as=style")
            .unwrap();
        cx.append_header(
            LINK,
            HeaderValue::from_static("</b.js>; rel=modulepreload"),
        )
        .unwrap();
        cx.append_cookie("sid=abc; Path=/; HttpOnly; SameSite=Lax")
            .unwrap();
        cx.append_cookie("theme=dark; Path=/").unwrap();

        // CRLF, LF, CR, NUL, invalid header names, and reserved framing headers must fail closed.
        for bad_val in [
            "ok\r\nX-Injected: 1",
            "ok\nX-Injected: 1",
            "ok\rX-Injected: 1",
            "ok\0null",
        ] {
            assert!(cx.set_header_str("x-custom", bad_val).is_err(), "{bad_val:?}");
            assert!(
                cx.append_header_str("x-custom", bad_val).is_err(),
                "{bad_val:?}"
            );
            assert!(cx.append_cookie(bad_val).is_err(), "{bad_val:?}");
        }
        assert!(cx.set_header_str("bad name", "ok").is_err());
        assert!(cx.set_header_str("host", "evil.example").is_err());
        assert!(cx.append_header_str("host", "evil.example").is_err());
        assert!(cx.set_header(HOST, HeaderValue::from_static("evil.example")).is_err());
        assert!(cx.set_header_str("content-length", "999").is_err());
        assert!(cx.append_header_str("transfer-encoding", "chunked").is_err());
        assert!(cx.append_header_str("connection", "close").is_err());
        Ok(n)
    });

    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default(),
    );
    let req = Request::post("/rpc/demo.v1.Health/Ping")
        .header(CONTENT_TYPE, "application/cbor")
        .body(Bytes::from_static(&[1]))
        .unwrap();
    let resp = block_on(server.handle_request(req));
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(resp.headers()["retry-after"], "30");
    let links: Vec<&str> = resp
        .headers()
        .get_all(LINK)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        links,
        ["</a.css>; rel=preload; as=style", "</b.js>; rel=modulepreload"]
    );
    let cookies: Vec<&str> = resp
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        cookies,
        [
            "sid=abc; Path=/; HttpOnly; SameSite=Lax",
            "theme=dark; Path=/"
        ]
    );
    assert_eq!(resp.headers()["cache-control"], "private, no-store");
}

#[test]
fn append_header_preserves_preexisting_response_headers_while_set_replaces() {
    let mut edits = ResponseEdits::default();
    edits
        .append_header_str("link", "</extra.js>; rel=modulepreload")
        .unwrap();
    edits.set_header_str("x-mode", "initial").unwrap();
    edits.set_header_str("x-mode", "final").unwrap();

    let mut resp = Response::builder()
        .header(LINK, "</early.css>; rel=preload; as=style")
        .header("x-mode", "default")
        .body(())
        .unwrap();
    edits.apply(&mut resp);

    let links: Vec<&str> = resp
        .headers()
        .get_all(LINK)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        links,
        [
            "</early.css>; rel=preload; as=style",
            "</extra.js>; rel=modulepreload"
        ]
    );
    assert_eq!(resp.headers()["x-mode"], "final");

    // Appending then replacing the same non-cookie header clears prior appended values.
    let control = ResponseControl::new(Default::default());
    control
        .append_header(
            HeaderName::from_static("x-tag"),
            HeaderValue::from_static("one"),
        )
        .unwrap();
    control.set_header_str("x-tag", "replaced").unwrap();
    let mut resp2 = Response::new(());
    control.finish().apply(&mut resp2);
    let tags: Vec<&str> = resp2
        .headers()
        .get_all("x-tag")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(tags, ["replaced"]);
}

#[test]
fn sse_event_frames_multiline_data_and_neutralizes_control_injection() {
    let frame = SseEvent::data("line1\r\nline2\nline3\rline4")
        .event("update\r\nevent: forged")
        .id("42\ninjected\0")
        .retry_ms(2500)
        .to_bytes();
    assert_eq!(
        std::str::from_utf8(&frame).unwrap(),
        "event: updateevent: forged\nid: 42injected\nretry: 2500\ndata: line1\ndata: line2\ndata: line3\ndata: line4\n\n"
    );

    let keepalive = SseEvent::comment("ping\r\ndata: evil").to_bytes();
    assert_eq!(
        std::str::from_utf8(&keepalive).unwrap(),
        ": pingdata: evil\n\n"
    );

    let mut frames = [
        SseEvent::data("first").id("1").to_bytes(),
        SseEvent::data("second").id("2").to_bytes(),
    ]
    .into_iter();
    let mut resp = ResponseBody::sse(move |_| std::task::Poll::Ready(frames.next()));
    assert_eq!(resp.headers()[CONTENT_TYPE], "text/event-stream");
    assert_eq!(
        block_on(resp.body_mut().next_chunk()).unwrap(),
        b"id: 1\ndata: first\n\n".as_slice()
    );
    assert_eq!(
        block_on(resp.body_mut().next_chunk()).unwrap(),
        b"id: 2\ndata: second\n\n".as_slice()
    );
    assert!(block_on(resp.body_mut().next_chunk()).is_none());
}

#[test]
fn combined_static_and_dynamic_cors_and_csrf_policies_fast_path_static_origins() {
    let cors_calls = Arc::new(AtomicUsize::new(0));
    let cors_calls_pred = Arc::clone(&cors_calls);
    let csrf_calls = Arc::new(AtomicUsize::new(0));
    let csrf_calls_pred = Arc::clone(&csrf_calls);

    let cors = CorsPolicy::allow_origins(["https://static.app"]).with_dynamic(move |origin, parts| {
        let calls = Arc::clone(&cors_calls_pred);
        Box::pin(async move {
            calls.fetch_add(1, Ordering::Relaxed);
            origin == "https://tenant-a.app"
                && parts.headers.get("x-tenant").is_some_and(|v| v == "a")
        })
    });
    let csrf = CsrfPolicy::allow_origins(["https://static.app"])
        .allow_same_site(true)
        .with_dynamic(move |origin, parts| {
            let calls = Arc::clone(&csrf_calls_pred);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::Relaxed);
                origin == "https://tenant-a.app"
                    && parts.headers.get("x-tenant").is_some_and(|v| v == "a")
            })
        });
    assert!(csrf.allows_same_site());

    let mut reg = RpcRegistry::<(), String>::builder();
    reg.register::<Ping, _, _>(|_cx, n| async move { Ok(n + 1) });
    let server = Server::new(
        (),
        reg.build(),
        DemoAuth,
        csrf,
        ServerConfig::default().with_cors(cors),
    );

    // 1. Static origin hits fast path with ZERO dynamic CORS predicate calls.
    let preflight_static = Request::builder()
        .method(Method::OPTIONS)
        .uri("/rpc/demo.v1.Health/Ping")
        .header(ORIGIN, "https://static.app")
        .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(Bytes::new())
        .unwrap();
    let r1 = block_on(server.handle_request(preflight_static));
    assert_eq!(r1.status(), StatusCode::NO_CONTENT);
    assert_eq!(r1.headers()[ACCESS_CONTROL_ALLOW_ORIGIN], "https://static.app");
    assert_eq!(cors_calls.load(Ordering::Relaxed), 0);

    // 2. Dynamic tenant origin invokes predicate and succeeds when tenant matches.
    let preflight_tenant = Request::builder()
        .method(Method::OPTIONS)
        .uri("/rpc/demo.v1.Health/Ping")
        .header(ORIGIN, "https://tenant-a.app")
        .header("x-tenant", "a")
        .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(Bytes::new())
        .unwrap();
    let r2 = block_on(server.handle_request(preflight_tenant));
    assert_eq!(r2.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        r2.headers()[ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://tenant-a.app"
    );
    assert_eq!(cors_calls.load(Ordering::Relaxed), 1);

    // 3. Unauthorized tenant fails closed.
    let preflight_wrong_tenant = Request::builder()
        .method(Method::OPTIONS)
        .uri("/rpc/demo.v1.Health/Ping")
        .header(ORIGIN, "https://tenant-a.app")
        .header("x-tenant", "b")
        .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(Bytes::new())
        .unwrap();
    assert_eq!(
        block_on(server.handle_request(preflight_wrong_tenant)).status(),
        StatusCode::FORBIDDEN
    );

    // 4. CsrfPolicy static fast path skips dynamic predicate; tenant origin invokes it; same-site works.
    let (static_parts, _) = Request::post("/action")
        .header(ORIGIN, "https://static.app")
        .header("sec-fetch-site", "same-site")
        .body(())
        .unwrap()
        .into_parts();
    assert!(block_on(server.csrf().check_request_origin(&static_parts)).is_ok());
    assert_eq!(csrf_calls.load(Ordering::Relaxed), 0);

    let (tenant_parts, _) = Request::post("/action")
        .header(ORIGIN, "https://tenant-a.app")
        .header("x-tenant", "a")
        .header("sec-fetch-site", "same-site")
        .body(())
        .unwrap()
        .into_parts();
    assert!(block_on(server.csrf().check_request_origin(&tenant_parts)).is_ok());
    assert_eq!(csrf_calls.load(Ordering::Relaxed), 1);
}

#[test]
fn request_start_and_end_telemetry_hooks_record_method_path_status_duration_and_cancel() {
    type EndRecord = (String, String, Option<u16>, bool);
    let starts: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let ends: Arc<Mutex<Vec<EndRecord>>> = Arc::new(Mutex::new(Vec::new()));
    let s_rec = Arc::clone(&starts);
    let e_rec = Arc::clone(&ends);

    let router = HttpRouter::default()
        .route(Method::GET, "/llms.txt", |_| async {
            Response::builder()
                .header(CONTENT_TYPE, "text/plain; charset=utf-8")
                .body(Bytes::from_static(b"# Native View\n"))
                .unwrap()
        })
        .route(Method::POST, "/slow", |_| async {
            Response::new(Bytes::new())
        });

    // Deliberately register hooks BEFORE `with_http_router` to verify hook preservation.
    let config = ServerConfig::default()
        .on_request_start(move |method, path| {
            s_rec
                .lock()
                .unwrap()
                .push((method.as_str().to_owned(), path.to_owned()));
        })
        .on_request_end(move |m| {
            e_rec.lock().unwrap().push((
                m.method.as_str().to_owned(),
                m.path.to_owned(),
                m.status.map(|s| s.as_u16()),
                m.duration.as_nanos() < 60_000_000_000,
            ));
        })
        .with_http_router(router);

    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        config,
    );

    let ok = block_on(
        server.handle_request(Request::get("/llms.txt?v=1").body(Bytes::new()).unwrap()),
    );
    assert_eq!(ok.status(), StatusCode::OK);

    let not_found =
        block_on(server.handle_request(Request::get("/missing").body(Bytes::new()).unwrap()));
    assert_eq!(not_found.status(), StatusCode::NOT_FOUND);

    // Cancelled request while body is still pending reports status = None.
    {
        let (parts, _) = Request::post("/slow").body(()).unwrap().into_parts();
        let mut cors = None;
        let mut fut = std::pin::pin!(server.dispatch_http(
            parts,
            Default::default(),
            &mut cors,
            std::future::pending()
        ));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(fut.as_mut().poll(&mut cx).is_pending());
    }

    assert_eq!(
        *starts.lock().unwrap(),
        vec![
            ("GET".into(), "/llms.txt".into()),
            ("GET".into(), "/missing".into()),
            ("POST".into(), "/slow".into()),
        ]
    );
    assert_eq!(
        *ends.lock().unwrap(),
        vec![
            ("GET".into(), "/llms.txt".into(), Some(200), true),
            ("GET".into(), "/missing".into(), Some(404), true),
            ("POST".into(), "/slow".into(), None, true),
        ]
    );
}

#[test]
fn panicking_telemetry_hooks_never_double_unwind_and_keep_remaining_hooks_running() {
    // 1. Panicking observer(Started) after on_request_start still pairs with on_request_end(500)
    //    and on_request_error(500).
    let start_count = Arc::new(AtomicUsize::new(0));
    let end_statuses = Arc::new(Mutex::new(Vec::new()));
    let error_statuses = Arc::new(Mutex::new(Vec::new()));
    let sc = Arc::clone(&start_count);
    let es = Arc::clone(&end_statuses);
    let errs = Arc::clone(&error_statuses);

    let router = HttpRouter::default().route(Method::GET, "/ok", |_| async {
        Response::new(Bytes::from_static(b"ok"))
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default()
            .with_http_router(router)
            .on_request_start(move |_, _| {
                sc.fetch_add(1, Ordering::Relaxed);
            })
            .on_request(|_, _, ev| {
                if ev == RequestEvent::Started {
                    panic!("observer started boom");
                }
            })
            .on_request_end(move |m| {
                es.lock().unwrap().push(m.status);
            })
            .on_request_error(move |_, _, status| {
                errs.lock().unwrap().push(status);
            }),
    );

    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        block_on(server.handle_request(Request::get("/ok").body(Bytes::new()).unwrap()))
    }));
    assert!(caught.is_err());
    assert_eq!(start_count.load(Ordering::Relaxed), 1);
    assert_eq!(
        *end_statuses.lock().unwrap(),
        vec![Some(StatusCode::INTERNAL_SERVER_ERROR)]
    );
    assert_eq!(
        *error_statuses.lock().unwrap(),
        vec![StatusCode::INTERNAL_SERVER_ERROR]
    );

    // 2. Handler unwind + panicking observer + panicking on_request_end must NOT abort on
    //    double-unwind, and on_request_error(500) must still run.
    let error_after_panic = Arc::new(Mutex::new(Vec::new()));
    let eap = Arc::clone(&error_after_panic);
    let panic_router = HttpRouter::default().route(Method::GET, "/boom", |_| async {
        panic!("handler boom");
        #[allow(unreachable_code)]
        Response::new(Bytes::new())
    });
    let panic_server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default()
            .with_http_router(panic_router)
            .on_request(|_, _, ev| {
                if ev != RequestEvent::Started {
                    panic!("observer drop boom");
                }
            })
            .on_request_end(|_| {
                panic!("on_request_end drop boom");
            })
            .on_request_error(move |_, _, status| {
                eap.lock().unwrap().push(status);
            }),
    );

    let caught_handler = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        block_on(panic_server.handle_request(Request::get("/boom").body(Bytes::new()).unwrap()))
    }));
    assert!(caught_handler.is_err());
    assert_eq!(
        *error_after_panic.lock().unwrap(),
        vec![StatusCode::INTERNAL_SERVER_ERROR]
    );
}
