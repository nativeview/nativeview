//! Native contract tests for portable `SseConfig`, header building/validation, and the shared
//! sans-I/O SSE types re-exported from `nativeview-http-web`.

use nativeview_http_web::{
    is_event_stream_content_type, is_retryable_sse_status, CredentialsMode, SseCallbacks,
    SseConfig, SseConnectionState, SseEvent, SseParser, SseReconnectConfig, SseStreamError,
    DEFAULT_MAX_SSE_EVENT_BYTES,
};

#[test]
fn sse_config_defaults_builders_and_validation() {
    let cfg = SseConfig::new("/api/events");
    assert_eq!(cfg.url, "/api/events");
    assert_eq!(cfg.credentials, CredentialsMode::SameOrigin);
    assert!(cfg.headers.is_empty());
    assert_eq!(cfg.reconnect, SseReconnectConfig::default());
    assert_eq!(cfg.last_event_id, None);
    assert_eq!(cfg.max_event_bytes, DEFAULT_MAX_SSE_EVENT_BYTES);
    assert!(cfg.validate().is_ok());

    let custom = SseConfig::new("https://stream.example.com/events")
        .with_credentials(CredentialsMode::Include)
        .try_with_header("X-Client", "web-1")
        .unwrap()
        .with_headers([("X-Trace".to_owned(), "abc".to_owned())])
        .with_last_event_id("evt-77")
        .with_max_event_bytes(4096)
        .with_reconnect(
            SseReconnectConfig::default()
                .with_max_reconnects(8)
                .with_default_retry_ms(250)
                .with_max_retry_ms(5_000),
        );
    assert!(custom.validate().is_ok());
    assert_eq!(custom.credentials, CredentialsMode::Include);
    assert_eq!(custom.max_event_bytes, 4096);
    assert_eq!(custom.last_event_id.as_deref(), Some("evt-77"));

    // Bearer token attaches Authorization and defaults credentials to Omit.
    let bearer = SseConfig::new("/events")
        .with_bearer_token("tok_live_123")
        .unwrap();
    assert_eq!(bearer.credentials, CredentialsMode::Omit);
    assert!(bearer
        .headers
        .iter()
        .any(|(k, v)| k == "Authorization" && v == "Bearer tok_live_123"));

    // Validation rejects empty URL, control chars, CRLF headers, and CRLF last_event_id.
    assert!(SseConfig::new("   ").validate().is_err());
    assert!(SseConfig::new("/bad\r\nurl").validate().is_err());
    assert!(SseConfig::new("/ok")
        .try_with_header("Bad Name", "v")
        .is_err());
    assert!(SseConfig::new("/ok")
        .try_with_header("X-Test", "bad\r\nval")
        .is_err());
    assert!(SseConfig::new("/ok")
        .with_last_event_id("bad\nid")
        .validate()
        .is_err());
    assert!(SseConfig::new("/ok").with_bearer_token("").is_err());
    assert!(SseConfig::new("/ok")
        .with_bearer_token("bad\r\ntok")
        .is_err());
}

#[test]
fn sse_config_builds_canonical_request_headers() {
    let cfg = SseConfig::new("/events")
        .with_header("Authorization", "Bearer abc")
        .with_header("X-Custom", "1")
        .with_header("x-custom", "2")
        .with_header("Last-Event-ID", "stale-id");

    let initial = cfg.build_request_headers(None);
    assert_eq!(
        initial,
        vec![
            ("Authorization".to_owned(), "Bearer abc".to_owned()),
            ("X-Custom".to_owned(), "2".to_owned()),
            ("Accept".to_owned(), "text/event-stream".to_owned()),
            ("Cache-Control".to_owned(), "no-cache".to_owned()),
        ]
    );

    let resumed = cfg.build_request_headers(Some("evt-42"));
    assert_eq!(
        resumed,
        vec![
            ("Authorization".to_owned(), "Bearer abc".to_owned()),
            ("X-Custom".to_owned(), "2".to_owned()),
            ("Accept".to_owned(), "text/event-stream".to_owned()),
            ("Cache-Control".to_owned(), "no-cache".to_owned()),
            ("Last-Event-ID".to_owned(), "evt-42".to_owned()),
        ]
    );
}

#[test]
fn http_web_reexports_identical_sans_io_sse_types_as_nativeview_http() {
    // Compile-time type identity check: `nativeview_http_web::SseEvent` IS `nativeview_http::SseEvent`.
    let mut parser: nativeview_http::SseParser = SseParser::new();
    parser
        .try_push_sse_bytes("\u{FEFF}id: 9\r\nevent: ping\r\ndata: hi 🦀\r\n\r\n".as_bytes())
        .unwrap();
    let ev: SseEvent = parser.next_event().expect("event");
    let same_ev: nativeview_http::SseEvent = ev;
    assert_eq!(same_ev.event, "ping");
    assert_eq!(same_ev.data, "hi 🦀");
    assert_eq!(same_ev.id, "9");

    let state: nativeview_http::SseConnectionState = SseConnectionState::Reconnecting {
        attempt: 2,
        delay_ms: 2_000,
    };
    assert_eq!(
        state,
        SseConnectionState::Reconnecting {
            attempt: 2,
            delay_ms: 2_000,
        }
    );

    let err: nativeview_http::SseStreamError = SseStreamError::from_http_status(401);
    assert_eq!(err, SseStreamError::Unauthorized(401));
    assert!(is_event_stream_content_type("text/event-stream; charset=utf-8"));
    assert!(is_retryable_sse_status(503));
    assert!(!is_retryable_sse_status(403));

    // Verify SseCallbacks compiles and is constructible on native targets.
    let seen = std::rc::Rc::new(core::cell::Cell::new(0usize));
    let seen_cb = std::rc::Rc::clone(&seen);
    let mut cbs = SseCallbacks::new(move |_| seen_cb.set(seen_cb.get() + 1))
        .on_state_change(|_| {})
        .on_error(|_| {});
    (cbs.on_event)(same_ev);
    assert_eq!(seen.get(), 1);
}
