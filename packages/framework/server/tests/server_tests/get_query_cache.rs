//! Integration tests for Slice 2: `GET ?q=<base64url(cbor)>` queries, `QueryCachePolicy`,
//! `ETag`/`304 Not Modified`, `Accept` validation, and RFC 8470 `Early-Data: 1` (`425 Too Early`).

use bytes::Bytes;
use http::header::{
    ACCEPT, ALLOW, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, COOKIE, ETAG, IF_NONE_MATCH, ORIGIN,
    VARY,
};
use http::{HeaderMap, Method, Request, StatusCode};
use nativeview_rpc::{
    encode_get_query_param, format_rpc_get_url, procedures, BoxFuture, CborCodec, QueryCachePolicy,
    RpcCodec, CONTENT_TYPE_CBOR, CONTENT_TYPE_ERROR_JSON, CONTENT_TYPE_FORM_URLENCODED,
};
use nativeview_server::{
    AnonymousAuth, AuthError, AuthResolver, CorsPolicy, CsrfPolicy, Cx, RpcRegistry, Server,
    ServerConfig,
};

use crate::{block_on, build_test_server, DemoErr, Ping, RenameReq};

procedures! {
    query PublicFeed = "demo.v1.Feed/Public" (u64) -> u64, DemoErr;
    query Sensitive = "demo.v1.Secret/Read" (u64) -> u64, DemoErr;
    query PrivateCached = "demo.v1.Feed/Private" (u64) -> u64, DemoErr;
}

fn encode_u64(n: u64) -> Vec<u8> {
    let mut buf = Vec::new();
    CborCodec::default()
        .encode_into(&n, &mut buf)
        .expect("encode u64 test payload");
    buf
}

#[test]
fn get_query_succeeds_returns_etag_cache_headers_and_304_not_modified() {
    let server = build_test_server();
    let url = format_rpc_get_url("", "/rpc", "demo.v1.Health/Ping", &encode_u64(41));

    // 1. Unauthenticated GET query -> 401 (auth runs identically to POST).
    let unauth = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .body(Bytes::new())
        .unwrap();
    assert_eq!(
        block_on(server.handle_request(unauth)).status(),
        StatusCode::UNAUTHORIZED
    );

    // 2. Authenticated GET query without Content-Type succeeds with ETag + Cache-Control + Vary.
    let req = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(ACCEPT, CONTENT_TYPE_CBOR)
        .header(AUTHORIZATION, "Bearer native-token")
        .body(Bytes::new())
        .unwrap();
    let resp = block_on(server.handle_request(req));
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(CONTENT_TYPE).unwrap(), CONTENT_TYPE_CBOR);
    assert_eq!(
        resp.headers().get(CACHE_CONTROL).unwrap(),
        "private, no-cache"
    );
    assert_eq!(
        resp.headers().get(VARY).unwrap(),
        "Cookie, Authorization, Accept"
    );
    let etag = resp.headers().get(ETAG).unwrap().to_str().unwrap().to_owned();
    assert!(etag.starts_with('"') && etag.ends_with('"'));
    let out: u64 = CborCodec::default().decode_bounded(resp.body()).unwrap();
    assert_eq!(out, 42);

    // 3. Matching If-None-Match (exact, weak W/, comma list, and *) returns 304 with empty body.
    for inm in [
        etag.clone(),
        format!("W/{etag}"),
        format!("\"deadbeefdeadbeef\", {etag}"),
        "*".to_owned(),
    ] {
        let cond_req = Request::builder()
            .method(Method::GET)
            .uri(&url)
            .header(AUTHORIZATION, "Bearer native-token")
            .header(IF_NONE_MATCH, inm)
            .body(Bytes::new())
            .unwrap();
        let cond_resp = block_on(server.handle_request(cond_req));
        assert_eq!(cond_resp.status(), StatusCode::NOT_MODIFIED);
        assert!(cond_resp.body().is_empty());
        assert_eq!(cond_resp.headers().get(ETAG).unwrap(), etag.as_str());
        assert_eq!(
            cond_resp.headers().get(CACHE_CONTROL).unwrap(),
            "private, no-cache"
        );
        assert_eq!(
            cond_resp.headers().get(VARY).unwrap(),
            "Cookie, Authorization, Accept"
        );
    }

    // 4. Non-matching If-None-Match returns 200 OK with full body.
    let miss_req = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(AUTHORIZATION, "Bearer native-token")
        .header(IF_NONE_MATCH, "\"0000000000000000\"")
        .body(Bytes::new())
        .unwrap();
    let miss_resp = block_on(server.handle_request(miss_req));
    assert_eq!(miss_resp.status(), StatusCode::OK);
    assert!(!miss_resp.body().is_empty());
}

#[test]
fn get_query_validates_accept_param_errors_and_rejects_action_with_405() {
    let server = build_test_server();
    let url = format_rpc_get_url("", "/rpc", "demo.v1.Health/Ping", &encode_u64(5));

    // Incompatible Accept -> 406 Not Acceptable
    let bad_accept = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(ACCEPT, "text/html")
        .header(AUTHORIZATION, "Bearer native-token")
        .body(Bytes::new())
        .unwrap();
    assert_eq!(
        block_on(server.handle_request(bad_accept)).status(),
        StatusCode::NOT_ACCEPTABLE
    );

    // Wildcard Accept: */* and application/* succeed.
    for acc in ["*/*", "application/*"] {
        let ok_accept = Request::builder()
            .method(Method::GET)
            .uri(&url)
            .header(ACCEPT, acc)
            .header(AUTHORIZATION, "Bearer native-token")
            .body(Bytes::new())
            .unwrap();
        assert_eq!(block_on(server.handle_request(ok_accept)).status(), StatusCode::OK);
    }

    // Missing q / invalid base64 / duplicate q -> 400 Bad Request
    for bad_uri in [
        "/rpc/demo.v1.Health/Ping",
        "/rpc/demo.v1.Health/Ping?q=not+valid=",
        "/rpc/demo.v1.Health/Ping?q=AA&q=AA",
    ] {
        let req = Request::builder()
            .method(Method::GET)
            .uri(bad_uri)
            .header(AUTHORIZATION, "Bearer native-token")
            .body(Bytes::new())
            .unwrap();
        assert_eq!(
            block_on(server.handle_request(req)).status(),
            StatusCode::BAD_REQUEST
        );
    }

    // Oversized ?q= (> server max_body_bytes = 512) -> 413 Payload Too Large
    let huge_q = encode_get_query_param(&vec![0u8; 600]);
    let huge_req = Request::builder()
        .method(Method::GET)
        .uri(format!("/rpc/demo.v1.Health/Ping?q={huge_q}"))
        .header(AUTHORIZATION, "Bearer native-token")
        .body(Bytes::new())
        .unwrap();
    assert_eq!(
        block_on(server.handle_request(huge_req)).status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );

    // GET on Action -> 405 Method Not Allowed with Allow: POST
    let action_get = Request::builder()
        .method(Method::GET)
        .uri("/rpc/demo.v1.Issues/Rename?q=")
        .header(AUTHORIZATION, "Bearer native-token")
        .body(Bytes::new())
        .unwrap();
    let action_resp = block_on(server.handle_request(action_get));
    assert_eq!(action_resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(action_resp.headers().get(ALLOW).unwrap(), "POST");
}

#[test]
fn early_data_returns_425_on_action_and_form_post_but_allows_query_get() {
    let server = build_test_server();

    // 1. Action POST with Early-Data: 1 -> 425 Too Early (JSON protocol error).
    let mut action_body = Vec::new();
    CborCodec::default()
        .encode_into(
            &RenameReq {
                id: 7,
                title: "Early".to_owned(),
            },
            &mut action_body,
        )
        .unwrap();
    let early_action = Request::builder()
        .method(Method::POST)
        .uri("/rpc/demo.v1.Issues/Rename")
        .header(CONTENT_TYPE, CONTENT_TYPE_CBOR)
        .header(AUTHORIZATION, "Bearer native-token")
        .header("early-data", "1")
        .body(Bytes::from(action_body))
        .unwrap();
    let resp = block_on(server.handle_request(early_action));
    assert_eq!(resp.status(), StatusCode::TOO_EARLY);
    assert_eq!(resp.headers().get(CONTENT_TYPE).unwrap(), CONTENT_TYPE_ERROR_JSON);

    // 2. FormRoute POST with Early-Data: 1 -> 425 Too Early.
    let early_form = Request::builder()
        .method(Method::POST)
        .uri("/forms/rename")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(ORIGIN, "https://app.example.com")
        .header(COOKIE, "nv_session=web-cookie")
        .header("early-data", "1")
        .body(Bytes::from_static(b"id=7&title=Early"))
        .unwrap();
    assert_eq!(
        block_on(server.handle_request(early_form)).status(),
        StatusCode::TOO_EARLY
    );

    // 3. Query GET with Early-Data: 1 -> 200 OK (safe for TLS 1.3 / QUIC 0-RTT).
    let url = format_rpc_get_url("", "/rpc", "demo.v1.Health/Ping", &encode_u64(10));
    let early_query = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(AUTHORIZATION, "Bearer native-token")
        .header("early-data", "1")
        .body(Bytes::new())
        .unwrap();
    let ok_resp = block_on(server.handle_request(early_query));
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let out: u64 = CborCodec::default().decode_bounded(ok_resp.body()).unwrap();
    assert_eq!(out, 11);
}

#[test]
fn custom_query_cache_policies_emit_exact_headers_and_cors_get() {
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<PublicFeed, _, _>(|_cx: Cx<(), ()>, n: u64| async move { Ok(n * 2) })
        .with_cache_policy(QueryCachePolicy::Public {
            max_age_secs: 60,
            s_maxage_secs: Some(300),
            stale_while_revalidate_secs: 30,
        })
        .register::<Sensitive, _, _>(|_cx: Cx<(), ()>, n: u64| async move { Ok(n + 100) })
        .with_cache_policy(QueryCachePolicy::NoStore)
        .register::<PrivateCached, _, _>(|_cx: Cx<(), ()>, n: u64| async move { Ok(n + 1) })
        .with_cache_policy(QueryCachePolicy::PrivateMaxAge {
            max_age_secs: 15,
            stale_while_revalidate_secs: 45,
        })
        .register::<Ping, _, _>(|_cx: Cx<(), ()>, n: u64| async move { Ok(n) });

    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://app.example.com"]),
        ServerConfig::default().with_cors(CorsPolicy::allow_origins(["http://localhost:8080"])),
    );

    // 1. Public policy: Cache-Control: public..., Vary: Accept + Origin (CORS), strong ETag.
    let pub_url = format_rpc_get_url("", "/rpc", "demo.v1.Feed/Public", &encode_u64(3));
    let pub_req = Request::builder()
        .method(Method::GET)
        .uri(&pub_url)
        .header(ORIGIN, "http://localhost:8080")
        .body(Bytes::new())
        .unwrap();
    let pub_resp = block_on(server.handle_request(pub_req));
    assert_eq!(pub_resp.status(), StatusCode::OK);
    assert_eq!(
        pub_resp.headers().get(CACHE_CONTROL).unwrap(),
        "public, max-age=60, s-maxage=300, stale-while-revalidate=30"
    );
    let varies: Vec<&str> = pub_resp
        .headers()
        .get_all(VARY)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert!(varies.contains(&"Accept"));
    assert!(varies.contains(&"Origin"));
    assert!(pub_resp.headers().contains_key(ETAG));

    // 2. NoStore policy: Cache-Control: no-store, no ETag, ignores If-None-Match: *.
    let sens_url = format_rpc_get_url("", "/rpc", "demo.v1.Secret/Read", &encode_u64(3));
    let sens_req = Request::builder()
        .method(Method::GET)
        .uri(&sens_url)
        .header(IF_NONE_MATCH, "*")
        .body(Bytes::new())
        .unwrap();
    let sens_resp = block_on(server.handle_request(sens_req));
    assert_eq!(sens_resp.status(), StatusCode::OK);
    assert_eq!(sens_resp.headers().get(CACHE_CONTROL).unwrap(), "no-store");
    assert!(!sens_resp.headers().contains_key(ETAG));
    assert!(!sens_resp.headers().contains_key(VARY));

    // 3. PrivateMaxAge policy without request Origin on a CORS-enabled server still emits
    //    `Vary: Origin` on both 200 and 304 to prevent shared-cache CORS poisoning.
    let priv_url = format_rpc_get_url("", "/rpc", "demo.v1.Feed/Private", &encode_u64(3));
    let priv_req = Request::builder()
        .method(Method::GET)
        .uri(&priv_url)
        .body(Bytes::new())
        .unwrap();
    let priv_resp = block_on(server.handle_request(priv_req));
    assert_eq!(priv_resp.status(), StatusCode::OK);
    assert_eq!(
        priv_resp.headers().get(CACHE_CONTROL).unwrap(),
        "private, max-age=15, stale-while-revalidate=45"
    );
    let priv_varies: Vec<&str> = priv_resp
        .headers()
        .get_all(VARY)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert!(priv_varies.contains(&"Cookie, Authorization, Accept"));
    assert!(priv_varies.contains(&"Origin"));
    let priv_etag = priv_resp
        .headers()
        .get(ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    let priv_304_req = Request::builder()
        .method(Method::GET)
        .uri(&priv_url)
        .header(IF_NONE_MATCH, priv_etag.as_str())
        .body(Bytes::new())
        .unwrap();
    let priv_304_resp = block_on(server.handle_request(priv_304_req));
    assert_eq!(priv_304_resp.status(), StatusCode::NOT_MODIFIED);
    let priv_304_varies: Vec<&str> = priv_304_resp
        .headers()
        .get_all(VARY)
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert!(priv_304_varies.contains(&"Cookie, Authorization, Accept"));
    assert!(priv_304_varies.contains(&"Origin"));
}

#[test]
fn non_cors_cookie_get_enforces_sec_fetch_site_and_origin() {
    let server = build_test_server();
    let url = format_rpc_get_url("", "/rpc", "demo.v1.Health/Ping", &encode_u64(10));

    // Cross-site and same-site Sec-Fetch-Site with Cookie -> 403 Forbidden.
    for bad_site in ["cross-site", "same-site"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri(&url)
            .header(COOKIE, "nv_session=web-cookie")
            .header("sec-fetch-site", bad_site)
            .body(Bytes::new())
            .unwrap();
        assert_eq!(
            block_on(server.handle_request(req)).status(),
            StatusCode::FORBIDDEN,
            "Sec-Fetch-Site: {bad_site} with Cookie must be rejected"
        );
    }

    // Disallowed or null Origin with Cookie -> 403 Forbidden.
    for bad_origin in ["https://evil.example.com", "null"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri(&url)
            .header(COOKIE, "nv_session=web-cookie")
            .header(ORIGIN, bad_origin)
            .body(Bytes::new())
            .unwrap();
        assert_eq!(
            block_on(server.handle_request(req)).status(),
            StatusCode::FORBIDDEN,
            "disallowed Origin {bad_origin} with Cookie must be rejected"
        );
    }

    // Same-origin / none Sec-Fetch-Site with Cookie -> 200 OK.
    for ok_site in ["same-origin", "none"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri(&url)
            .header(COOKIE, "nv_session=web-cookie")
            .header("sec-fetch-site", ok_site)
            .body(Bytes::new())
            .unwrap();
        assert_eq!(
            block_on(server.handle_request(req)).status(),
            StatusCode::OK,
            "Sec-Fetch-Site: {ok_site} with Cookie should succeed"
        );
    }

    // Bearer auth strips Cookie and is not blocked by cross-site Sec-Fetch-Site.
    let bearer_req = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(AUTHORIZATION, "Bearer native-token")
        .header(COOKIE, "nv_session=web-cookie")
        .header("sec-fetch-site", "cross-site")
        .header(ORIGIN, "https://evil.example.com")
        .body(Bytes::new())
        .unwrap();
    assert_eq!(
        block_on(server.handle_request(bearer_req)).status(),
        StatusCode::OK
    );
}

#[derive(Clone, Copy)]
struct OptionalPrincipalAuth;

impl AuthResolver<(), Option<String>> for OptionalPrincipalAuth {
    fn try_resolve_sync(
        &self,
        _state: &(),
        headers: &HeaderMap,
    ) -> Option<Result<Option<String>, AuthError>> {
        if let Some(auth) = headers.get(AUTHORIZATION) {
            return Some(Ok(Some(format!(
                "auth:{}",
                auth.to_str().unwrap_or_default()
            ))));
        }
        if let Some(cookie) = headers.get(COOKIE) {
            return Some(Ok(Some(format!(
                "cookie:{}",
                cookie.to_str().unwrap_or_default()
            ))));
        }
        Some(Ok(None))
    }

    fn resolve<'a>(
        &'a self,
        state: &'a (),
        headers: &'a HeaderMap,
    ) -> BoxFuture<'a, Result<Option<String>, AuthError>> {
        let res = self
            .try_resolve_sync(state, headers)
            .expect("sync optional auth");
        Box::pin(async move { res })
    }
}

#[test]
fn public_cache_policy_strips_credentials_before_auth_and_handler() {
    let mut reg = RpcRegistry::<(), Option<String>>::builder();
    reg.register::<PublicFeed, _, _>(|cx: Cx<(), Option<String>>, n: u64| async move {
        assert!(
            cx.principal.is_none(),
            "Public query must never receive an authenticated principal"
        );
        assert!(
            !cx.headers.contains_key(COOKIE),
            "Public query Cx must not see Cookie"
        );
        assert!(
            !cx.headers.contains_key(AUTHORIZATION),
            "Public query Cx must not see Authorization"
        );
        Ok(n + 7)
    })
    .with_cache_policy(QueryCachePolicy::Public {
        max_age_secs: 60,
        s_maxage_secs: Some(300),
        stale_while_revalidate_secs: 0,
    });

    let server = Server::new(
        (),
        reg.build(),
        OptionalPrincipalAuth,
        CsrfPolicy::allow_origins(["https://app.example.com"]),
        ServerConfig::default(),
    );

    let url = format_rpc_get_url("", "/rpc", "demo.v1.Feed/Public", &encode_u64(5));

    // Logged-in browser sending SameOrigin cookie still hits the public endpoint cleanly.
    let cookie_req = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(COOKIE, "nv_session=user-a")
        .header("sec-fetch-site", "same-origin")
        .body(Bytes::new())
        .unwrap();
    let cookie_resp = block_on(server.handle_request(cookie_req));
    assert_eq!(cookie_resp.status(), StatusCode::OK);
    let val: u64 = CborCodec::default()
        .decode_bounded(cookie_resp.body())
        .unwrap();
    assert_eq!(val, 12);

    // Caller sending Bearer token also has Authorization stripped before auth & Cx.
    let bearer_req = Request::builder()
        .method(Method::GET)
        .uri(&url)
        .header(AUTHORIZATION, "Bearer secret-user-b")
        .body(Bytes::new())
        .unwrap();
    let bearer_resp = block_on(server.handle_request(bearer_req));
    assert_eq!(bearer_resp.status(), StatusCode::OK);
}

#[test]
fn comma_combined_early_data_rejected_and_uniform_405_allow_and_post_skips_etag() {
    let server = build_test_server();

    // 1. Comma-combined Early-Data: `0, 1` and `1, 1` -> 425 Too Early; `0` -> not 425.
    let body = Bytes::from(encode_u64(4));
    for header_val in ["0, 1", "1, 1"] {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/rpc/demo.v1.Health/Ping")
            .header(CONTENT_TYPE, CONTENT_TYPE_CBOR)
            .header(AUTHORIZATION, "Bearer native-token")
            .header("early-data", header_val)
            .body(body.clone())
            .unwrap();
        assert_eq!(
            block_on(server.handle_request(req)).status(),
            StatusCode::TOO_EARLY,
            "Early-Data: {header_val} must be rejected with 425"
        );
    }
    let ok_early_zero = Request::builder()
        .method(Method::POST)
        .uri("/rpc/demo.v1.Health/Ping")
        .header(CONTENT_TYPE, CONTENT_TYPE_CBOR)
        .header(AUTHORIZATION, "Bearer native-token")
        .header("early-data", "0")
        .body(body.clone())
        .unwrap();
    let post_resp = block_on(server.handle_request(ok_early_zero));
    assert_eq!(post_resp.status(), StatusCode::OK);

    // 2. POST fallback to a Query skips ETag hashing and emits Cache-Control: no-store.
    assert_eq!(post_resp.headers().get(CACHE_CONTROL).unwrap(), "no-store");
    assert!(!post_resp.headers().contains_key(ETAG));
    assert!(!post_resp.headers().contains_key(VARY));

    // 3. Uniform 405 Allow header on non-GET/POST methods prevents procedure enumeration.
    for path in [
        "/rpc/demo.v1.Health/Ping",
        "/rpc/demo.v1.Issues/Rename",
        "/rpc/secret.v1.Unknown/Probe",
    ] {
        let req = Request::builder()
            .method(Method::PUT)
            .uri(path)
            .body(Bytes::new())
            .unwrap();
        let resp = block_on(server.handle_request(req));
        assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(resp.headers().get(ALLOW).unwrap(), "GET, POST");
    }

    // Same uniform Allow with CORS enabled -> `GET, POST, OPTIONS`.
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Ping, _, _>(|_cx: Cx<(), ()>, n: u64| async move { Ok(n) });
    let cors_server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://app.example.com"]),
        ServerConfig::default().with_cors(CorsPolicy::allow_origins(["http://localhost:8080"])),
    );
    for path in ["/rpc/demo.v1.Health/Ping", "/rpc/secret.v1.Unknown/Probe"] {
        let req = Request::builder()
            .method(Method::DELETE)
            .uri(path)
            .body(Bytes::new())
            .unwrap();
        let resp = block_on(cors_server.handle_request(req));
        assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(resp.headers().get(ALLOW).unwrap(), "GET, POST, OPTIONS");
    }
}

#[test]
fn vary_and_cache_control_edits_keep_required_dimensions_on_conditional_get() {
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Ping, _, _>(|cx, n| async move {
        cx.set_header(VARY, "X-Tenant".parse().unwrap()).unwrap();
        cx.set_header(CACHE_CONTROL, "private, no-store".parse().unwrap())
            .unwrap();
        Ok(n)
    });
    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_cors(CorsPolicy::allow_origins(["https://a.example"])),
    );
    let url = format_rpc_get_url("", "/rpc", "demo.v1.Health/Ping", &encode_u64(42));
    let req = Request::get(url)
        .header(IF_NONE_MATCH, "*")
        .body(Bytes::new())
        .unwrap();
    let reply = block_on(server.handle_request(req));
    assert_eq!(reply.status(), 200);
    assert!(!reply.headers().contains_key(ETAG));
    assert_eq!(reply.headers()[CACHE_CONTROL], "private, no-store");
    let values = reply
        .headers()
        .get_all(VARY)
        .iter()
        .map(|h| h.to_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        ["Cookie, Authorization, Accept", "Origin", "X-Tenant"]
    );
}
