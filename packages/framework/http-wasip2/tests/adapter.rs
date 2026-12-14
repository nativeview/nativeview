//! Core HTTP/RPC/form/CORS/CSRF integration tests for `nativeview-http-wasip2` using `MockWasiExchange`.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::SET_COOKIE;
use http::{HeaderValue, Method, Response, StatusCode};
use nativeview_http_wasip2::testing::{MockExchangeReport, MockReadStep, MockWasiExchange};
use nativeview_http_wasip2::{
    block_on, emit_response_async, handle_exchange, ResponseOutparamGuard, WasiHttpConfig,
    WasiHttpExchange, WasiMethod, WasiScheme,
};
use nativeview_rpc::{
    parse_invalidate_header, procedures, BoxFuture, CborCodec, DomainStatus, FieldErrors,
    FormDecode, FormPairs, InvalidateParse, RpcCodec, RpcStatus, Tag64, CONTENT_TYPE_CBOR,
    CONTENT_TYPE_FORM_URLENCODED, ERROR_KIND_DOMAIN, ERROR_KIND_FORM_VALIDATION,
    ERROR_KIND_PROTOCOL, HEADER_ERROR_KIND, HEADER_INVALIDATE,
};
use nativeview_server::{
    extract_credential, AuthCredential, AuthError, AuthResolver, CorsPolicy, CsrfPolicy, Cx,
    RpcRegistry, Server, ServerConfig,
};

const TAG_ITEMS: Tag64 = Tag64::of("items");
const TAG_ITEM_42: Tag64 = Tag64::keyed("item", 42);

fn encode_cbor<T: minicbor::Encode<()> + for<'b> minicbor::Decode<'b, ()>>(val: &T) -> Vec<u8> {
    let mut buf = Vec::new();
    CborCodec::default()
        .encode_into(val, &mut buf)
        .expect("encode test CBOR payload");
    buf
}

fn decode_cbor<T: minicbor::Encode<()> + for<'b> minicbor::Decode<'b, ()>>(bytes: &[u8]) -> T {
    CborCodec::default()
        .decode_bounded(bytes)
        .expect("decode test CBOR payload")
}

#[derive(Debug, Clone, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct CreateItemInput {
    #[n(0)]
    title: String,
}

impl FormDecode for CreateItemInput {
    fn from_form(pairs: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = pairs.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "title must not be empty");
        }
        if errs.is_empty() {
            Ok(Self { title })
        } else {
            Err(errs)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum DemoError {
    #[n(0)]
    Missing(#[n(0)] u64),
    #[n(1)]
    Validation(#[n(0)] FieldErrors),
}

impl DomainStatus for DemoError {
    fn rpc_status(&self) -> RpcStatus {
        match self {
            Self::Missing(_) => RpcStatus::NotFound,
            Self::Validation(_) => RpcStatus::Unprocessable,
        }
    }

    fn field_errors(&self) -> Option<&FieldErrors> {
        match self {
            Self::Validation(errs) => Some(errs),
            Self::Missing(_) => None,
        }
    }
}

procedures! {
    query Echo = "demo.v1.Items/Echo" (String) -> String, DemoError;
    query BigBlob = "demo.v1.Items/BigBlob" (u32) -> minicbor::bytes::ByteVec, DemoError;
    query FailMissing = "demo.v1.Items/FailMissing" (u64) -> String, DemoError;
    action CreateItem = "demo.v1.Items/Create" (CreateItemInput) -> String, DemoError;
    action FlushAll = "demo.v1.Items/FlushAll" (u32) -> bool, DemoError;
}

#[derive(Clone, Default)]
struct DemoState {
    created: Arc<Mutex<Vec<String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DemoUser {
    name: String,
}

#[derive(Clone, Copy)]
struct DemoAuth;

impl AuthResolver<DemoState, DemoUser> for DemoAuth {
    fn resolve<'a>(
        &'a self,
        _state: &'a DemoState,
        headers: &'a http::HeaderMap,
    ) -> BoxFuture<'a, Result<DemoUser, AuthError>> {
        let resolved = match extract_credential(headers, "nv_session") {
            AuthCredential::Bearer("secret-bearer") => Ok(DemoUser {
                name: "bearer-user".to_owned(),
            }),
            AuthCredential::Cookie("valid-cookie") => Ok(DemoUser {
                name: "cookie-user".to_owned(),
            }),
            _ => Err(AuthError::unauthenticated("missing or invalid credential")),
        };
        Box::pin(async move { resolved })
    }
}

fn build_server(max_body_bytes: usize) -> Server<DemoState, DemoUser, DemoAuth> {
    let mut reg = RpcRegistry::<DemoState, DemoUser>::builder();
    reg.register::<Echo, _, _>(|cx: Cx<DemoState, DemoUser>, msg: String| async move {
        Ok(format!("{}:{msg}", cx.principal.name))
    });
    reg.register::<BigBlob, _, _>(|_cx: Cx<DemoState, DemoUser>, size: u32| async move {
        let raw: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        Ok(minicbor::bytes::ByteVec::from(raw))
    });
    reg.register::<FailMissing, _, _>(|_cx: Cx<DemoState, DemoUser>, id: u64| async move {
        Err(DemoError::Missing(id))
    });
    reg.register_with_form::<CreateItem, _, _>(
        |cx: Cx<DemoState, DemoUser>, input: CreateItemInput| async move {
            cx.state
                .created
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(input.title.clone());
            cx.invalidate(TAG_ITEMS);
            cx.invalidate(TAG_ITEM_42);
            Ok(input.title)
        },
    );
    reg.register::<FlushAll, _, _>(|cx: Cx<DemoState, DemoUser>, _v: u32| async move {
        cx.invalidate_all();
        Ok(true)
    });

    let mut cfg = ServerConfig::default()
        .with_form_route::<CreateItem>("/items/create", "/items")
        .with_cors(CorsPolicy::allow_origins(["https://app.example.test"]));
    cfg.max_body_bytes = max_body_bytes;

    Server::new(
        DemoState::default(),
        reg.build(),
        DemoAuth,
        CsrfPolicy::allow_origins(["https://app.example.test"]),
        cfg,
    )
}

fn assert_clean(rep: &MockExchangeReport) {
    let violations = rep.invariant_violations();
    assert!(
        violations.is_empty(),
        "WASI invariant violations: {violations:?}\nreport={rep:#?}"
    );
}

#[test]
fn cbor_query_and_action_with_invalidate_tags_and_wildcard() {
    let server = build_server(1024 * 1024);
    let cfg = WasiHttpConfig::new();

    // 1. CBOR query over Bearer auth.
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(encode_cbor(&"hello-edge".to_owned()));
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert!(rep.body_consumed);
    assert!(rep.incoming_body_finished);
    assert_eq!(rep.status, Some(200));
    assert_eq!(
        rep.header_values("content-type"),
        vec![CONTENT_TYPE_CBOR.as_bytes()]
    );
    assert_eq!(
        rep.header_values("cache-control"),
        vec![b"no-store".as_slice()]
    );
    assert!(rep.header_values("etag").is_empty());
    assert_eq!(decode_cbor::<String>(&rep.body), "bearer-user:hello-edge");

    // 2. CBOR action emitting Nv-Invalidate tags.
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Create"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nv_session=valid-cookie")
        .with_body(encode_cbor(&CreateItemInput {
            title: "Ship WASI P2".to_owned(),
        }));
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(200));
    let inv = rep.header_values(HEADER_INVALIDATE);
    assert_eq!(inv.len(), 1);
    let mut tags = Vec::new();
    let parsed = parse_invalidate_header(core::str::from_utf8(inv[0]).unwrap(), &mut tags).unwrap();
    assert_eq!(parsed, InvalidateParse::Tags);
    assert!(tags.contains(&TAG_ITEMS));
    assert!(tags.contains(&TAG_ITEM_42));

    // 3. Wildcard `*` invalidation.
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/FlushAll"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(encode_cbor(&1u32));
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(200));
    assert_eq!(rep.header_values(HEADER_INVALIDATE), vec![b"*".as_slice()]);
}

#[test]
fn domain_error_and_nested_rpc_routing() {
    let server = build_server(1024 * 1024);
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/demo.v1.Items/FailMissing"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(encode_cbor(&99u64));
    handle_exchange(&server, ex, WasiHttpConfig::nested()).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(404));
    assert_eq!(
        rep.header_values(HEADER_ERROR_KIND),
        vec![ERROR_KIND_DOMAIN.as_bytes()]
    );
    assert_eq!(decode_cbor::<DemoError>(&rep.body), DemoError::Missing(99));
}

#[test]
fn get_query_preserves_query_string_skips_body_and_supports_etag_304() {
    let server = build_server(1024 * 1024);
    let cfg = WasiHttpConfig::new();
    let encoded_arg = encode_cbor(&"wasi-get".to_owned());
    let path_q = nativeview_rpc::format_rpc_get_url("", "/rpc", "demo.v1.Items/Echo", &encoded_arg);

    let (ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some(&path_q));
    let ex = ex
        .with_header("accept", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_header("early-data", "1");
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert!(
        !rep.body_consumed,
        "GET query must not consume incoming request body"
    );
    assert_eq!(rep.status, Some(200));
    assert_eq!(decode_cbor::<String>(&rep.body), "bearer-user:wasi-get");
    let etag = core::str::from_utf8(rep.header_values("etag")[0])
        .unwrap()
        .to_owned();

    // Conditional GET with matching If-None-Match -> 304 Not Modified with empty body.
    let (ex2, handle2) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some(&path_q));
    let ex2 = ex2
        .with_header("authorization", "Bearer secret-bearer")
        .with_header("if-none-match", etag.as_str());
    handle_exchange(&server, ex2, cfg).unwrap();

    let rep2 = handle2.report();
    assert_clean(&rep2);
    assert!(!rep2.body_consumed);
    assert_eq!(rep2.status, Some(304));
    assert!(rep2.body.is_empty());
    assert_eq!(rep2.header_values("etag"), vec![etag.as_bytes()]);
}

#[test]
fn preflight_rejections_and_options_never_consume_body() {
    let server = build_server(1024);
    let cfg = WasiHttpConfig::new();

    let cases: Vec<(MockWasiExchange, _, u16)> = vec![
        {
            let (ex, h) = MockWasiExchange::new(
                WasiMethod::Standard(Method::POST),
                Some("/rpc/demo.v1.Items/Echo"),
            );
            (
                ex.with_header("content-type", CONTENT_TYPE_CBOR)
                    .with_header("origin", "https://app.example.test")
                    .with_body(vec![1u8; 64]),
                h,
                401,
            )
        },
        {
            let (ex, h) = MockWasiExchange::new(
                WasiMethod::Standard(Method::POST),
                Some("/rpc/demo.v1.Items/Echo"),
            );
            (
                ex.with_header("content-type", CONTENT_TYPE_CBOR)
                    .with_header("origin", "https://evil.example.test")
                    .with_body(vec![1u8; 64]),
                h,
                403,
            )
        },
        {
            let (ex, h) =
                MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/not-rpc/missing"));
            (ex.with_body(vec![1u8; 64]), h, 404)
        },
        {
            let (ex, h) = MockWasiExchange::new(
                WasiMethod::Standard(Method::GET),
                Some("/rpc/demo.v1.Items/Create"),
            );
            (ex.with_body(vec![1u8; 64]), h, 405)
        },
        {
            let (ex, h) = MockWasiExchange::new(
                WasiMethod::Standard(Method::POST),
                Some("/rpc/demo.v1.Items/Echo"),
            );
            (
                ex.with_header("content-type", "text/plain")
                    .with_header("authorization", "Bearer secret-bearer")
                    .with_body(vec![1u8; 64]),
                h,
                415,
            )
        },
        {
            let (ex, h) = MockWasiExchange::new(
                WasiMethod::Standard(Method::OPTIONS),
                Some("/rpc/demo.v1.Items/Echo"),
            );
            (
                ex.with_header("origin", "https://app.example.test")
                    .with_header("access-control-request-method", "POST")
                    .with_body(vec![1u8; 64]),
                h,
                204,
            )
        },
    ];

    for (ex, handle, expected_status) in cases {
        handle_exchange(&server, ex, cfg).unwrap();
        let r = handle.report();
        assert_clean(&r);
        assert_eq!(r.status, Some(expected_status));
        assert!(
            !r.body_consumed,
            "status {expected_status} must NEVER consume incoming body"
        );
    }
}

#[test]
fn duplicate_security_headers_fail_closed_via_header_append() {
    let server = build_server(1024);
    let cfg = WasiHttpConfig::new();

    // 1. Duplicate Authorization -> 403
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer wrong")
        .with_header("authorization", "Bearer secret-bearer");
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(403));
    assert!(!r.body_consumed);

    // 2. Duplicate Origin -> 403
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://evil.example.test")
        .with_header("origin", "https://app.example.test")
        .with_header("cookie", "nv_session=valid-cookie");
    handle_exchange(&server, ex, cfg).unwrap();
    assert_eq!(h.report().status, Some(403));

    // 3. Duplicate Sec-Fetch-Site -> 403
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "cross-site")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nv_session=valid-cookie");
    handle_exchange(&server, ex, cfg).unwrap();
    assert_eq!(h.report().status, Some(403));

    // 4. Duplicate Content-Type -> 415
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", "text/plain")
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer");
    handle_exchange(&server, ex, cfg).unwrap();
    assert_eq!(h.report().status, Some(415));

    // 5. Duplicate Cookie across two Cookie headers (cookie tossing) -> 401
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nv_session=attacker-cookie")
        .with_header("cookie", "nv_session=valid-cookie");
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(401));
    assert!(!r.body_consumed);
}

#[test]
fn header_limits_uri_forms_options_asterisk_and_malformed_metadata() {
    let server = build_server(1024);
    let body = encode_cbor(&"ok".to_owned());

    // Exact max_header_count = 2 passes; +1 -> 431.
    let (ex, h_ok) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone()),
        WasiHttpConfig::new().with_max_header_count(2),
    )
    .unwrap();
    assert_eq!(h_ok.report().status, Some(200));

    let (ex, h_cnt) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_header("x-extra", "1")
            .with_body(body.clone()),
        WasiHttpConfig::new().with_max_header_count(2),
    )
    .unwrap();
    let r = h_cnt.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(431));
    assert!(!r.body_consumed);

    // Exact max_header_bytes passes; -1 -> 431.
    let exact_bytes = "content-type".len()
        + CONTENT_TYPE_CBOR.len()
        + "authorization".len()
        + "Bearer secret-bearer".len();
    let (ex, h_bytes_ok) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body.clone()),
        WasiHttpConfig::new().with_max_header_bytes(exact_bytes),
    )
    .unwrap();
    assert_eq!(h_bytes_ok.report().status, Some(200));

    let (ex, h_bytes_over) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(body),
        WasiHttpConfig::new().with_max_header_bytes(exact_bytes - 1),
    )
    .unwrap();
    assert_eq!(h_bytes_over.report().status, Some(431));

    // RFC 9110 `OPTIONS *` with scheme + authority present translates cleanly (not 400!), yielding 404.
    let (ex, h_star) =
        MockWasiExchange::new(WasiMethod::Standard(Method::OPTIONS), Some("*"));
    let ex = ex
        .with_scheme(Some(WasiScheme::Https))
        .with_authority(Some("edge.example.test"));
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    let r = h_star.report();
    assert_clean(&r);
    assert_eq!(
        r.status,
        Some(404),
        "OPTIONS * with scheme+authority must translate as valid asterisk-form URI (404, not 400)"
    );
    assert!(!r.body_consumed);

    // `path_with_query: None` defaults to `/` -> 404 (not 400).
    let (ex, h_none) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), None::<String>);
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    let r = h_none.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(404));

    // UriTooLong -> 400 Bad Request.
    let (ex, h_long) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(&server, ex, WasiHttpConfig::new().with_max_uri_bytes(16)).unwrap();
    assert_eq!(h_long.report().status, Some(400));

    // InvalidAuthority -> 400 Bad Request.
    let (ex, h_auth) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_authority(Some("bad authority with spaces")),
        WasiHttpConfig::new(),
    )
    .unwrap();
    assert_eq!(h_auth.report().status, Some(400));

    // Malformed method / header name / header value / relative URI / scheme -> 400 Bad Request.
    let (ex, h_meth) = MockWasiExchange::new(
        WasiMethod::Other("BAD METHOD\r\n".to_owned()),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    assert_eq!(h_meth.report().status, Some(400));

    let (ex, h_name) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_header("bad header name", "val"),
        WasiHttpConfig::new(),
    )
    .unwrap();
    assert_eq!(h_name.report().status, Some(400));

    let (ex, h_val) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_header("x-test", b"bad\r\nvalue".to_vec()),
        WasiHttpConfig::new(),
    )
    .unwrap();
    assert_eq!(h_val.report().status, Some(400));

    let (ex, h_uri) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("relative-no-slash"),
    );
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    assert_eq!(h_uri.report().status, Some(400));

    let (ex, h_scheme) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(
        &server,
        ex.with_scheme(Some(WasiScheme::Other("bad scheme!".to_owned()))),
        WasiHttpConfig::new(),
    )
    .unwrap();
    assert_eq!(h_scheme.report().status, Some(400));
}

#[test]
fn max_body_bytes_exact_and_plus_one_with_cors_headers_and_streaming_chunks() {
    let payload_str = "exact-boundary-payload".to_owned();
    let encoded = encode_cbor(&payload_str);
    let exact_limit = encoded.len();

    let server = build_server(exact_limit);
    let cfg = WasiHttpConfig::new().with_read_chunk_bytes(4);

    // 1. Exact `max_body_bytes` across multiple suspended chunks succeeds (and reuses first chunk buffer).
    let mut steps = Vec::new();
    for (idx, chunk) in encoded.chunks(5).enumerate() {
        if idx > 0 {
            steps.push(MockReadStep::Pending { polls: 1 });
        }
        steps.push(MockReadStep::Chunk(chunk.to_vec()));
    }
    let (ex, h_ok) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body_steps(steps);
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_ok.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(200));
    assert!(rep.body_consumed);
    assert!(rep.incoming_body_finished);
    assert_eq!(
        decode_cbor::<String>(&rep.body),
        format!("bearer-user:{payload_str}")
    );

    // 2. `max_body_bytes + 1` aborts immediately with 413 + CORS headers and clean drop order.
    let mut oversized = encoded.clone();
    oversized.push(0x00);
    let (ex, h_413) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body_steps([
            MockReadStep::Chunk(oversized[..exact_limit].to_vec()),
            MockReadStep::Pending { polls: 1 },
            MockReadStep::Chunk(vec![0x00]),
            MockReadStep::Error("must not read past limit+1".to_owned()),
        ]);
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_413.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(413));
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );
    assert_eq!(
        rep.header_values(HEADER_ERROR_KIND),
        vec![ERROR_KIND_PROTOCOL.as_bytes()]
    );

    // 3. StreamError::LastOperationFailed -> fixed client-safe 400 (no host debug leak) + CORS.
    let (ex, h_err) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body_steps([
            MockReadStep::Chunk(vec![0x64]),
            MockReadStep::Error("internal host socket fd=17 secret".to_owned()),
        ]);
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_err.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(400));
    assert!(
        !core::str::from_utf8(&rep.body)
            .unwrap()
            .contains("socket fd=17"),
        "400 body must not leak internal host stream debug string"
    );
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );
}

#[test]
fn large_response_over_64kib_chunks_safely_and_duplicate_outgoing_headers_preserved() {
    let server = build_server(1024 * 1024);
    let payload_len = 96 * 1024u32;
    let req_body = encode_cbor(&payload_len);

    for budget in [1024usize, 4096usize] {
        let (ex, handle) = MockWasiExchange::new(
            WasiMethod::Standard(Method::POST),
            Some("/rpc/demo.v1.Items/BigBlob"),
        );
        let ex = ex
            .with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("authorization", "Bearer secret-bearer")
            .with_body(req_body.clone())
            .with_write_budget(budget, 1, 1);

        handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();

        let rep = handle.report();
        assert_clean(&rep);
        assert_eq!(rep.status, Some(200));
        assert!(rep.write_calls >= (payload_len as usize) / budget);
        assert_eq!(rep.flush_calls, 1);
        assert!(rep.outgoing_finished);

        let decoded: minicbor::bytes::ByteVec = decode_cbor(&rep.body);
        assert_eq!(decoded.len(), payload_len as usize);
        assert!(decoded
            .iter()
            .enumerate()
            .all(|(i, &b)| b == (i % 251) as u8));
    }

    // Duplicate outgoing headers (e.g. multiple Set-Cookie) are preserved via Fields::append.
    let (mut ex, handle) = MockWasiExchange::new(WasiMethod::Standard(Method::GET), Some("/"));
    let out = ex.take_response_outparam().unwrap();
    let mut resp = Response::builder()
        .status(StatusCode::OK)
        .body(Bytes::from_static(b"ok"))
        .unwrap();
    resp.headers_mut()
        .append(SET_COOKIE, HeaderValue::from_static("a=1; HttpOnly"));
    resp.headers_mut()
        .append(SET_COOKIE, HeaderValue::from_static("b=2; HttpOnly"));

    block_on(emit_response_async(ResponseOutparamGuard::new(out), &ex, resp))
        .unwrap()
        .unwrap();
    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(
        rep.header_values("set-cookie"),
        vec![b"a=1; HttpOnly".as_slice(), b"b=2; HttpOnly".as_slice()]
    );
}

#[test]
fn form_route_0js_post_redirect_and_validation_error() {
    let server = build_server(1024 * 1024);
    let cfg = WasiHttpConfig::new();

    // 1. Valid form POST -> 303 See Other + Location: /items
    let (ex, h_ok) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/items/create"));
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_FORM_URLENCODED)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nv_session=valid-cookie")
        .with_body(b"title=WASI+Form+Item".to_vec());
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_ok.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(303));
    assert_eq!(rep.header_values("location"), vec![b"/items".as_slice()]);
    assert!(rep.body.is_empty());

    // 2. Invalid form POST -> 422 + Nv-Error-Kind: form-validation
    let (ex, h_err) =
        MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/items/create"));
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_FORM_URLENCODED)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nv_session=valid-cookie")
        .with_body(b"title=   ".to_vec());
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_err.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(422));
    assert_eq!(
        rep.header_values(HEADER_ERROR_KIND),
        vec![ERROR_KIND_FORM_VALIDATION.as_bytes()]
    );
}
