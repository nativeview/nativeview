//! Tests for `Server::execute_raw_rpc` (binary sans-HTTP seam) and
//! `ServerConfig::invalidation_hook` across HTTP, Form, and `DirectTransport` action commits.

use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_TYPE};
use http::{HeaderMap, HeaderValue, Method, Request};
use nativeview_rpc::{
    call, encode_args, CborCodec, ProcId, Procedure, ReplyKind, RpcStatus, Tag64,
    CONTENT_TYPE_CBOR, CONTENT_TYPE_FORM_URLENCODED,
};
use nativeview_server::{
    CsrfPolicy, Cx, DirectTransport, FormRoute, RpcRegistry, Server, ServerConfig,
};

use crate::{block_on, BulkTouch, DemoAuth, DemoErr, Ping, Rename, RenameReq, RenameRes};

type HookLog = Arc<Mutex<Vec<(Vec<Tag64>, bool)>>>;

fn build_hooked_server(events: HookLog) -> Server<(), String, DemoAuth> {
    let mut reg = RpcRegistry::<(), String>::builder();
    reg.register::<Ping, _, _>(|_cx: Cx<(), String>, n: u64| async move {
        if n == 0 {
            Err(DemoErr::NotFound)
        } else if n == 999 {
            Err(DemoErr::BadStatusOk)
        } else {
            Ok(n + 1)
        }
    });
    reg.register_with_form::<Rename, _, _>(|cx: Cx<(), String>, req: RenameReq| async move {
        Ok(RenameRes {
            id: req.id,
            title: req.title,
            actor: cx.principal,
        })
    });
    reg.register::<BulkTouch, _, _>(|cx: Cx<(), String>, count: u64| async move {
        if count == 0 {
            cx.invalidate_all();
        } else {
            cx.invalidate_many((0..count).map(|i| Tag64::keyed("bulk", i)));
        }
        Ok(count)
    });
    let cfg = ServerConfig {
        max_body_bytes: 512,
        max_form_fields: 16,
        ..ServerConfig::default()
    }
    .with_form_route::<Rename>("/forms/rename", "/issues/7")
    .with_invalidation_hook(Arc::new(move |tags: &[Tag64], all: bool| {
        events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((tags.to_vec(), all));
    }));
    Server::new(
        (),
        reg.build(),
        DemoAuth,
        CsrfPolicy::allow_origins(["https://app.example.com"]),
        cfg,
    )
}

fn bearer_headers() -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer native-token"));
    h
}

#[test]
fn execute_raw_rpc_returns_binary_reply_and_sink_without_firing_hook() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let server = build_hooked_server(Arc::clone(&events));
    let codec = CborCodec::default();

    // 1. Query succeeds with no TagSink.
    let args = encode_args::<Ping, _>(&codec, &41).expect("encode ping");
    let (reply, sink) = block_on(server.execute_raw_rpc(Ping::ID, bearer_headers(), args));
    assert_eq!(reply.http_status, 200);
    assert_eq!(reply.kind, ReplyKind::Ok);
    assert!(reply.invalidated_tags.is_empty());
    assert!(!reply.invalidate_all);
    assert!(sink.is_none());

    // 2. Action returns raw Tag64s + Some(TagSink) and does NOT fire invalidation_hook.
    let req = RenameReq {
        id: 7,
        title: "Fixed".to_owned(),
    };
    let args = encode_args::<Rename, _>(&codec, &req).expect("encode rename");
    let (reply, sink) = block_on(server.execute_raw_rpc(Rename::ID, bearer_headers(), args));
    assert_eq!(reply.http_status, 200);
    assert_eq!(reply.kind, ReplyKind::Ok);
    let expected = vec![Tag64::of("issues.list"), Tag64::keyed("issue", 7)];
    assert_eq!(reply.invalidated_tags, expected);
    assert!(!reply.invalidate_all);
    let sink = sink.expect("action must return TagSink");
    assert_eq!(sink.as_slice(), expected.as_slice());
    assert!(
        events.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
        "execute_raw_rpc must not invoke invalidation_hook (callers exclude originating session)"
    );

    // 3. Wildcard action sets invalidate_all and overflow_all on sink.
    let args = encode_args::<BulkTouch, _>(&codec, &0).expect("encode bulk");
    let (reply, sink) = block_on(server.execute_raw_rpc(BulkTouch::ID, bearer_headers(), args));
    assert_eq!(reply.http_status, 200);
    assert!(reply.invalidate_all);
    assert!(reply.invalidated_tags.is_empty());
    assert!(sink.expect("wildcard sink").is_overflow_all());

    // 4. Domain error clamps invalid RpcStatus::Ok to 422.
    let args = encode_args::<Ping, _>(&codec, &999).expect("encode bad status");
    let (reply, sink) = block_on(server.execute_raw_rpc(Ping::ID, bearer_headers(), args));
    assert_eq!(reply.http_status, 422);
    assert_eq!(reply.kind, ReplyKind::Domain);
    assert!(sink.is_none());

    // 5. Unknown ProcId -> 404, oversized -> 413, missing auth -> 401.
    let (not_found, _) = block_on(server.execute_raw_rpc(
        ProcId::of("demo.v1.Missing/Op"),
        bearer_headers(),
        Bytes::new(),
    ));
    assert_eq!(not_found.http_status, RpcStatus::NotFound.http_status());
    assert_eq!(not_found.kind, ReplyKind::Protocol);

    let (too_big, _) =
        block_on(server.execute_raw_rpc(Ping::ID, bearer_headers(), Bytes::from(vec![0u8; 600])));
    assert_eq!(too_big.http_status, RpcStatus::PayloadTooLarge.http_status());

    let (unauth, _) = block_on(server.execute_raw_rpc(Ping::ID, HeaderMap::new(), Bytes::new()));
    assert_eq!(unauth.http_status, RpcStatus::Unauthenticated.http_status());
}

#[test]
fn invalidation_hook_fires_on_http_form_and_direct_transport_actions() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let server = build_hooked_server(Arc::clone(&events));
    let codec = CborCodec::default();
    let expected = vec![Tag64::of("issues.list"), Tag64::keyed("issue", 7)];

    // 1. HTTP RPC Action
    let body = encode_args::<Rename, _>(
        &codec,
        &RenameReq {
            id: 7,
            title: "Via HTTP".to_owned(),
        },
    )
    .expect("encode");
    let http_req = Request::builder()
        .method(Method::POST)
        .uri("/rpc/demo.v1.Issues/Rename")
        .header(CONTENT_TYPE, CONTENT_TYPE_CBOR)
        .header(AUTHORIZATION, "Bearer native-token")
        .body(body)
        .expect("req");
    let resp = block_on(server.handle_rpc_request(http_req));
    assert_eq!(resp.status(), 200);

    // 2. Progressive HTML Form Action
    let route = FormRoute::new::<Rename>("/forms/rename", "/issues/7");
    let form_req = Request::builder()
        .method(Method::POST)
        .uri("/forms/rename")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(AUTHORIZATION, "Bearer native-token")
        .body(Bytes::from_static(b"id=7&title=Via+Form"))
        .expect("form req");
    let _ = block_on(server.execute_form_action(&route, form_req));

    // 3. Trusted DirectTransport Action
    let direct = DirectTransport::new(server.clone())
        .allow_trusted_actions(true)
        .with_bearer_token("native-token")
        .expect("bearer");
    let _ = block_on(call::<Rename>(
        &direct,
        &RenameReq {
            id: 7,
            title: "Via Direct".to_owned(),
        },
    ))
    .expect("direct call");

    // 4. Wildcard action via DirectTransport::strict_http
    let strict = DirectTransport::strict_http(server)
        .with_bearer_token("native-token")
        .expect("bearer");
    let _ = block_on(call::<BulkTouch>(&strict, &0)).expect("strict wildcard");

    let recorded = events.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(recorded.len(), 4);
    assert_eq!(recorded[0], (expected.clone(), false));
    assert_eq!(recorded[1], (expected.clone(), false));
    assert_eq!(recorded[2], (expected, false));
    assert_eq!(recorded[3], (Vec::new(), true));
}

#[test]
fn direct_transport_supports_trusted_ssr_and_strict_http_modes() {
    use crate::build_test_server;
    use http::{StatusCode, header::COOKIE};
    use nativeview_rpc::{RpcCodec, RpcError};

    let server = build_test_server();

    // SSR navigation arrives with user's Cookie + `Sec-Fetch-Site: cross-site`: trusted
    // DirectTransport succeeds on read-only Query without header spoofing, and blocks Action
    // unless `allow_trusted_actions(true)` is explicitly set!
    let ssr_transport = DirectTransport::new(server.clone())
        .with_header(COOKIE, HeaderValue::from_static("nv_session=web-cookie"))
        .with_header(
            http::header::HeaderName::from_static("sec-fetch-site"),
            HeaderValue::from_static("cross-site"),
        );
    let reply = block_on(call::<Ping>(&ssr_transport, &41)).unwrap();
    assert_eq!(reply.value, 42);

    let blocked_action = block_on(call::<Rename>(
        &ssr_transport,
        &RenameReq {
            id: 7,
            title: "Blocked".into(),
        },
    ))
    .unwrap_err();
    assert!(matches!(blocked_action, RpcError::Transport(_)));

    // Forged `RawCall` claiming `Effect::Query` for a registered Action MUST still be blocked
    // via the registry's authoritative `entry.effect`!
    let mut forged_body = Vec::new();
    CborCodec::default()
        .encode_into(
            &RenameReq {
                id: 7,
                title: "Forged".into(),
            },
            &mut forged_body,
        )
        .unwrap();
    let forged_err = block_on(nativeview_rpc::Transport::call_raw(
        &ssr_transport,
        nativeview_rpc::RawCall {
            proc_id: Rename::ID,
            name: Rename::NAME,
            effect: nativeview_rpc::Effect::Query,
            content_type: CONTENT_TYPE_CBOR,
            body: Bytes::from(forged_body),
        },
    ))
    .unwrap_err();
    assert!(forged_err.message.contains("blocks Action"));

    // Mismatched `content_type` on trusted DirectTransport MUST return 415 Unsupported Media Type
    // (parity with StrictHttp and HyperTransport).
    let wrong_ct_reply = block_on(nativeview_rpc::Transport::call_raw(
        &ssr_transport,
        nativeview_rpc::RawCall {
            proc_id: Ping::ID,
            name: Ping::NAME,
            effect: nativeview_rpc::Effect::Query,
            content_type: "application/json",
            body: Bytes::from_static(b"1"),
        },
    ))
    .unwrap();
    assert_eq!(wrong_ct_reply.http_status, StatusCode::UNSUPPORTED_MEDIA_TYPE.as_u16());
    assert_eq!(wrong_ct_reply.kind, ReplyKind::Protocol);

    // Pre-authenticated trusted transport with explicit `allow_trusted_actions(true)`.
    let principal_transport =
        DirectTransport::with_principal(server.clone(), "ssr-preauthed".to_owned())
            .allow_trusted_actions(true);
    let renamed = block_on(call::<Rename>(
        &principal_transport,
        &RenameReq {
            id: 7,
            title: "SSR".into(),
        },
    ))
    .unwrap();
    assert_eq!(renamed.value.actor, "ssr-preauthed");
    assert_eq!(
        renamed.invalidated_tags,
        vec![Tag64::of("issues.list"), Tag64::keyed("issue", 7)]
    );

    // Strict HTTP mode enforces full CSRF rules and rejects the same cross-site cookie call with 403.
    let strict_transport = DirectTransport::strict_http(server.clone())
        .with_header(COOKIE, HeaderValue::from_static("nv_session=web-cookie"))
        .with_header(
            http::header::HeaderName::from_static("sec-fetch-site"),
            HeaderValue::from_static("cross-site"),
        );
    let err = block_on(call::<Ping>(&strict_transport, &41)).unwrap_err();
    assert!(matches!(
        err,
        RpcError::Protocol {
            status: RpcStatus::PermissionDenied,
            ..
        }
    ));
}

#[test]
fn execute_raw_rpc_and_trusted_direct_enforce_duplicate_auth_and_bearer_cookie_stripping() {
    use crate::CookieFirstBuggyAuth;
    use http::header::COOKIE;
    use nativeview_rpc::RpcError;

    // 1. Duplicate Authorization fails closed (403) in execute_raw_rpc.
    let events = Arc::new(Mutex::new(Vec::new()));
    let server = build_hooked_server(Arc::clone(&events));
    let codec = CborCodec::default();
    let args = encode_args::<Ping, _>(&codec, &1).expect("encode");
    let mut dup = HeaderMap::new();
    dup.append(AUTHORIZATION, HeaderValue::from_static("Bearer native-token"));
    dup.append(AUTHORIZATION, HeaderValue::from_static("Bearer second-token"));
    let (dup_reply, sink) = block_on(server.execute_raw_rpc(Ping::ID, dup, args.clone()));
    assert_eq!(dup_reply.http_status, RpcStatus::PermissionDenied.http_status());
    assert_eq!(dup_reply.kind, ReplyKind::Protocol);
    assert!(sink.is_none());

    // 2. Bearer auth strips Cookie BEFORE AuthResolver in both execute_raw_rpc and
    //    DirectTransport::new (execute_trusted_direct), defeating CookieFirstBuggyAuth.
    let mut reg = RpcRegistry::<(), String>::builder();
    reg.register::<Ping, _, _>(|cx: Cx<(), String>, n: u64| async move {
        assert!(!cx.headers.contains_key(COOKIE), "handler must not see stripped Cookie");
        Ok(n + 1)
    });
    let cookie_server = Server::new(
        (),
        reg.build(),
        CookieFirstBuggyAuth,
        CsrfPolicy::allow_origins(["https://app.example.com"]),
        ServerConfig::default(),
    );
    let mut bearer_and_cookie = HeaderMap::new();
    bearer_and_cookie.insert(AUTHORIZATION, HeaderValue::from_static("Bearer dummy-tok"));
    bearer_and_cookie.insert(COOKIE, HeaderValue::from_static("nv_session=stolen"));

    let (raw_reply, _) =
        block_on(cookie_server.execute_raw_rpc(Ping::ID, bearer_and_cookie.clone(), args.clone()));
    assert_eq!(
        raw_reply.http_status,
        RpcStatus::Unauthenticated.http_status(),
        "execute_raw_rpc must strip Cookie before AuthResolver when Bearer is present"
    );

    let trusted = DirectTransport::new(cookie_server)
        .with_header(COOKIE, HeaderValue::from_static("nv_session=stolen"))
        .with_bearer_token("dummy-tok")
        .expect("bearer");
    let direct_err = block_on(call::<Ping>(&trusted, &1)).unwrap_err();
    assert!(
        matches!(
            direct_err,
            RpcError::Protocol {
                status: RpcStatus::Unauthenticated,
                ..
            }
        ),
        "trusted DirectTransport must strip Cookie before AuthResolver: {direct_err:?}"
    );

    // 3. With a valid Bearer resolver, Cookie is also absent from Cx::headers on both paths.
    let mut reg2 = RpcRegistry::<(), String>::builder();
    reg2.register::<Ping, _, _>(|cx: Cx<(), String>, n: u64| async move {
        assert!(!cx.headers.contains_key(COOKIE), "Cx::headers leaked Cookie");
        Ok(n + 1)
    });
    let demo_server = Server::new(
        (),
        reg2.build(),
        DemoAuth,
        CsrfPolicy::allow_origins(["https://app.example.com"]),
        ServerConfig::default(),
    );
    let mut valid_both = HeaderMap::new();
    valid_both.insert(AUTHORIZATION, HeaderValue::from_static("Bearer native-token"));
    valid_both.insert(COOKIE, HeaderValue::from_static("nv_session=web-cookie"));
    let (ok_raw, _) = block_on(demo_server.execute_raw_rpc(Ping::ID, valid_both, args));
    assert_eq!(ok_raw.http_status, 200);

    let ok_trusted = DirectTransport::new(demo_server)
        .with_header(COOKIE, HeaderValue::from_static("nv_session=web-cookie"))
        .with_bearer_token("native-token")
        .expect("bearer");
    assert_eq!(block_on(call::<Ping>(&ok_trusted, &41)).unwrap().value, 42);
}
