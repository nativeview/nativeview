//! Comprehensive unit and loopback TCP integration tests for the shared sans-I/O SSE core
//! (`SseParser`, `SseReconnectConfig`, `SseConnectionState`, `SseStreamError`) and native
//! `ReconnectingSseStream` parity (state observation, custom headers, 401/403 non-retry vs
//! 503/EOF exponential backoff with `Last-Event-ID`, and cooperative close handles).
#![cfg(test)]

#![allow(clippy::disallowed_methods)]

use nativeview_http::{
    DEFAULT_MAX_SSE_EVENT_BYTES, MAX_SSE_RETRY_DELAY_MS, SseParser, SseReconnectConfig,
    SseStreamError, is_event_stream_content_type, is_retryable_sse_status,
};

#[cfg(not(target_arch = "wasm32"))]
use nativeview_http::{
    HttpClient, HttpError, ReconnectingSseStream, SseConnectionState, SseStreamOptions, SsrfPolicy,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::{AtomicUsize, Ordering},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[cfg(not(target_arch = "wasm32"))]
mod support;
#[cfg(not(target_arch = "wasm32"))]
use support::read_http_req_head;

#[test]
fn parser_handles_bom_non_bom_prefix_and_second_bom_literally() {
    // 1. Split UTF-8 BOM byte-by-byte at start of stream -> stripped cleanly.
    let mut p = SseParser::new();
    for b in "\u{FEFF}data: hello\n\n".as_bytes() {
        p.try_push_sse_bytes(&[*b]).unwrap();
    }
    let ev = p.next_event().expect("bom event");
    assert_eq!(ev.data, "hello");

    // 2. Second BOM later in the stream is NOT stripped (WHATWG strips only leading BOM).
    p.try_push_sse_bytes("\u{FEFF}data: ignored-field\n\ndata: \u{FEFF}kept\n\n".as_bytes())
        .unwrap();
    let ev2 = p.next_event().expect("second bom in data");
    assert_eq!(ev2.data, "\u{FEFF}kept");
    assert!(p.next_event().is_none());

    // 3. Stream starting with 0xEF but NOT a BOM (fullwidth 'Ａ' = [0xEF, 0xBC, 0xA1]) split 1-byte.
    let mut p_non_bom = SseParser::new();
    let payload = "Ａ: ignored\ndata: ok\n\n";
    for b in payload.as_bytes() {
        p_non_bom.try_push_sse_bytes(&[*b]).unwrap();
    }
    assert_eq!(p_non_bom.next_event().unwrap().data, "ok");
}

#[test]
fn parser_handles_all_line_endings_split_multibyte_utf8_and_invalid_utf8() {
    // Mix CRLF, LF, CR, and multi-byte UTF-8 (2-, 3-, 4-byte) split at every single byte.
    let stream = concat!(
        "event: update\r\n",
        "data: café\r",
        "data: 日本語\n",
        "data:  🦀🚀\r\n",
        "\r\n",
        "data: next\r\r",
    );
    let mut parser = SseParser::new();
    for chunk in stream.as_bytes().chunks(1) {
        parser.try_push_sse_bytes(chunk).unwrap();
    }
    let e1 = parser.next_event().expect("first event");
    assert_eq!(e1.event, "update");
    assert_eq!(e1.data, "café\n日本語\n 🦀🚀");

    let e2 = parser.next_event().expect("second event");
    assert_eq!(e2.event, "message");
    assert_eq!(e2.data, "next");
    assert!(parser.next_event().is_none());

    // Invalid UTF-8 bytes become U+FFFD without breaking subsequent valid frames.
    let mut bad_utf8 = SseParser::new();
    bad_utf8.try_push_sse_bytes(b"data: hi").unwrap();
    bad_utf8.try_push_sse_bytes(&[0xFF, 0xFE]).unwrap();
    bad_utf8.try_push_sse_bytes(b"ok\n\n").unwrap();
    let e3 = bad_utf8.next_event().expect("lossy event");
    assert_eq!(e3.data, "hi\u{FFFD}\u{FFFD}ok");
}

#[test]
fn parser_handles_empty_data_suppression_id_nul_retry_and_uncommitted_id() {
    let mut p = SseParser::new();

    // Comments and event-only blocks without `data:` are suppressed, and `event:` resets.
    p.try_push_sse_bytes(b": keepalive\n\nevent: phantom\n\ndata: real\n\n")
        .unwrap();
    let ev = p.next_event().expect("real event");
    assert_eq!(ev.event, "message");
    assert_eq!(ev.data, "real");

    // Explicit `data:\n\n` dispatches empty string; `data:\ndata:\n\n` dispatches "\n".
    p.try_push_sse_bytes(b"data:\n\ndata:\ndata:\n\n").unwrap();
    assert_eq!(p.next_event().unwrap().data, "");
    assert_eq!(p.next_event().unwrap().data, "\n");

    // `id:` sets last_event_id on dispatch boundary; `id:` containing NUL is ignored;
    // empty `id:` clears last_event_id; invalid `retry:` is ignored.
    p.try_push_sse_bytes(b"id: 100\nretry: 250\ndata: a\n\n")
        .unwrap();
    let a = p.next_event().unwrap();
    assert_eq!(a.id, "100");
    assert_eq!(a.retry_ms, Some(nativeview_http::SseRetryMs(250)));
    assert_eq!(p.last_event_id(), "100");

    p.try_push_sse_bytes(b"id: bad\0id\nretry: -5\nretry: 12ms\ndata: b\n\n")
        .unwrap();
    let b = p.next_event().unwrap();
    assert_eq!(b.id, "100");
    assert_eq!(b.retry_ms, Some(nativeview_http::SseRetryMs(250)));

    // Mid-frame EOF after `id: 101` without blank line must NOT advance last_event_id!
    p.try_push_sse_bytes(b"id: 101\ndata: truncated").unwrap();
    p.finish();
    assert!(p.next_event().is_none());
    assert_eq!(
        p.last_event_id(),
        "100",
        "unterminated frame must not advance Last-Event-ID"
    );

    // Explicit `id:\n\n` (blank line, no data) clears last_event_id without dispatching an event.
    p.reset_for_reconnect();
    assert_eq!(p.last_event_id(), "100");
    assert_eq!(p.retry_ms(), Some(250));
    p.try_push_sse_bytes(b"id:\n\ndata: after-clear\n\n")
        .unwrap();
    let cleared = p.next_event().unwrap();
    assert_eq!(cleared.id, "");
    assert_eq!(cleared.data, "after-clear");
}

#[test]
fn parser_enforces_max_event_bytes_and_returns_frame_too_large() {
    assert_eq!(DEFAULT_MAX_SSE_EVENT_BYTES, 1024 * 1024);

    let mut p = SseParser::with_max_event_bytes(24);
    let err = p
        .try_push_sse_bytes(b"data: 012345678901234567890123456789\n\n")
        .unwrap_err();
    assert_eq!(err, SseStreamError::FrameTooLarge);
    assert!(!err.is_retryable());
    assert!(!err.is_auth_error());
    assert_eq!(err.http_status(), None);

    // Subsequent pushes stay latched in overflow until reset_for_reconnect().
    assert_eq!(
        p.try_push_sse_bytes(b"data: small\n\n"),
        Err(SseStreamError::FrameTooLarge)
    );
    p.reset_for_reconnect();
    p.try_push_sse_bytes(b"data: ok\n\n").unwrap();
    assert_eq!(p.next_event().unwrap().data, "ok");
}

#[test]
fn reconnect_backoff_and_status_classification_cover_all_boundaries() {
    let cfg = SseReconnectConfig::default()
        .with_default_retry_ms(500)
        .with_max_retry_ms(4_000)
        .with_max_reconnects(10);

    // Exponential doubling capped at max_retry_ms when no server retry hint exists.
    assert_eq!(cfg.delay_ms_for_attempt(1, None), 500);
    assert_eq!(cfg.delay_ms_for_attempt(2, None), 1_000);
    assert_eq!(cfg.delay_ms_for_attempt(3, None), 2_000);
    assert_eq!(cfg.delay_ms_for_attempt(4, None), 4_000);
    assert_eq!(cfg.delay_ms_for_attempt(5, None), 4_000);
    assert_eq!(cfg.delay_ms_for_attempt(u32::MAX, None), 4_000);

    // Server `retry:` hint overrides base and still doubles on repeated failures.
    assert_eq!(cfg.delay_ms_for_attempt(1, Some(100)), 100);
    assert_eq!(cfg.delay_ms_for_attempt(2, Some(100)), 200);
    assert_eq!(cfg.delay_ms_for_attempt(1, Some(10_000)), 10_000);
    assert_eq!(
        cfg.delay_ms_for_attempt(1, Some(u64::MAX)),
        MAX_SSE_RETRY_DELAY_MS
    );
    assert_eq!(cfg.delay_ms_for_attempt(1, Some(0)), 0);

    // Status & MIME helpers.
    assert!(is_event_stream_content_type("text/event-stream"));
    assert!(is_event_stream_content_type("TEXT/EVENT-STREAM; charset=utf-8"));
    assert!(!is_event_stream_content_type("application/json"));

    let u401 = SseStreamError::from_http_status(401);
    assert_eq!(u401, SseStreamError::Unauthorized(401));
    assert!(u401.is_auth_error());
    assert!(!u401.is_retryable());
    assert_eq!(u401.http_status(), Some(401));

    let f403 = SseStreamError::from_http_status(403);
    assert_eq!(f403, SseStreamError::Forbidden(403));
    assert!(f403.is_auth_error());
    assert!(!f403.is_retryable());

    let s503 = SseStreamError::from_http_status(503);
    assert_eq!(s503, SseStreamError::HttpStatus(503));
    assert!(!s503.is_auth_error());
    assert!(s503.is_retryable());
    assert!(is_retryable_sse_status(503));
    assert!(is_retryable_sse_status(429));
    assert!(is_retryable_sse_status(408));
    assert!(!is_retryable_sse_status(404));
    assert!(!SseStreamError::from_http_status(404).is_retryable());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_sse_does_not_retry_401_or_403_and_reports_auth_errors() {
    for (status, reason, expected_err) in [
        (401u16, "Unauthorized", SseStreamError::Unauthorized(401)),
        (403u16, "Forbidden", SseStreamError::Forbidden(403)),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = read_http_req_head(&mut sock);
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = sock.write_all(resp.as_bytes());
        });

        let states = Arc::new(Mutex::new(Vec::<SseConnectionState>::new()));
        let errors = Arc::new(Mutex::new(Vec::<SseStreamError>::new()));
        let states_cb = Arc::clone(&states);
        let errors_cb = Arc::clone(&errors);

        let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
        let opts = SseStreamOptions::new()
            .with_reconnect(
                SseReconnectConfig::default()
                    .with_max_reconnects(5)
                    .with_default_retry_ms(5),
            )
            .on_state_change(move |s| states_cb.lock().unwrap().push(s))
            .on_error(move |e| errors_cb.lock().unwrap().push(e.clone()));

        let res = ReconnectingSseStream::connect_url(&client, format!("http://{addr}/auth"), opts);
        let err = match res {
            Ok(_) => panic!("expected HTTP {status} auth failure"),
            Err(e) => e,
        };
        assert_eq!(err, HttpError::HttpStatus(status));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "must never retry HTTP {status}");
        assert_eq!(
            *states.lock().unwrap(),
            vec![SseConnectionState::Connecting, SseConnectionState::Closed]
        );
        assert_eq!(*errors.lock().unwrap(), vec![expected_err]);

        server.join().unwrap();
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_sse_retries_503_with_exponential_backoff_then_resumes_on_eof_with_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let observed_requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let obs_srv = Arc::clone(&observed_requests);

    let server = thread::spawn(move || {
        // Attempt 0 & 1 -> 503 Service Unavailable (transient backoff).
        // Attempt 2 -> 200 OK sending event 1 + `retry: 15`, then uncommitted `id: 999` + EOF.
        // Attempt 3 -> 200 OK receiving `Last-Event-ID: evt-1`, sending event 2, then 204-like EOF.
        for attempt in 0..4 {
            let (mut sock, _) = listener.accept().unwrap();
            let head = read_http_req_head(&mut sock).unwrap();
            obs_srv.lock().unwrap().push(head);
            match attempt {
                0 | 1 => {
                    let _ = sock.write_all(
                        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
                2 => {
                    let body = "retry: 15\nid: evt-1\ndata: first\n\nid: uncommitted\ndata: partial";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes());
                }
                3 => {
                    let body = "id: evt-2\nevent: delta\ndata: second\n\n";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes());
                }
                _ => {}
            }
        }
    });

    let states = Arc::new(Mutex::new(Vec::<SseConnectionState>::new()));
    let errors = Arc::new(Mutex::new(Vec::<SseStreamError>::new()));
    let states_cb = Arc::clone(&states);
    let errors_cb = Arc::clone(&errors);

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let opts = SseStreamOptions::new()
        .with_authorization("Bearer tok-secret")
        .with_cookie("sid=abc123")
        .with_last_event_id("evt-0")
        .with_reconnect(
            SseReconnectConfig::default()
                .with_max_reconnects(3)
                .with_default_retry_ms(10)
                .with_max_retry_ms(100),
        )
        .on_state_change(move |s| states_cb.lock().unwrap().push(s))
        .on_error(move |e| errors_cb.lock().unwrap().push(e.clone()));

    let (mut sse, _handle) =
        ReconnectingSseStream::connect_url(&client, format!("http://{addr}/stream"), opts)
            .expect("connect after 503 retries");

    assert_eq!(sse.state(), SseConnectionState::Connected);

    let e1 = sse.next_sse_event().unwrap().expect("event 1");
    assert_eq!(e1.id, "evt-1");
    assert_eq!(e1.data, "first");
    assert_eq!(e1.retry_ms, Some(nativeview_http::SseRetryMs(15)));

    let e2 = sse.next_sse_event().unwrap().expect("event 2");
    assert_eq!(e2.id, "evt-2");
    assert_eq!(e2.event, "delta");
    assert_eq!(e2.data, "second");

    // Exhausted max_reconnects (2 from 503 + 1 from EOF = 3) -> clean EOF + Closed.
    assert_eq!(sse.next_sse_event().unwrap(), None);
    assert_eq!(sse.state(), SseConnectionState::Closed);

    server.join().unwrap();

    // Verify exact state transition timeline including exponential backoff (10ms -> 20ms) and
    // server `retry: 15` override after healthy session reset!
    assert_eq!(
        *states.lock().unwrap(),
        vec![
            SseConnectionState::Connecting,
            SseConnectionState::Reconnecting {
                attempt: 1,
                delay_ms: 10,
            },
            SseConnectionState::Reconnecting {
                attempt: 2,
                delay_ms: 20,
            },
            SseConnectionState::Connected,
            SseConnectionState::Reconnecting {
                attempt: 1,
                delay_ms: 15,
            },
            SseConnectionState::Connected,
            SseConnectionState::Closed,
        ]
    );
    assert_eq!(
        *errors.lock().unwrap(),
        vec![
            SseStreamError::HttpStatus(503),
            SseStreamError::HttpStatus(503),
        ]
    );

    // Verify custom headers and `Last-Event-ID` across every hop.
    let reqs = observed_requests.lock().unwrap();
    assert_eq!(reqs.len(), 4);
    for (idx, raw) in reqs.iter().enumerate() {
        let lower = raw.to_ascii_lowercase();
        assert!(lower.contains("accept: text/event-stream"), "hop {idx}: {raw}");
        assert!(lower.contains("cache-control: no-cache"), "hop {idx}: {raw}");
        assert!(lower.contains("authorization: bearer tok-secret"), "hop {idx}: {raw}");
        assert!(lower.contains("cookie: sid=abc123"), "hop {idx}: {raw}");
    }
    assert!(reqs[0].to_ascii_lowercase().contains("last-event-id: evt-0"));
    assert!(reqs[2].to_ascii_lowercase().contains("last-event-id: evt-0"));
    assert!(
        reqs[3].to_ascii_lowercase().contains("last-event-id: evt-1"),
        "must send committed evt-1, not uncommitted id: {}",
        reqs[3]
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_sse_close_handle_aborts_live_stream_and_transitions_to_closed() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let server = thread::spawn(move || {
        if let Ok((mut sock, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf);
            let _ = sock.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            );
            let _ = sock.flush();
            thread::sleep(Duration::from_secs(2));
        }
    });

    let states = Arc::new(Mutex::new(Vec::<SseConnectionState>::new()));
    let states_cb = Arc::clone(&states);

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let opts = SseStreamOptions::new()
        .with_reconnect(SseReconnectConfig::disabled())
        .on_state_change(move |s| states_cb.lock().unwrap().push(s));

    let (mut sse, handle) =
        ReconnectingSseStream::connect_url(&client, format!("http://{addr}/quiet"), opts)
            .expect("connect quiet");
    assert!(!handle.is_closed());

    let closer = handle.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(40));
        closer.close();
    });

    let start = Instant::now();
    let err = sse.next_event().unwrap_err();
    assert_eq!(err, HttpError::Cancelled);
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(handle.is_closed());
    assert_eq!(sse.state(), SseConnectionState::Closed);
    assert_eq!(
        *states.lock().unwrap(),
        vec![
            SseConnectionState::Connecting,
            SseConnectionState::Connected,
            SseConnectionState::Closed,
        ]
    );

    stopper.join().unwrap();
    let _ = server.join();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_sse_frame_too_large_closes_permanently_without_retrying() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    let server = thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut sock);
        hits_srv.fetch_add(1, Ordering::SeqCst);
        let body = "data: this-payload-is-way-longer-than-16-bytes\n\n";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = sock.write_all(resp.as_bytes());
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let opts = SseStreamOptions::new()
        .with_max_event_bytes(16)
        .with_reconnect(SseReconnectConfig::default().with_default_retry_ms(5));

    let (mut sse, _) =
        ReconnectingSseStream::connect_url(&client, format!("http://{addr}/huge"), opts)
            .expect("connect");

    let err = sse.next_sse_event().unwrap_err();
    assert_eq!(err, SseStreamError::FrameTooLarge);
    assert_eq!(sse.last_error(), Some(&SseStreamError::FrameTooLarge));
    assert_eq!(sse.state(), SseConnectionState::Closed);
    assert_eq!(hits.load(Ordering::SeqCst), 1, "must not retry FrameTooLarge");

    server.join().unwrap();
}
