//! Comprehensive edge-case integration test suite for `nve-http-wasip2` using `MockWasiExchange`.

#![cfg(not(target_arch = "wasm32"))]

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use core::time::Duration;
use std::sync::{Arc, Mutex};

use http::Method;
use nve_http_wasip2::testing::{MockClock, MockExchangeReport, MockReadStep, MockWasiExchange};
use nve_http_wasip2::{
    block_on, handle_exchange, handle_exchange_async, wait_either_pollable, wait_pollable,
    ExecutorError, PollRace, Pollable, ResponseOutparamGuard, WasiHttpConfig, WasiHttpExchange,
    WasiIncomingBody, WasiMethod, WasiOutgoingBody, WasiOutgoingResponse, WasiOutputStream,
    WasiScheme,
};
use nve_rpc::{
    decode_protocol_error_json, parse_invalidate_header, procedures, BoxFuture, CborCodec,
    DomainStatus, FieldErrors, FormDecode, FormPairs, InvalidateParse, RpcCodec, RpcStatus, Tag64,
    CONTENT_TYPE_CBOR, CONTENT_TYPE_FORM_URLENCODED, ERROR_KIND_DOMAIN,
    ERROR_KIND_FORM_VALIDATION, ERROR_KIND_PROTOCOL, HEADER_ERROR_KIND, HEADER_INVALIDATE,
};
use nve_server::{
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
    query StalledProc = "demo.v1.Items/Stalled" (u32) -> u32, DemoError;
    query AsyncPollableProc = "demo.v1.Items/AsyncPoll" (u32) -> u32, DemoError;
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
struct DemoAuth {
    stall: bool,
}

impl AuthResolver<DemoState, DemoUser> for DemoAuth {
    fn resolve<'a>(
        &'a self,
        _state: &'a DemoState,
        headers: &'a http::HeaderMap,
    ) -> BoxFuture<'a, Result<DemoUser, AuthError>> {
        let stall = self.stall;
        let cred = extract_credential(headers, "nve_session").to_owned_cred();
        Box::pin(async move {
            if stall {
                core::future::pending::<()>().await;
            }
            match cred {
                OwnedCred::Bearer(t) if t == "secret-bearer" => Ok(DemoUser {
                    name: "bearer-user".to_owned(),
                }),
                OwnedCred::Cookie(c) if c == "valid-cookie" => Ok(DemoUser {
                    name: "cookie-user".to_owned(),
                }),
                _ => Err(AuthError::unauthenticated("missing or invalid credential")),
            }
        })
    }
}

enum OwnedCred {
    Bearer(String),
    Cookie(String),
    None,
}

trait CredExt {
    fn to_owned_cred(self) -> OwnedCred;
}

impl CredExt for AuthCredential<'_> {
    fn to_owned_cred(self) -> OwnedCred {
        match self {
            AuthCredential::Bearer(s) => OwnedCred::Bearer(s.to_owned()),
            AuthCredential::Cookie(s) => OwnedCred::Cookie(s.to_owned()),
            AuthCredential::None => OwnedCred::None,
        }
    }
}

fn build_server(max_body_bytes: usize, stall_auth: bool) -> Server<DemoState, DemoUser, DemoAuth> {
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
    reg.register::<StalledProc, _, _>(|_cx: Cx<DemoState, DemoUser>, _v: u32| async move {
        core::future::pending::<()>().await;
        Ok(0)
    });
    reg.register::<AsyncPollableProc, _, _>(|_cx: Cx<DemoState, DemoUser>, v: u32| async move {
        wait_pollable(Pollable::after_polls(3)).await;
        Ok(v.wrapping_mul(2))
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
        DemoAuth { stall: stall_auth },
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
    let server = build_server(1024 * 1024, false);
    let cfg = WasiHttpConfig::new();

    // 1. CBOR query over Bearer auth.
    let req_body = encode_cbor(&"hello-edge".to_owned());
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(req_body);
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
    let out: String = decode_cbor(&rep.body);
    assert_eq!(out, "bearer-user:hello-edge");

    // 2. CBOR action emitting Nve-Invalidate tags.
    let create_body = encode_cbor(&CreateItemInput {
        title: "Ship WASI P2".to_owned(),
    });
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Create"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nve_session=valid-cookie")
        .with_body(create_body);
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(200));
    let inv = rep.header_values(HEADER_INVALIDATE);
    assert_eq!(inv.len(), 1);
    let inv_str = core::str::from_utf8(inv[0]).unwrap();
    let mut tags = Vec::new();
    let parsed = parse_invalidate_header(inv_str, &mut tags).unwrap();
    assert_eq!(parsed, InvalidateParse::Tags);
    assert!(tags.contains(&TAG_ITEMS));
    assert!(tags.contains(&TAG_ITEM_42));

    // 3. Wildcard `*` invalidation.
    let flush_body = encode_cbor(&1u32);
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/FlushAll"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(flush_body);
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(200));
    let inv = rep.header_values(HEADER_INVALIDATE);
    assert_eq!(inv, vec![b"*".as_slice()]);
}

#[test]
fn domain_error_and_nested_rpc_routing() {
    let server = build_server(1024 * 1024, false);
    let body = encode_cbor(&99u64);
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/demo.v1.Items/FailMissing"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body);
    handle_exchange(&server, ex, WasiHttpConfig::nested()).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(404));
    assert_eq!(
        rep.header_values(HEADER_ERROR_KIND),
        vec![ERROR_KIND_DOMAIN.as_bytes()]
    );
    let err: DemoError = decode_cbor(&rep.body);
    assert_eq!(err, DemoError::Missing(99));
}

#[test]
fn preflight_rejections_and_options_never_consume_body() {
    let server = build_server(1024, false);
    let cfg = WasiHttpConfig::new();

    // 401 Unauthenticated
    let (ex, h401) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_body(vec![1u8; 64]);
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h401.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(401));
    assert!(!r.body_consumed, "401 must NEVER consume incoming body");

    // 403 Forbidden (untrusted Origin)
    let (ex, h403) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://evil.example.test")
        .with_body(vec![1u8; 64]);
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h403.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(403));
    assert!(!r.body_consumed, "403 must NEVER consume incoming body");

    // 404 Not Found (unknown route)
    let (ex, h404) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/not-rpc/missing"),
    );
    let ex = ex.with_body(vec![1u8; 64]);
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h404.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(404));
    assert!(!r.body_consumed, "404 must NEVER consume incoming body");

    // 405 Method Not Allowed (GET on RPC route)
    let (ex, h405) = MockWasiExchange::new(
        WasiMethod::Standard(Method::GET),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex.with_body(vec![1u8; 64]);
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h405.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(405));
    assert!(!r.body_consumed, "405 must NEVER consume incoming body");

    // 415 Unsupported Media Type
    let (ex, h415) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", "text/plain")
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(vec![1u8; 64]);
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h415.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(415));
    assert!(!r.body_consumed, "415 must NEVER consume incoming body");

    // 204 OPTIONS CORS preflight
    let (ex, hopt) = MockWasiExchange::new(
        WasiMethod::Standard(Method::OPTIONS),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("origin", "https://app.example.test")
        .with_header("access-control-request-method", "POST")
        .with_body(vec![1u8; 64]);
    handle_exchange(&server, ex, cfg).unwrap();
    let r = hopt.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(204));
    assert!(r.body.is_empty());
    assert!(
        !r.body_consumed,
        "OPTIONS preflight must NEVER consume incoming body"
    );
    assert_eq!(
        r.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );
}

#[test]
fn duplicate_security_headers_fail_closed_via_header_append() {
    let server = build_server(1024, false);
    let cfg = WasiHttpConfig::new();

    // 1. Duplicate Authorization fails closed (403) instead of last-wins.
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

    // 2. Duplicate Origin fails closed (403).
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://evil.example.test")
        .with_header("origin", "https://app.example.test")
        .with_header("cookie", "nve_session=valid-cookie");
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(403));
    assert!(!r.body_consumed);

    // 3. Duplicate Sec-Fetch-Site fails closed (403).
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "cross-site")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nve_session=valid-cookie");
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(403));
    assert!(!r.body_consumed);

    // 4. Duplicate Content-Type fails closed (415).
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", "text/plain")
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer");
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(415));
    assert!(!r.body_consumed);

    // 5. Duplicate named Cookie across two Cookie headers (cookie tossing) fails closed (401).
    let (ex, h) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nve_session=attacker-cookie")
        .with_header("cookie", "nve_session=valid-cookie");
    handle_exchange(&server, ex, cfg).unwrap();
    let r = h.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(401));
    assert!(!r.body_consumed);
}

#[test]
fn header_count_byte_limits_and_malformed_request_metadata() {
    let server = build_server(1024, false);

    // Exact max_header_count = 2 passes.
    let body = encode_cbor(&"ok".to_owned());
    let (ex, h_ok) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body.clone());
    handle_exchange(&server, ex, WasiHttpConfig::new().with_max_header_count(2)).unwrap();
    let r = h_ok.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(200));

    // max_header_count + 1 -> 431, body never consumed.
    let (ex, h_cnt) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_header("x-extra", "1")
        .with_body(body.clone());
    handle_exchange(&server, ex, WasiHttpConfig::new().with_max_header_count(2)).unwrap();
    let r = h_cnt.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(431));
    assert!(!r.body_consumed);

    // Exact max_header_bytes passes; max_header_bytes - 1 -> 431.
    let exact_bytes = "content-type".len()
        + CONTENT_TYPE_CBOR.len()
        + "authorization".len()
        + "Bearer secret-bearer".len();
    let (ex, h_bytes_ok) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body.clone());
    handle_exchange(
        &server,
        ex,
        WasiHttpConfig::new().with_max_header_bytes(exact_bytes),
    )
    .unwrap();
    assert_eq!(h_bytes_ok.report().status, Some(200));

    let (ex, h_bytes_over) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body);
    handle_exchange(
        &server,
        ex,
        WasiHttpConfig::new().with_max_header_bytes(exact_bytes - 1),
    )
    .unwrap();
    let r = h_bytes_over.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(431));
    assert!(!r.body_consumed);

    // Malformed method -> 400 Bad Request, body never consumed.
    let (ex, h_meth) = MockWasiExchange::new(
        WasiMethod::Other("BAD METHOD\r\n".to_owned()),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    let r = h_meth.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(400));
    assert!(!r.body_consumed);

    // Malformed header name -> 400 Bad Request.
    let (ex, h_name) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex.with_header("bad header name", "val");
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    let r = h_name.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(400));
    assert!(!r.body_consumed);

    // Malformed header value (CRLF injection) -> 400 Bad Request.
    let (ex, h_val) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex.with_header("x-test", b"bad\r\nvalue".to_vec());
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    let r = h_val.report();
    assert_clean(&r);
    assert_eq!(r.status, Some(400));
    assert!(!r.body_consumed);

    // Malformed URI / scheme / authority -> 400 Bad Request.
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
    let ex = ex.with_scheme(Some(WasiScheme::Other("bad scheme!".to_owned())));
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    assert_eq!(h_scheme.report().status, Some(400));
}

#[test]
fn max_body_bytes_exact_and_plus_one_with_cors_headers_and_streaming_chunks() {
    let payload_str = "exact-boundary-payload".to_owned();
    let encoded = encode_cbor(&payload_str);
    let exact_limit = encoded.len();

    let server = build_server(exact_limit, false);
    let cfg = WasiHttpConfig::new().with_read_chunk_bytes(4);

    // 1. Exact `max_body_bytes` delivered across multiple suspended chunks succeeds.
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
    let decoded: String = decode_cbor(&rep.body);
    assert_eq!(decoded, format!("bearer-user:{payload_str}"));

    // 2. `max_body_bytes + 1` aborts immediately with 413 + CORS headers and clean resource drop order.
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
            // Must never be reached after 413 abort:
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

    // 3. StreamError::LastOperationFailed -> 400 + CORS headers + clean drop order.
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
            MockReadStep::Error("upstream reset".to_owned()),
        ]);
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_err.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(400));
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );
}

#[test]
fn incoming_body_timeout_returns_408_with_cors_and_clean_resource_drops() {
    let server = build_server(1024 * 1024, false);
    let cfg = WasiHttpConfig::new().with_body_read_timeout(Some(Duration::from_millis(50)));

    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("origin", "https://app.example.test")
        .with_header("authorization", "Bearer secret-bearer")
        .with_clock(MockClock::new(10_000).with_timer_polls(2))
        .with_body_steps([MockReadStep::Pending { polls: usize::MAX }]);
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(408));
    assert_eq!(
        rep.header_values("access-control-allow-origin"),
        vec![b"https://app.example.test".as_slice()]
    );
    let (code, _msg) = decode_protocol_error_json(408, &rep.body);
    assert_eq!(code, RpcStatus::RequestTimeout);
}

#[test]
fn large_response_over_64kib_chunks_safely_across_1kib_and_4kib_write_budgets() {
    let server = build_server(1024 * 1024, false);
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
        assert!(
            rep.write_calls >= (payload_len as usize) / budget,
            "expected chunked writes for budget {budget}, got {}",
            rep.write_calls
        );
        assert_eq!(rep.flush_calls, 1);
        assert!(rep.outgoing_finished);

        let decoded: minicbor::bytes::ByteVec = decode_cbor(&rep.body);
        assert_eq!(decoded.len(), payload_len as usize);
        assert!(decoded
            .iter()
            .enumerate()
            .all(|(i, &b)| b == (i % 251) as u8));
    }
}

#[test]
fn form_route_0js_post_redirect_and_validation_error() {
    let server = build_server(1024 * 1024, false);
    let cfg = WasiHttpConfig::new();

    // 1. Valid form POST -> 303 See Other + Location: /items
    let (ex, h_ok) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/items/create"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_FORM_URLENCODED)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nve_session=valid-cookie")
        .with_body(b"title=WASI+Form+Item".to_vec());
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_ok.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(303));
    assert_eq!(rep.header_values("location"), vec![b"/items".as_slice()]);
    assert!(rep.body.is_empty());

    // 2. Invalid form POST -> 422 + Nve-Error-Kind: form-validation
    let (ex, h_err) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/items/create"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_FORM_URLENCODED)
        .with_header("origin", "https://app.example.test")
        .with_header("sec-fetch-site", "same-origin")
        .with_header("cookie", "nve_session=valid-cookie")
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

#[test]
fn stalled_handler_and_stalled_auth_fail_closed_with_http_500() {
    let cfg = WasiHttpConfig::new();

    // 1. Stalled RPC procedure future -> HTTP 500 JSON protocol error via ResponseOutparam.
    let server = build_server(1024 * 1024, false);
    let body = encode_cbor(&1u32);
    let (ex, h_proc) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Stalled"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body.clone());
    handle_exchange(&server, ex, cfg).unwrap();

    let rep = h_proc.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(500));
    assert_eq!(
        rep.header_values(HEADER_ERROR_KIND),
        vec![ERROR_KIND_PROTOCOL.as_bytes()]
    );
    let (code, msg) = decode_protocol_error_json(500, &rep.body);
    assert_eq!(code, RpcStatus::Internal);
    assert!(
        msg.contains("stalled"),
        "expected stall message, got: {msg}"
    );

    // 2. Stalled AuthResolver future -> HTTP 500 and body never consumed.
    let stalled_auth_server = build_server(1024 * 1024, true);
    let (ex, h_auth) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/Echo"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body);
    handle_exchange(&stalled_auth_server, ex, cfg).unwrap();

    let rep = h_auth.report();
    assert_clean(&rep);
    assert_eq!(rep.status, Some(500));
    assert!(!rep.body_consumed);
}

struct YieldOnce(bool);
impl Future for YieldOnce {
    type Output = usize;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.0 {
            Poll::Ready(7)
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

struct SpinSelfWake;
impl Future for SpinSelfWake {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

#[test]
fn executor_ready_suspended_race_reentrant_and_external_async_paths() {
    // 1. Ready-on-first-poll.
    assert_eq!(block_on(async { 123u32 }), Ok(123));

    // 2. Suspended on Pollable (direct + inside RPC procedure).
    let out = block_on(async {
        wait_pollable(Pollable::after_polls(2)).await;
        let r1 = wait_either_pollable(Pollable::after_polls(1), Pollable::after_polls(4)).await;
        let r2 = wait_either_pollable(Pollable::after_polls(5), Pollable::after_polls(2)).await;
        let r3 = wait_either_pollable(Pollable::after_polls(3), Pollable::after_polls(3)).await;
        (r1, r2, r3)
    })
    .unwrap();
    assert_eq!(out, (PollRace::First, PollRace::Second, PollRace::Both));

    // 3. RPC handler awaiting `wait_pollable`.
    let server = build_server(1024 * 1024, false);
    let body = encode_cbor(&21u32);
    let (ex, handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/AsyncPoll"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body.clone());
    handle_exchange(&server, ex, WasiHttpConfig::new()).unwrap();
    let rep = handle.report();
    assert_clean(&rep);
    assert_eq!(decode_cbor::<u32>(&rep.body), 42);

    // 4. Same-thread self-wake succeeds; infinite self-wake fails closed; stalled future fails closed.
    assert_eq!(block_on(YieldOnce(false)), Ok(7));
    assert_eq!(block_on(SpinSelfWake), Err(ExecutorError::StalledFuture));
    assert_eq!(
        block_on(core::future::pending::<()>()),
        Err(ExecutorError::StalledFuture)
    );
    assert_eq!(
        block_on(async {
            wait_pollable(Pollable::never()).await;
        }),
        Err(ExecutorError::StalledFuture)
    );

    // 5. Re-entrant `block_on` fails closed without corrupting outer reactor.
    let nested = block_on(async { block_on(async { 1u8 }) }).unwrap();
    assert_eq!(nested, Err(ExecutorError::ReentrantBlockOn));

    // 6. External executor calling `handle_exchange_async` directly (without our `block_on`).
    let (ex, ext_handle) = MockWasiExchange::new(
        WasiMethod::Standard(Method::POST),
        Some("/rpc/demo.v1.Items/AsyncPoll"),
    );
    let ex = ex
        .with_header("content-type", CONTENT_TYPE_CBOR)
        .with_header("authorization", "Bearer secret-bearer")
        .with_body(body)
        .with_write_budget(16, 1, 1);

    let mut fut = Box::pin(handle_exchange_async(&server, ex, WasiHttpConfig::new()));
    let waker = core::task::Waker::noop();
    let mut cx = Context::from_waker(waker);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(Ok(())) => {}
        other => panic!("expected external executor Ready(Ok(())), got {other:?}"),
    }
    let rep = ext_handle.report();
    assert_clean(&rep);
    assert_eq!(decode_cbor::<u32>(&rep.body), 42);
}

#[test]
fn mock_exchange_positive_probes_detect_wasi_violations_and_guard_drop() {
    // 1. Dropping ResponseOutparamGuard unset emits internal error exactly once.
    let (mut ex, h_drop) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    {
        let out = ex.take_response_outparam().unwrap();
        let _guard = ResponseOutparamGuard::new(out);
    }
    let rep = h_drop.report();
    assert_eq!(rep.response_set_count, 1);
    assert!(rep.response_internal_error.is_some());

    // 2. Writing outgoing body BEFORE ResponseOutparam::set is caught by MockExchangeReport.
    let (mut ex, h_order) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    let out = ex.take_response_outparam().unwrap();
    let resp = ex.new_outgoing_response(ex.new_fields());
    let body = resp.body().unwrap();
    let stream = body.write().unwrap();
    let _ = stream.write(b"premature");
    let _ = body.finish();
    drop(stream);
    let guard = ResponseOutparamGuard::new(out);
    guard.set_ok(resp);
    let violations = h_order.report().invariant_violations();
    assert!(
        violations.iter().any(|v| v.contains("BEFORE writing")),
        "expected set-before-write violation, got {violations:?}"
    );
    assert!(
        violations.iter().any(|v| v.contains("child OutputStream")),
        "expected drop-before-finish violation, got {violations:?}"
    );

    // 3. Dropping IncomingBody before InputStream is caught by MockExchangeReport.
    let (mut ex, h_in) = MockWasiExchange::new(WasiMethod::Standard(Method::POST), Some("/"));
    let in_body = ex.consume_body().unwrap();
    let in_stream = in_body.stream().unwrap();
    in_body.finish();
    drop(in_stream);
    let violations = h_in.report().invariant_violations();
    assert!(
        violations.iter().any(|v| v.contains("child InputStream")),
        "expected incoming drop-before-finish violation, got {violations:?}"
    );
}
