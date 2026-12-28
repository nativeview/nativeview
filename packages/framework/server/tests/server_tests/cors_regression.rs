//! Targeted CORS/CSRF regression tests promoted from 4-lens dual review of `nativeview-server`.

use bytes::Bytes;
use http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_REQUEST_METHOD, ORIGIN};
use http::{Method, Request, StatusCode};
use nativeview_server::{CorsPolicy, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};

use crate::{DemoAuth, Ping, block_on};

#[test]
fn options_preflight_checks_cors_origin_before_procedure_lookup() {
    let mut reg = RpcRegistry::<(), String>::builder();
    reg.register::<Ping, _, _>(|_cx: Cx<(), String>, n: u64| async move { Ok(n + 1) });
    let server = Server::new(
        (),
        reg.build(),
        DemoAuth,
        CsrfPolicy::allow_origins(["https://trusted.example.com"]),
        ServerConfig::default()
            .with_cors(CorsPolicy::allow_origins(["https://trusted.example.com"])),
    );

    // Untrusted origin probing an unknown procedure MUST get 403 Forbidden (not 404), closing
    // the procedure-existence oracle for cross-origin callers.
    let untrusted_unknown = Request::builder()
        .method(Method::OPTIONS)
        .uri("/rpc/secret.v1.Admin/DoesNotExist")
        .header(ORIGIN, "https://evil.example.com")
        .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(Bytes::new())
        .unwrap();
    let resp = block_on(server.handle_request(untrusted_unknown));
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert!(!resp.headers().contains_key(ACCESS_CONTROL_ALLOW_ORIGIN));

    // Trusted origin probing an unknown procedure still gets 404 Not Found.
    let trusted_unknown = Request::builder()
        .method(Method::OPTIONS)
        .uri("/rpc/secret.v1.Admin/DoesNotExist")
        .header(ORIGIN, "https://trusted.example.com")
        .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(Bytes::new())
        .unwrap();
    let resp_trusted = block_on(server.handle_request(trusted_unknown));
    assert_eq!(resp_trusted.status(), StatusCode::NOT_FOUND);
    assert!(
        !resp_trusted
            .headers()
            .contains_key(ACCESS_CONTROL_ALLOW_ORIGIN)
    );
}

#[test]
fn csrf_and_cors_reject_malformed_ports_in_origins() {
    assert!(CsrfPolicy::try_allow_origins(["https://example.com:99999"]).is_err());
    assert!(CsrfPolicy::try_allow_origins(["https://example.com:abc"]).is_err());
    assert!(CorsPolicy::try_allow_origins(["https://example.com:99999"]).is_err());
    assert!(CorsPolicy::try_allow_origins(["https://example.com:abc"]).is_err());
}

#[test]
fn dynamic_origins_are_scoped_to_the_request_and_never_implicitly_trust_siblings() {
    fn tenant<'a>(
        origin: &'a str,
        parts: &'a http::request::Parts,
    ) -> nativeview_rpc::BoxFuture<'a, bool> {
        Box::pin(async move {
            origin == "https://a.example" && parts.headers.get("x-tenant").is_some_and(|v| v == "a")
        })
    }
    let mut reg = RpcRegistry::<(), String>::builder();
    reg.register::<Ping, _, _>(|_, n| async move { Ok(n) });
    let server = Server::new(
        (),
        reg.build(),
        DemoAuth,
        CsrfPolicy::dynamic(tenant).allow_same_site(true),
        ServerConfig::default().with_cors(CorsPolicy::dynamic(tenant)),
    );
    let request = |tenant: &str, origin: &str| {
        Request::builder()
            .method("OPTIONS")
            .uri("/rpc/demo.v1.Health/Ping")
            .header(ORIGIN, origin)
            .header("x-tenant", tenant)
            .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
            .body(Bytes::new())
            .unwrap()
    };
    let response = block_on(server.handle_request(request("a", "https://A.example:443")));
    assert_eq!(response.status(), 204);
    assert_eq!(
        response.headers()[ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://a.example"
    );
    for (tenant, origin) in [
        ("b", "https://a.example"),
        ("a", "https://a.example.evil"),
        ("a", "null"),
        ("a", "https://a.example@evil"),
        ("a", "https://a.example//"),
    ] {
        assert_eq!(
            block_on(server.handle_request(request(tenant, origin))).status(),
            403
        );
    }
    let (mut parts, _) = request("a", "https://a.example").into_parts();
    parts.method = Method::POST;
    parts
        .headers
        .insert("sec-fetch-site", "same-site".parse().unwrap());
    assert!(block_on(server.csrf().check_request_origin(&parts)).is_ok());
    parts.headers.remove(ORIGIN);
    assert!(block_on(server.csrf().check_request_origin(&parts)).is_err());
}

#[test]
fn static_preflight_and_token_capture_do_not_allocate() {
    let mut reg = RpcRegistry::<(), String>::builder();
    reg.register::<Ping, _, _>(|_, n| async move { Ok(n) });
    let server = Server::new(
        (),
        reg.build(),
        DemoAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_cors(CorsPolicy::allow_origins(["https://a.example"])),
    );
    let (mut parts, _) = Request::builder()
        .method("OPTIONS")
        .uri("/rpc/demo.v1.Health/Ping")
        .header(ORIGIN, "https://a.example")
        .header(ACCESS_CONTROL_REQUEST_METHOD, "POST")
        .body(())
        .unwrap()
        .into_parts();
    let (_, count) = nativeview_test_support::count_allocs(|| {
        block_on(server.preflight_request(&mut parts, false))
            .unwrap()
            .cors_token()
    });
    assert_eq!(count, 0);
}

#[test]
fn domain_cookies_reject_invalid_attributes_and_prefixes() {
    use nativeview_server::build_session_cookie;
    let cookie = |name, domain| build_session_cookie(name, "value", true, None, Some(domain));
    assert_eq!(
        cookie("sid", "app.com").unwrap(),
        "sid=value; Path=/; HttpOnly; SameSite=Lax; Secure; Domain=app.com"
    );
    for invalid in [
        "",
        "com",
        "*.app.com",
        "127.0.0.1",
        "app.com.",
        "app..com",
        "-app.com",
        "x-.app.com",
        "app.com:80",
        "app.com\r\nX: x",
        "app.com; Path=/",
        "app.com,evil.com",
    ] {
        assert!(cookie("sid", invalid).is_err(), "{invalid}");
    }
    assert!(cookie("__Host-sid", "app.com").is_err());
    assert!(build_session_cookie("__Secure-id", "v", false, None, None).is_err());
}

#[test]
fn suspended_tenant_decisions_propagate_only_to_authorized_responses() {
    use std::task::{Context, Poll, Waker};
    fn make() -> Server<(), String, DemoAuth> {
        let cors = CorsPolicy::dynamic(|origin, parts| {
            Box::pin(async move {
                let mut first = true;
                std::future::poll_fn(|cx| {
                    if std::mem::take(&mut first) {
                        cx.waker().wake_by_ref();
                        Poll::Pending
                    } else {
                        Poll::Ready(())
                    }
                })
                .await;
                origin == "https://tenant.example" && parts.uri.path() == "/rpc/demo.v1.Health/Ping"
            })
        });
        let mut reg = RpcRegistry::<(), String>::builder();
        reg.register::<Ping, _, _>(|_, n| async move { Ok(n) });
        Server::new(
            (),
            reg.build(),
            DemoAuth,
            CsrfPolicy::allow_origins(["https://api.example"]),
            ServerConfig::default().with_cors(cors),
        )
    }
    let request = || {
        Request::post("/rpc/demo.v1.Health/Ping")
            .header(ORIGIN, "https://TENANT.example:443")
            .header("content-type", "application/cbor")
            .body(Bytes::from_static(&[1]))
            .unwrap()
    };
    let server = make();
    let other = make();
    let preflight = |mut parts: http::request::Parts| {
        let mut f = std::pin::pin!(server.preflight_request(&mut parts, false));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(f.as_mut().poll(&mut cx).is_pending());
        let Poll::Ready(value) = f.as_mut().poll(&mut cx) else {
            panic!("predicate did not resume");
        };
        value
    };
    let err = preflight(request().into_parts().0).unwrap_err();
    let response = server.preflight_error_response(err.clone());
    assert_eq!(response.status(), 401);
    assert_eq!(
        response.headers()[ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://tenant.example"
    );
    assert!(
        !other
            .preflight_error_response(err)
            .headers()
            .contains_key(ACCESS_CONTROL_ALLOW_ORIGIN)
    );
    let (mut parts, body) = request().into_parts();
    parts
        .headers
        .insert("cookie", "nv_session=web-cookie".parse().unwrap());
    let prepared = preflight(parts).unwrap();
    let mut error = http::Response::new(Bytes::new());
    other.apply_prepared_cors_token(prepared.cors_token(), &mut error);
    assert!(!error.headers().contains_key(ACCESS_CONTROL_ALLOW_ORIGIN));
    server.apply_prepared_cors_token(prepared.cors_token(), &mut error);
    assert_eq!(
        error.headers()[ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://tenant.example"
    );
    let success = block_on(server.execute_prepared(prepared, body));
    assert_eq!(success.status(), 200);
    assert_eq!(
        success.headers()[ACCESS_CONTROL_ALLOW_ORIGIN],
        "https://tenant.example"
    );
    let mut duplicated = request();
    duplicated
        .headers_mut()
        .append(ORIGIN, "https://evil.example".parse().unwrap());
    let denied = block_on(server.handle_request(duplicated));
    assert_eq!(denied.status(), 403);
    assert!(!denied.headers().contains_key(ACCESS_CONTROL_ALLOW_ORIGIN));
}

#[test]
fn cookie_scope_checks_the_same_lowercase_domain_the_browser_uses() {
    use nativeview_server::build_session_cookie;
    for domain in [
        "COM",
        "CO.UK",
        "Co.uk",
        "Github.io",
        ".GitHub.IO",
        "S3.amazonaws.com",
    ] {
        assert!(
            build_session_cookie("sid", "abc", true, None, Some(domain)).is_err(),
            "{domain}"
        );
    }
    let cookie = build_session_cookie("sid", "abc", true, None, Some(".My.App.COM")).unwrap();
    assert!(cookie.ends_with("; Domain=my.app.com"));
}

#[test]
fn dynamic_checks_skip_safe_methods_and_bearer_but_never_reflect_webview_origins() {
    let csrf = CsrfPolicy::dynamic(|_, _| panic!("unexpected tenant lookup"));
    for method in ["GET", "HEAD", "OPTIONS", "POST"] {
        let (parts, _) = Request::builder()
            .method(method)
            .header(ORIGIN, "https://a.example")
            .header("authorization", "Bearer native-token")
            .body(())
            .unwrap()
            .into_parts();
        assert_eq!(
            block_on(csrf.check_request_origin(&parts))
                .unwrap()
                .bypassed_via_bearer,
            method == "POST"
        );
    }
    let mut reg = RpcRegistry::<(), String>::builder();
    reg.register::<Ping, _, _>(|cx, n| async move {
        assert_eq!(cx.principal, "native-user");
        assert!(!cx.headers.contains_key("cookie"));
        Ok(n)
    });
    let cors = CorsPolicy::dynamic(|_, _| panic!("invalid origin cannot be authorized"));
    let server = Server::new(
        (),
        reg.build(),
        DemoAuth,
        csrf,
        ServerConfig::default().with_cors(cors),
    );
    for origin in ["null", "tauri://localhost", "capacitor://localhost"] {
        let request = || {
            Request::post("/rpc/demo.v1.Health/Ping")
                .header(ORIGIN, origin)
                .header("cookie", "nv_session=web-cookie")
                .header("content-type", "application/cbor")
                .header("sec-fetch-site", "cross-site")
        };
        let bearer = || {
            request()
                .header("authorization", "Bearer native-token")
                .body(Bytes::from_static(&[1]))
                .unwrap()
        };
        let reply = block_on(server.handle_request(bearer()));
        assert_eq!(reply.status(), 200, "{origin}");
        assert!(!reply.headers().contains_key(ACCESS_CONTROL_ALLOW_ORIGIN));
        let cookie = request().body(Bytes::from_static(&[1])).unwrap();
        assert_eq!(block_on(server.handle_request(cookie)).status(), 403);
        let mut preflight = bearer();
        *preflight.method_mut() = Method::OPTIONS;
        preflight
            .headers_mut()
            .insert(ACCESS_CONTROL_REQUEST_METHOD, "POST".parse().unwrap());
        assert_eq!(block_on(server.handle_request(preflight)).status(), 403);
        for name in ["origin", "authorization", "sec-fetch-site"] {
            let mut duplicate = bearer();
            duplicate.headers_mut().append(name, "bad".parse().unwrap());
            assert_eq!(block_on(server.handle_request(duplicate)).status(), 403);
        }
    }
}
