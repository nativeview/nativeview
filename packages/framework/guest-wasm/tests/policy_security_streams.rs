//! HTTP v2 stream ownership, event isolation, early-event ordering, and beacon validation tests.

use std::sync::Arc;

use nativeview_abi::{HostServiceId, NvModStatus, SurfaceId};
use nativeview_codec::{ByteSink, ByteWriter, NvEncode};
use nativeview_guest_wasm::policy::{
    OriginPolicyConfig, OriginPolicyProxy, PermissionStore, PostReplyAction, ProxyAction, SVC_HTTP,
};
use nativeview_http::HttpRequest;

fn proxy_with_root(root: &std::path::Path, surface_id: SurfaceId) -> (Arc<PermissionStore>, OriginPolicyProxy) {
    let perms = Arc::new(PermissionStore::with_data_root(root));
    let mut cfg = OriginPolicyConfig::new("https://nativeview.org");
    cfg.surface_id = Some(surface_id);
    cfg.asset_base = Some("https://nativeview.org/assets/".into());
    cfg.allowed_http_origins = vec!["https://api.partner.example".into()];
    let proxy = OriginPolicyProxy::new(cfg, Arc::clone(&perms));
    (perms, proxy)
}

#[test]
fn http_v2_stream_ownership_event_isolation_and_beacon_body_source_validation() {
    use nativeview_abi::NV_DIRECT_EVENT_FLAG_RETAINED;
    use nativeview_http::{
        HttpBodySource, HttpMultipartPart, HttpMultipartSource, NV_MOD_HTTP_EVENT_AUTH_CHALLENGE,
        NV_MOD_HTTP_EVENT_RESPONSE_HEAD, NV_MOD_HTTP_EVENT_STREAM_CHUNK,
        NV_MOD_HTTP_EVENT_STREAM_CLOSED, NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS,
        NV_MOD_HTTP_METHOD_CANCEL_STREAM, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS,
        NV_MOD_HTTP_METHOD_OPEN_STREAM, NV_MOD_HTTP_METHOD_SEND_BEACON,
        NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK,
    };

    let tmp = tempfile::tempdir().unwrap();
    let (perms, proxy_a) = proxy_with_root(tmp.path(), SurfaceId::new(10, 0));
    let proxy_b = OriginPolicyProxy::new(
        OriginPolicyConfig::new("https://other.example"),
        Arc::clone(&perms),
    );

    let encode_open = |url: &str| {
        let mut w = ByteWriter::new();
        w.put_u64(0).unwrap();
        HttpRequest::get(url).encode(&mut w).unwrap();
        w.put_u32(4096).unwrap();
        w.into_bytes()
    };
    let encode_credits = |sid: u64, bytes: u32| {
        let mut w = ByteWriter::new();
        w.put_u64(sid).unwrap();
        w.put_u32(bytes).unwrap();
        w.into_bytes()
    };
    let encode_chunk = |sid: u64, data: &[u8], eof: bool| {
        let mut w = ByteWriter::new();
        w.put_u64(sid).unwrap();
        w.put_bytes(data).unwrap();
        w.put_bool(eof).unwrap();
        w.into_bytes()
    };

    // open_stream attaches RecordHttpStream post-reply action.
    match proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_OPEN_STREAM, &encode_open("https://nativeview.org/s")) {
        ProxyAction::Forward { post_reply, .. } => assert_eq!(post_reply, PostReplyAction::RecordHttpStream),
        _ => panic!("expected Forward"),
    }
    let answer_open = |id: u64| {
        let reply = id.to_le_bytes();
        let _ = proxy_a.apply_post_reply(&PostReplyAction::RecordHttpStream, 0, &reply);
        proxy_a.release_early_events(&PostReplyAction::RecordHttpStream, 0, &reply, |_, _, _, _| {});
    };
    answer_open(42);

    // Owner A can control stream 42; foreign guest B cannot hijack it.
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS, &encode_credits(42, 1024)), ProxyAction::Forward { .. }));
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK, &encode_chunk(42, b"hi", false)), ProxyAction::Forward { .. }));
    assert!(matches!(proxy_b.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS, &encode_credits(42, 1024)), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy_b.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_WRITE_STREAM_CHUNK, &encode_chunk(42, b"hi", false)), ProxyAction::Deny(NvModStatus::PermissionDenied)));
    assert!(matches!(proxy_b.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_CANCEL_STREAM, &42u64.to_le_bytes()), ProxyAction::Deny(NvModStatus::PermissionDenied)));

    // Events: owner observes head/chunk/closed; foreign guest & non-stream/retained events are dropped.
    let ev42 = [42u64.to_le_bytes().as_slice(), b"payload"].concat();
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_RESPONSE_HEAD, 0, &ev42).is_some());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, 0, &ev42).is_some());
    assert!(proxy_b.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, 0, &ev42).is_none());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, NV_DIRECT_EVENT_FLAG_RETAINED, &ev42).is_none());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS, 0, &ev42).is_none());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_AUTH_CHALLENGE, 0, &ev42).is_none());

    // stream_closed delivers once and removes ownership so subsequent ops/events fail.
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CLOSED, 0, &ev42).is_some());
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CHUNK, 0, &ev42).is_none());
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_GRANT_READ_CREDITS, &encode_credits(42, 1)), ProxyAction::Deny(NvModStatus::PermissionDenied)));

    // The cap of 64 counts opens still in flight; an ended or failed stream frees its slot, and a
    // cancelled one keeps it until the host confirms the close.
    let cap_req = encode_open("https://nativeview.org/cap");
    let open = || proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_OPEN_STREAM, &cap_req);
    for _ in 0..64 {
        assert!(matches!(open(), ProxyAction::Forward { .. }));
    }
    assert!(matches!(open(), ProxyAction::Deny(NvModStatus::IoError)));
    for id in 1..=63 {
        answer_open(id);
    }
    assert!(matches!(open(), ProxyAction::Deny(NvModStatus::IoError)));
    let _ = proxy_a.apply_post_reply(&PostReplyAction::RecordHttpStream, NvModStatus::IoError.as_i32(), &[]);
    assert!(matches!(open(), ProxyAction::Forward { .. }));
    proxy_a.abandon_call(&PostReplyAction::RecordHttpStream);
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_CANCEL_STREAM, &1u64.to_le_bytes()), ProxyAction::Forward { .. }));
    assert!(proxy_a.filter_event(HostServiceId(SVC_HTTP), NV_MOD_HTTP_EVENT_STREAM_CLOSED, 0, &1u64.to_le_bytes()).is_some());
    assert!(matches!(open(), ProxyAction::Forward { .. }));

    // P2 #15: send_beacon validates body_source size and denies Stream/Multipart/File.
    let encode_beacon = |req: HttpRequest| {
        let mut w = ByteWriter::new();
        w.put_u64(0).unwrap();
        req.encode(&mut w).unwrap();
        w.into_bytes()
    };
    let big_bytes = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Bytes(vec![1u8; 70_000]));
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(big_bytes)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let ok_bytes = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Bytes(b"ok".to_vec()));
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(ok_bytes)), ProxyAction::Forward { .. }));
    let mut hidden = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Empty);
    hidden.body = vec![1];
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(hidden)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let stream_b = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Stream);
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(stream_b)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let mp_b = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::Multipart {
        boundary: None,
        parts: vec![HttpMultipartPart { name: "a".into(), filename: None, content_type: None, headers: Vec::new(), source: HttpMultipartSource::Bytes(b"x".to_vec()) }],
    });
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(mp_b)), ProxyAction::Deny(NvModStatus::InvalidArg)));
    let file_b = HttpRequest::get("https://nativeview.org/b").with_body_source(HttpBodySource::File { path: "/etc/passwd".into(), offset: 0, length: None });
    assert!(matches!(proxy_a.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND_BEACON, &encode_beacon(file_b)), ProxyAction::Deny(NvModStatus::PermissionDenied)));
}

#[test]
fn http_stream_events_that_overtake_the_open_reply_are_delivered_in_order_and_only_to_the_owner() {
    use nativeview_http::{
        NV_MOD_HTTP_EVENT_RESPONSE_HEAD, NV_MOD_HTTP_EVENT_STREAM_CHUNK,
        NV_MOD_HTTP_EVENT_STREAM_CLOSED, NV_MOD_HTTP_METHOD_CANCEL_STREAM,
        NV_MOD_HTTP_METHOD_OPEN_STREAM,
    };

    let tmp = tempfile::tempdir().unwrap();
    let (_perms, proxy) = proxy_with_root(tmp.path(), SurfaceId::new(11, 0));
    let mut w = ByteWriter::new();
    w.put_u64(0).unwrap();
    HttpRequest::get("https://nativeview.org/s").encode(&mut w).unwrap();
    w.put_u32(4096).unwrap();
    let open_req = w.into_bytes();
    let open = || {
        assert!(matches!(
            proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_OPEN_STREAM, &open_req),
            ProxyAction::Forward { .. }
        ));
    };
    let event = |id: u64, tag: u8| [id.to_le_bytes().as_slice(), &[tag]].concat();
    let emit = |id: u64, event_id: u32, tag: u8| {
        proxy
            .filter_event(HostServiceId(SVC_HTTP), event_id, 0, &event(id, tag))
            .is_some()
    };
    let action = PostReplyAction::RecordHttpStream;
    let reply = 7u64.to_le_bytes();

    // Everything about stream 7, its end included, happens before the guest learns the id. Stream
    // 9 belongs to someone else.
    open();
    assert!(!emit(7, NV_MOD_HTTP_EVENT_RESPONSE_HEAD, 0));
    assert!(!emit(9, NV_MOD_HTTP_EVENT_STREAM_CHUNK, 9));
    assert!(!emit(7, NV_MOD_HTTP_EVENT_STREAM_CHUNK, 1));
    let _ = proxy.apply_post_reply(&action, 0, &reply);
    assert!(!emit(7, NV_MOD_HTTP_EVENT_STREAM_CLOSED, 2), "must not overtake the held events");
    let mut seen = Vec::new();
    proxy.release_early_events(&action, 0, &reply, |_, id, _, bytes| seen.push((id, bytes)));
    assert_eq!(
        seen,
        [
            (NV_MOD_HTTP_EVENT_RESPONSE_HEAD, event(7, 0)),
            (NV_MOD_HTTP_EVENT_STREAM_CHUNK, event(7, 1)),
            (NV_MOD_HTTP_EVENT_STREAM_CLOSED, event(7, 2)),
        ]
    );
    // The stream has ended, so its slot is free and its id grants nothing.
    assert!(matches!(
        proxy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_CANCEL_STREAM, &reply),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));

    // Events held for a stream nobody claimed are gone once no open call is left.
    open();
    assert!(!emit(9, NV_MOD_HTTP_EVENT_STREAM_CHUNK, 9));
    let _ = proxy.apply_post_reply(&action, 0, &8u64.to_le_bytes());
    let mut seen = 0;
    proxy.release_early_events(&action, 0, &9u64.to_le_bytes(), |_, _, _, _| seen += 1);
    assert_eq!(seen, 0);
}
