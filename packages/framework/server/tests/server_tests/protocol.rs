//! HTTP negotiation and request framing at the RPC dispatch boundary.
use bytes::Bytes;
use http::{Request, StatusCode, header};
use nativeview_rpc::{CONTENT_TYPE_CBOR, CONTENT_TYPE_ERROR_JSON, HEADER_ERROR_KIND};

use crate::{block_on, build_test_server};

const PING: &str = "/rpc/demo.v1.Health/Ping";

#[test]
fn accept_uses_the_most_specific_range_across_all_field_lines() {
    let server = build_test_server();
    for (first, second, status) in [
        ("*/*", "application/cbor;q=0", 406),
        ("application/*;q=0", "*/*", 406),
        ("application/cbor;Q=0.000", "application/*", 406),
        ("application/cbor;q=NaN", "text/plain", 406),
        ("application/cbor;q=1.001", "text/plain", 406),
        ("application/cbor;q=1;q=0.2", "text/plain", 406),
        ("text/html;note=\"a,application/cbor,b\"", "text/plain", 406),
        ("application/cbor;q=0.001", "application/*;q=0", 200),
        ("application/*;q=0", "application/cbor", 200),
        ("application/cbor;q=0, application/cbor;q=1", "*/*;q=0", 200),
    ] {
        let request = Request::get(format!("{PING}?q=AQ"))
            .header(header::AUTHORIZATION, "Bearer native-token")
            .header(header::ACCEPT, first)
            .header(header::ACCEPT, second)
            .body(Bytes::new())
            .unwrap();
        let response = block_on(server.handle_request(request));
        assert_eq!(response.status(), status, "{first}, {second}");
        if status == 406 {
            assert_eq!(
                response.headers()[header::CONTENT_TYPE],
                CONTENT_TYPE_ERROR_JSON
            );
            assert_eq!(response.headers()[HEADER_ERROR_KIND], "protocol");
        }
    }
}

#[test]
fn content_type_requires_one_well_formed_media_type() {
    let server = build_test_server();
    for (media, status) in [
        ("application/cbor; charset=utf-8, text/plain", 415),
        ("application/cbor; charset", 415),
        ("application/cbor; =utf-8", 415),
        ("application/cbor; charset=\"unterminated", 415),
        ("application/cbor; charset=\"utf-8\"junk", 415),
        ("application/cbor; charset=a b", 415),
        ("Application/CBOR; label=\"a, b; c\\\"d\"", 200),
        ("application/cbor; charset=utf-8", 200),
        (CONTENT_TYPE_CBOR, 200),
    ] {
        let request = Request::post(PING)
            .header(header::AUTHORIZATION, "Bearer native-token")
            .header(header::CONTENT_TYPE, media)
            .body(Bytes::from_static(&[1]))
            .unwrap();
        let response = block_on(server.handle_request(request));
        assert_eq!(response.status(), status, "{media}");
        if response.status() == StatusCode::UNSUPPORTED_MEDIA_TYPE {
            assert_eq!(response.headers()[HEADER_ERROR_KIND], "protocol");
        }
    }
}

fn post() -> http::request::Builder {
    Request::post(PING)
        .header(header::AUTHORIZATION, "Bearer native-token")
        .header(header::CONTENT_TYPE, CONTENT_TYPE_CBOR)
}

#[test]
fn declared_size_and_framing_are_checked_before_polling_the_body() {
    use nativeview_server::DispatchOptions;
    let server = build_test_server();
    for (length, status) in [
        ("513", 413),
        ("18446744073709551616000", 413),
        ("", 400),
        ("+1", 400),
        ("-1", 400),
        ("1, 2", 400),
        ("1a", 400),
    ] {
        let (parts, _) = post()
            .header(header::CONTENT_LENGTH, length)
            .body(())
            .unwrap()
            .into_parts();
        let polled = std::cell::Cell::new(false);
        let reply =
            block_on(
                server.dispatch_http(parts, DispatchOptions::default(), &mut None, async {
                    polled.set(true);
                    Ok(Bytes::from_static(&[1]))
                }),
            );
        assert_eq!(reply.status(), status, "{length}");
        assert_eq!(reply.headers()[HEADER_ERROR_KIND], "protocol");
        assert!(!polled.get());
    }
    for builder in [
        post()
            .header(header::CONTENT_LENGTH, "1")
            .header(header::CONTENT_LENGTH, "2"),
        post()
            .header(header::CONTENT_LENGTH, "1")
            .header(header::TRANSFER_ENCODING, "chunked"),
    ] {
        let response =
            block_on(server.handle_request(builder.body(Bytes::from_static(&[1])).unwrap()));
        assert_eq!(response.status(), 400);
    }
}

#[test]
fn body_size_agrees_with_content_length_on_rpc_forms_and_raw_routes() {
    use nativeview_server::{
        AnonymousAuth, CsrfPolicy, HttpRouter, RpcRegistry, Server, ServerConfig,
    };
    let server = build_test_server();
    for (length, status) in [
        ("0", 400),
        ("1", 200),
        ("0001", 200),
        ("2", 400),
        ("512", 400),
    ] {
        let request = post()
            .header(header::CONTENT_LENGTH, length)
            .body(Bytes::from_static(&[1]))
            .unwrap();
        assert_eq!(
            block_on(server.handle_rpc_request(request)).status(),
            status,
            "{length}"
        );
    }
    let request = Request::post("/forms/rename")
        .header(header::AUTHORIZATION, "Bearer native-token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::CONTENT_LENGTH, 2)
        .body(Bytes::from_static(b"id=7&title=New"))
        .unwrap();
    assert_eq!(block_on(server.handle_request(request)).status(), 400);
    let router = HttpRouter::default().route(http::Method::POST, "/raw", |r| async {
        http::Response::new(r.into_body())
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_http_router(router),
    );
    let request = Request::post("/raw")
        .header(header::CONTENT_LENGTH, "2")
        .body(Bytes::from_static(b"abc"))
        .unwrap();
    assert_eq!(block_on(server.handle_request(request)).status(), 400);
}

#[test]
fn direct_calls_validate_media_type_without_panicking_and_accept_parameters() {
    use crate::Ping;
    use nativeview_rpc::{Effect, Procedure, RawCall, Transport};
    use nativeview_server::DirectTransport;
    let server = build_test_server();
    let strict = DirectTransport::strict_http(server.clone())
        .with_bearer_token("native-token")
        .unwrap();
    let trusted = DirectTransport::with_principal(server, "user".into());
    let request = |content_type| RawCall {
        proc_id: Ping::ID,
        name: Ping::NAME,
        effect: Effect::Query,
        content_type,
        body: Bytes::from_static(&[1]),
    };
    assert!(block_on(strict.call_raw(request("application/cbor\r\n"))).is_err());
    for transport in [trusted, strict] {
        assert_eq!(
            block_on(transport.call_raw(request("Application/CBOR; charset=utf-8")))
                .unwrap()
                .http_status,
            200
        );
        assert_eq!(
            block_on(transport.call_raw(request("application/cbor;broken")))
                .unwrap()
                .http_status,
            415
        );
    }
}

#[test]
fn cors_origin_is_an_authority_and_requested_method_is_case_sensitive() {
    use nativeview_server::{
        AnonymousAuth, CorsPolicy, CsrfPolicy, RpcRegistry, Server, ServerConfig,
    };
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<crate::Ping, _, _>(|_, n| async move { Ok(n) });
    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_cors(
            CorsPolicy::allow_origins(["https://a.example/"]).with_dynamic(|origin, _| {
                let allowed = origin == "https://b.example";
                Box::pin(async move { allowed })
            }),
        ),
    );
    for (origin, method, status) in [
        ("https://a.example/", "POST", 403),
        ("https://b.example/", "POST", 403),
        ("https://a.example.evil", "POST", 403),
        ("https://a.example", "post", 403),
        ("https://a.example", "Get", 403),
        ("https://A.example:443", "POST", 204),
        ("https://b.example", "GET", 204),
    ] {
        let request = Request::builder()
            .method("OPTIONS")
            .uri(PING)
            .header(header::ORIGIN, origin)
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, method)
            .body(Bytes::new())
            .unwrap();
        let response = block_on(server.handle_request(request));
        assert_eq!(response.status(), status, "{origin} {method}");
        assert_eq!(
            response
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            status == 204
        );
    }
}

#[test]
fn malformed_payloads_return_structured_errors_with_a_single_classification() {
    use nativeview_rpc::{ReplyKind, RpcStatus, decode_protocol_error_json};
    use nativeview_server::parse_rpc_http_reply;
    let server = build_test_server();
    for body in [&[][..], &[0x18], &[1, 2], &[0xff], &[0x61, 0xff], b"{"] {
        let request = post().body(Bytes::copy_from_slice(body)).unwrap();
        let response = block_on(server.handle_request(request));
        assert_eq!(response.status(), 400, "{body:?}");
        assert_eq!(response.headers()[HEADER_ERROR_KIND], "protocol");
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            CONTENT_TYPE_ERROR_JSON
        );
        let (status, msg) = decode_protocol_error_json(400, response.body());
        assert_eq!(status, RpcStatus::InvalidArgument);
        assert!(!msg.is_empty());
    }
    let mut headers = http::HeaderMap::new();
    headers.append(HEADER_ERROR_KIND, "domain".parse().unwrap());
    headers.append(HEADER_ERROR_KIND, "protocol".parse().unwrap());
    let reply = parse_rpc_http_reply(StatusCode::BAD_REQUEST, &headers, Bytes::from_static(b"{"));
    assert_eq!(reply.kind, ReplyKind::Protocol);
    assert_eq!(
        decode_protocol_error_json(400, &reply.body).0,
        RpcStatus::InvalidArgument
    );
}

#[test]
fn bodyless_raw_responses_drop_sse_producers_and_remove_invalid_framing() {
    use nativeview_server::{
        AnonymousAuth, CsrfPolicy, HttpRouter, ResponseBody, RpcRegistry, Server, ServerConfig,
    };
    use std::sync::Arc;
    let tracker = Arc::new(());
    let owner = tracker.clone();
    let router = HttpRouter::default().route(http::Method::GET, "/events", move |_| {
        let held = owner.clone();
        async move {
            let mut response = ResponseBody::sse(move |_| {
                let _ = &held;
                std::task::Poll::Pending
            });
            *response.status_mut() = StatusCode::NO_CONTENT;
            response
                .headers_mut()
                .insert(header::CONTENT_LENGTH, 99.into());
            response
                .headers_mut()
                .insert(header::TRANSFER_ENCODING, "chunked".parse().unwrap());
            response
        }
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig::default().with_http_router(router),
    );
    let mut response =
        block_on(server.handle_http(Request::get("/events").body(Bytes::new()).unwrap()));
    assert_eq!(Arc::strong_count(&tracker), 2);
    assert!(block_on(response.body_mut().next_chunk()).is_none());
    assert!(!response.headers().contains_key(header::CONTENT_LENGTH));
    assert!(!response.headers().contains_key(header::TRANSFER_ENCODING));
}

#[test]
fn invalid_allowlists_reject_the_entire_list_without_aborting_startup() {
    use nativeview_server::{CorsPolicy, CsrfPolicy};
    let origins = ["https://good.example", "invalid"];
    assert!(CorsPolicy::try_allow_origins(origins).is_err());
    assert!(CsrfPolicy::try_allow_origins(origins).is_err());
    assert!(
        CorsPolicy::allow_origins(origins)
            .allowed_origins()
            .is_empty()
    );
    assert!(!CsrfPolicy::allow_origins(origins).allows_cookies());
}

#[test]
fn a_cache_override_without_a_query_cannot_change_other_registrations() {
    use nativeview_rpc::Procedure;
    use nativeview_server::{QueryCachePolicy, RpcRegistry};
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.with_cache_policy(QueryCachePolicy::NoStore);
    reg.register::<crate::Ping, _, _>(|_, n| async move { Ok(n) });
    reg.register::<crate::BulkTouch, _, _>(|_, n| async move { Ok(n) });
    reg.with_cache_policy(QueryCachePolicy::PrivateRevalidate);
    let registry = reg.build();
    assert_eq!(
        registry.lookup(crate::Ping::NAME).unwrap().cache_policy,
        QueryCachePolicy::PrivateRevalidate
    );
    assert_eq!(
        registry
            .lookup(crate::BulkTouch::NAME)
            .unwrap()
            .cache_policy,
        QueryCachePolicy::NoStore
    );
}

#[test]
fn size_errors_keep_admitted_cors_and_sanitized_protocol_metadata() {
    use nativeview_server::{
        AnonymousAuth, CorsPolicy, CsrfPolicy, RpcRegistry, Server, ServerConfig,
    };
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<crate::Ping, _, _>(|_, n| async move { Ok(n) });
    let server = Server::new(
        (),
        reg.build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig {
            max_body_bytes: 1,
            ..ServerConfig::default()
        }
        .with_cors(CorsPolicy::allow_origins(["https://app.example"]))
        .with_error_sanitizer(|_, _| "too large".to_owned()),
    );
    for (length, body) in [
        (Some(2), &b"a"[..]),
        (None, &b"aa"[..]),
        (Some(1), &b"aa"[..]),
    ] {
        let mut request = post().header(header::ORIGIN, "https://app.example");
        if let Some(len) = length {
            request = request.header(header::CONTENT_LENGTH, len);
        }
        let response =
            block_on(server.handle_request(request.body(Bytes::copy_from_slice(body)).unwrap()));
        assert_eq!(response.status(), 413);
        assert_eq!(
            response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            "https://app.example"
        );
        assert_eq!(response.headers()[HEADER_ERROR_KIND], "protocol");
        assert_eq!(
            nativeview_rpc::decode_protocol_error_json(413, response.body()).1,
            "too large"
        );
    }
}

#[test]
fn empty_or_ows_only_accept_header_is_equivalent_to_absent_accept() {
    let server = build_test_server();
    for values in [
        vec![""],
        vec![" "],
        vec!["\t "],
        vec!["", " \t "],
    ] {
        let mut req = Request::get(format!("{PING}?q=AQ"))
            .header(header::AUTHORIZATION, "Bearer native-token");
        for val in &values {
            req = req.header(header::ACCEPT, *val);
        }
        let resp = block_on(server.handle_request(req.body(Bytes::new()).unwrap()));
        assert_eq!(resp.status(), StatusCode::OK, "Accept={values:?}");
    }

    for values in [vec!["text/html"], vec!["", "text/html"], vec![","]] {
        let mut req = Request::get(format!("{PING}?q=AQ"))
            .header(header::AUTHORIZATION, "Bearer native-token");
        for val in &values {
            req = req.header(header::ACCEPT, *val);
        }
        let resp = block_on(server.handle_request(req.body(Bytes::new()).unwrap()));
        assert_eq!(
            resp.status(),
            StatusCode::NOT_ACCEPTABLE,
            "Accept={values:?}"
        );
    }
}

#[test]
fn get_and_head_validate_content_length_and_transfer_encoding_framing() {
    use nativeview_server::{
        AnonymousAuth, CsrfPolicy, HttpRouter, RpcRegistry, Server, ServerConfig,
    };
    let server = build_test_server();

    // GET RPC rejects conflicting Content-Length + Transfer-Encoding, duplicate Content-Length,
    // malformed Content-Length (400), and oversized Content-Length (413), while allowing CL: 0.
    let get_rpc = || {
        Request::get(format!("{PING}?q=AQ"))
            .header(header::AUTHORIZATION, "Bearer native-token")
    };
    assert_eq!(
        block_on(server.handle_request(get_rpc().header(header::CONTENT_LENGTH, "0").body(Bytes::new()).unwrap())).status(),
        StatusCode::OK
    );
    for (req, expected) in [
        (
            get_rpc()
                .header(header::CONTENT_LENGTH, "0")
                .header(header::TRANSFER_ENCODING, "chunked"),
            StatusCode::BAD_REQUEST,
        ),
        (
            get_rpc()
                .header(header::CONTENT_LENGTH, "0")
                .header(header::CONTENT_LENGTH, "0"),
            StatusCode::BAD_REQUEST,
        ),
        (
            get_rpc().header(header::CONTENT_LENGTH, "abc"),
            StatusCode::BAD_REQUEST,
        ),
        (
            get_rpc().header(header::CONTENT_LENGTH, "513"),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let resp = block_on(server.handle_request(req.body(Bytes::new()).unwrap()));
        assert_eq!(resp.status(), expected);
    }

    // Raw HttpRouter GET and HEAD routes enforce the same framing checks.
    let router = HttpRouter::default().route(http::Method::GET, "/doc", |_| async {
        http::Response::new(Bytes::from_static(b"ok"))
    });
    let raw_server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::bearer_only(),
        ServerConfig {
            max_body_bytes: 64,
            ..ServerConfig::default()
        }
        .with_http_router(router),
    );
    for method in [http::Method::GET, http::Method::HEAD] {
        let ok_req = Request::builder()
            .method(method.clone())
            .uri("/doc")
            .header(header::CONTENT_LENGTH, "0")
            .body(Bytes::new())
            .unwrap();
        assert_eq!(block_on(raw_server.handle_request(ok_req)).status(), StatusCode::OK);

        for (headers_fn, expected) in [
            (
                (|b: http::request::Builder| {
                    b.header(header::CONTENT_LENGTH, "0")
                        .header(header::TRANSFER_ENCODING, "chunked")
                }) as fn(http::request::Builder) -> http::request::Builder,
                StatusCode::BAD_REQUEST,
            ),
            (
                |b| {
                    b.header(header::CONTENT_LENGTH, "1")
                        .header(header::CONTENT_LENGTH, "2")
                },
                StatusCode::BAD_REQUEST,
            ),
            (
                |b| b.header(header::CONTENT_LENGTH, "-1"),
                StatusCode::BAD_REQUEST,
            ),
            (
                |b| b.header(header::CONTENT_LENGTH, "65"),
                StatusCode::PAYLOAD_TOO_LARGE,
            ),
        ] {
            let req = headers_fn(Request::builder().method(method.clone()).uri("/doc"))
                .body(Bytes::new())
                .unwrap();
            let resp = block_on(raw_server.handle_request(req));
            assert_eq!(resp.status(), expected, "{method}");
        }
    }
}
