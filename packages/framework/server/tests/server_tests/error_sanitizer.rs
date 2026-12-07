//! Tests verifying `ServerConfig::error_sanitizer` rewrites protocol/codec error messages
//! across HTTP, preflight, and raw/direct RPC paths without altering typed domain errors.

use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_TYPE};
use http::{HeaderMap, Method, Request, StatusCode};
use nativeview_rpc::{CborCodec, CodecFormat, Procedure, ReplyKind, RpcCodec, RpcStatus};
use nativeview_server::{AnonymousAuth, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig};

use super::{block_on, DemoErr, Ping};

#[test]
fn error_sanitizer_rewrites_protocol_and_codec_errors_without_touching_domain_errors() {
    let mut reg = RpcRegistry::<(), ()>::builder();
    reg.register::<Ping, _, _>(|_cx: Cx<(), ()>, req: u64| async move {
        if req == 404 {
            Err(DemoErr::NotFound)
        } else {
            Ok(req + 1)
        }
    });

    let cfg = ServerConfig::default().with_error_sanitizer(|status, raw| {
        format!("sanitized[{}]: redacted(len={})", status.code_str(), raw.len())
    });
    assert!(cfg.error_sanitizer.is_some());
    assert!(format!("{cfg:?}").contains("has_error_sanitizer: true"));

    let server = Server::new((), reg.build(), AnonymousAuth, CsrfPolicy::bearer_only(), cfg);

    // 1. Malformed CBOR (`BadInput`) is rewritten via `error_sanitizer`.
    let bad_cbor_req = Request::builder()
        .method(Method::POST)
        .uri("/rpc/demo.v1.Health/Ping")
        .header(CONTENT_TYPE, CborCodec::CONTENT_TYPE)
        .header(AUTHORIZATION, "Bearer test-token")
        .body(Bytes::from_static(&[0xFF, 0xFF, 0xFF]))
        .expect("build request");
    let bad_cbor_resp = block_on(server.handle_request(bad_cbor_req));
    assert_eq!(bad_cbor_resp.status(), StatusCode::BAD_REQUEST);
    let body_text = std::str::from_utf8(bad_cbor_resp.body()).expect("valid utf-8 JSON");
    assert!(
        body_text.contains("sanitized[invalid_argument]: redacted("),
        "expected sanitized BadInput message, got: {body_text}"
    );
    assert!(
        !body_text.contains("minicbor") && !body_text.contains("decode"),
        "raw codec detail leaked into protocol error body: {body_text}"
    );

    // 2. Preflight unknown procedure (`NotFound`) is also sanitized.
    let unknown_req = Request::builder()
        .method(Method::POST)
        .uri("/rpc/demo.v1.Health/Missing")
        .header(CONTENT_TYPE, CborCodec::CONTENT_TYPE)
        .header(AUTHORIZATION, "Bearer test-token")
        .body(Bytes::new())
        .expect("build request");
    let unknown_resp = block_on(server.handle_request(unknown_req));
    assert_eq!(unknown_resp.status(), StatusCode::NOT_FOUND);
    let unknown_body = std::str::from_utf8(unknown_resp.body()).expect("valid utf-8 JSON");
    assert!(
        unknown_body.contains("sanitized[not_found]: redacted("),
        "expected sanitized preflight message, got: {unknown_body}"
    );

    // 3. Direct raw RPC (`execute_raw_rpc`) applies the same sanitizer on `BadInput`.
    let (raw_reply, sink) = block_on(server.execute_raw_rpc(
        Ping::ID,
        HeaderMap::new(),
        Bytes::from_static(&[0xFF, 0xFE]),
    ));
    assert!(sink.is_none());
    assert_eq!(raw_reply.kind, ReplyKind::Protocol);
    assert_eq!(raw_reply.http_status, RpcStatus::InvalidArgument.http_status());
    let raw_body = std::str::from_utf8(&raw_reply.body).expect("valid utf-8 JSON");
    assert!(
        raw_body.contains("sanitized[invalid_argument]: redacted("),
        "expected sanitized raw reply message, got: {raw_body}"
    );

    // 4. Typed domain errors remain untouched binary CBOR payloads.
    let codec = CborCodec::default();
    let mut domain_buf = Vec::new();
    codec.encode_into(&404u64, &mut domain_buf).expect("encode ping req");
    let domain_body = Bytes::from(domain_buf);
    let domain_req = Request::builder()
        .method(Method::POST)
        .uri("/rpc/demo.v1.Health/Ping")
        .header(CONTENT_TYPE, CborCodec::CONTENT_TYPE)
        .header(AUTHORIZATION, "Bearer test-token")
        .body(domain_body)
        .expect("build request");
    let domain_resp = block_on(server.handle_request(domain_req));
    assert_eq!(domain_resp.status(), StatusCode::NOT_FOUND);
    let decoded_err: DemoErr = codec
        .decode_bounded(domain_resp.body())
        .expect("decode domain error");
    assert_eq!(decoded_err, DemoErr::NotFound);
}
