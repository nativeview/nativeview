//! Regression tests for `nativeview-http` v2 adversarial review findings:
//! P0 #2 (compressed keep-alive pool poisoning), P0 #3 (streaming decompression bomb / multi-gzip /
//! truncated brotli), P0 #5 (FIFO write_stream_chunk / active-stream cap / credit deadline),
//! P1 #6 (live SSE cancel / retry u64::MAX / WHATWG 204 & MIME), P1 #11 (SSE trailing `\r`),
//! P2 #13 (truncated chunk lines & dual TE+CL), P2 #14 (307 ChunkedStream & open-fd File),
//! and P2 #16 (preserved HttpError & SseParser max_event_bytes).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::{GzEncoder, ZlibEncoder};
use nativeview_abi::NvModStatus;
use nativeview_http::{
    DirectHttpEngine, HttpBodySource, HttpClient, HttpError, HttpHybrid, HttpMethod, HttpRequest,
    NdjsonStream, ReconnectingSseStream, SseParser, SseReconnectConfig, SseStream, SsrfPolicy,
};
use nativeview_test_support::loader_common::TempDirGuard;

use crate::support::{EventSinkGuard, read_http_req_head};

#[test]
fn p0_2_compressed_keep_alive_drains_chunked_eof_and_evicts_unconsumed_fixed() {
    const TRAILING_JUNK_BYTES: usize = 128 * 1024;
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(b"compressed-one").unwrap();
    let deflated = enc.finish().unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_srv = Arc::clone(&accepts);

    let srv_deflated = deflated.clone();
    let server = thread::spawn(move || {
        // Connection 1: chunked deflate followed by keep-alive plain response on SAME socket.
        let (mut s1, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let _ = read_http_req_head(&mut s1).unwrap();
        let mut resp1 = Vec::new();
        write!(
            resp1,
            "HTTP/1.1 200 OK\r\nContent-Encoding: deflate\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n{:x}\r\n",
            srv_deflated.len()
        )
        .unwrap();
        resp1.extend_from_slice(&srv_deflated);
        resp1.extend_from_slice(b"\r\n0\r\n\r\n");
        s1.write_all(&resp1).unwrap();
        s1.flush().unwrap();

        // Request 2 MUST arrive cleanly on s1 (proving 0\r\n\r\n was drained without poisoning).
        let _ = read_http_req_head(&mut s1).unwrap();
        s1.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: keep-alive\r\n\r\nsecond-ok",
        )
        .unwrap();
        s1.flush().unwrap();

        // Request 3 on s1: more trailing bytes after the zlib end marker than any decoder reads
        // ahead, so the body is left partly unread and request 4 must dial a fresh socket.
        let _ = read_http_req_head(&mut s1).unwrap();
        let mut resp3 = Vec::new();
        write!(
            resp3,
            "HTTP/1.1 200 OK\r\nContent-Encoding: deflate\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
            srv_deflated.len() + TRAILING_JUNK_BYTES
        )
        .unwrap();
        resp3.extend_from_slice(&srv_deflated);
        resp3.resize(resp3.len() + TRAILING_JUNK_BYTES, b'J');
        // The client may close before reading everything.
        let _ = s1.write_all(&resp3);

        // Connection 2: fresh socket for request 4.
        let (mut s2, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let _ = read_http_req_head(&mut s2).unwrap();
        s2.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nfresh-ok")
            .unwrap();
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let url = format!("http://{addr}/ka");

    let r1 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r1.body, b"compressed-one");

    let r2 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r2.body, b"second-ok");
    assert!(r2.metrics.as_ref().unwrap().reused_connection);
    assert_eq!(accepts.load(Ordering::SeqCst), 1);

    let r3 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r3.body, b"compressed-one");

    let r4 = client.send(&HttpRequest::get(&url)).unwrap();
    assert_eq!(r4.body, b"fresh-ok");
    assert!(!r4.metrics.as_ref().unwrap().reused_connection);
    assert_eq!(accepts.load(Ordering::SeqCst), 2);

    server.join().unwrap();
}

#[test]
fn p0_3_streaming_decompression_bomb_multi_gzip_and_truncated_brotli() {
    // 1. 2 MiB of zeros compresses to ~2 KiB gzip wire bytes; streaming with max_response_bytes=4096
    //    must reject with ResponseTooLarge without expanding the bomb into memory.
    let mut bomb_enc = GzEncoder::new(Vec::new(), Compression::best());
    bomb_enc.write_all(&vec![0u8; 2 * 1024 * 1024]).unwrap();
    let bomb_gz = bomb_enc.finish().unwrap();

    // 2. Concatenated multi-member gzip stream.
    let mut m1 = GzEncoder::new(Vec::new(), Compression::default());
    m1.write_all(b"member-one-").unwrap();
    let mut multi_gz = m1.finish().unwrap();
    let mut m2 = GzEncoder::new(Vec::new(), Compression::default());
    m2.write_all(b"member-two").unwrap();
    multi_gz.extend_from_slice(&m2.finish().unwrap());

    // 3. Truncated Brotli frame (header byte only, missing end-of-stream marker).
    let truncated_br = vec![0x8bu8, 0x04, 0x80, 0x68, 0x65];

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        for (enc, body) in [("gzip", bomb_gz), ("gzip", multi_gz), ("br", truncated_br)] {
            let (mut s, _) = listener.accept().unwrap();
            let _ = read_http_req_head(&mut s).unwrap();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Encoding: {enc}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    // Bomb rejected cleanly.
    let mut bomb_req = HttpRequest::get(format!("http://{addr}/bomb"));
    bomb_req.max_response_bytes = 4096;
    let mut stream = client.open_response_stream(&bomb_req).unwrap();
    let mut buf = [0u8; 2048];
    let mut err = None;
    loop {
        match stream.read_chunk(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                err = Some(e);
                break;
            }
        }
    }
    assert!(
        matches!(err, Some(HttpError::ResponseTooLarge { limit: 4096, .. })),
        "expected ResponseTooLarge on gzip bomb, got {err:?}"
    );

    // Concatenated multi-member gzip decoded in full.
    let mut multi_stream = client
        .open_response_stream(&HttpRequest::get(format!("http://{addr}/multi")))
        .unwrap();
    let mut decoded = Vec::new();
    multi_stream.read_to_end(&mut decoded).unwrap();
    assert_eq!(decoded, b"member-one-member-two");

    // Truncated Brotli returns Decompression error.
    let mut br_stream = client
        .open_response_stream(&HttpRequest::get(format!("http://{addr}/br")))
        .unwrap();
    let mut out = [0u8; 128];
    let br_err = loop {
        match br_stream.read_chunk(&mut out) {
            Ok(0) => break None,
            Ok(_) => {}
            Err(e) => break Some(e),
        }
    };
    assert!(
        matches!(br_err, Some(HttpError::Decompression(_))),
        "truncated brotli must fail with Decompression, got {br_err:?}"
    );

    server.join().unwrap();
}

#[test]
fn p0_5_write_stream_chunk_strict_fifo_active_stream_cap_and_credit_timeout() {
    let guard = EventSinkGuard::install();
    let cap = Arc::clone(&guard.capture);

    // 1. Strict FIFO ordering across 150 rapid back-to-back write_stream_chunk calls.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let received_body = Arc::new(Mutex::new(Vec::<u8>::new()));
    let rec_srv = Arc::clone(&received_body);
    let fifo_server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s).unwrap();
        let mut reader = std::io::BufReader::new(&mut s);
        let mut payload = Vec::new();
        loop {
            let mut line = String::new();
            std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
            let sz = usize::from_str_radix(line.trim(), 16).unwrap();
            if sz == 0 {
                let mut tail = String::new();
                let _ = std::io::BufRead::read_line(&mut reader, &mut tail);
                break;
            }
            let mut chunk = vec![0u8; sz];
            reader.read_exact(&mut chunk).unwrap();
            payload.extend_from_slice(&chunk);
            let mut crlf = [0u8; 2];
            reader.read_exact(&mut crlf).unwrap();
        }
        *rec_srv.lock().unwrap() = payload;
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });

    let mut engine = DirectHttpEngine::with_pool(
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback),
        2,
        2,
    );
    let mut req = HttpRequest::get(format!("http://{addr}/fifo"));
    req.method = HttpMethod::Post;
    req.body_source = Some(HttpBodySource::Stream);
    let sid = engine.open_stream(0, req, 64 * 1024).unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let mut expected = Vec::new();
    for i in 0..150u32 {
        let msg = format!("{i:03}:");
        expected.extend_from_slice(msg.as_bytes());
        let txc = tx.clone();
        engine.write_stream_chunk(u64::from(i + 1), sid, msg.as_bytes(), i == 149, move |r| {
            let _ = txc.send(r);
        });
    }
    for _ in 0..150 {
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Ok(()));
    }
    assert_eq!(
        cap.wait_closed(sid, Duration::from_secs(5)),
        Some(NvModStatus::Ok)
    );
    fifo_server.join().unwrap();
    assert_eq!(*received_body.lock().unwrap(), expected);

    // 2. Bounded active-stream cap (max_inflight=2) and credit-starved stream deadline timeout.
    let stall_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stall_addr = stall_listener.local_addr().unwrap();
    // Nothing waits for this thread: a stream may time out before it has connected.
    thread::spawn(move || {
        for _ in 0..2 {
            if let Ok((mut s, _)) = stall_listener.accept() {
                let _ = read_http_req_head(&mut s);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10000\r\n\r\nabcdef");
                thread::sleep(Duration::from_millis(400));
            }
        }
    });

    let mut short_req = HttpRequest::get(format!("http://{stall_addr}/stall"));
    short_req.timeout_ms = 250;
    let s1 = engine.open_stream(0, short_req.clone(), 0).unwrap();
    let s2 = engine.open_stream(0, short_req.clone(), 0).unwrap();
    assert_eq!(
        engine.open_stream(0, short_req, 0),
        Err(NvModStatus::IoError),
        "exceeding max_active_streams must fail with IoError"
    );

    // Both credit-starved streams must time out promptly instead of leaking threads forever.
    assert_eq!(
        cap.wait_closed(s1, Duration::from_secs(3)),
        Some(NvModStatus::IoError)
    );
    assert_eq!(
        cap.wait_closed(s2, Duration::from_secs(3)),
        Some(NvModStatus::IoError)
    );
}

#[test]
fn p1_6_reconnecting_sse_live_cancel_retry_overflow_and_whatwg_204_mime() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let req_count = Arc::new(AtomicUsize::new(0));
    let req_count_srv = Arc::clone(&req_count);

    let server = thread::spawn(move || {
        for _ in 0..4 {
            let Ok((mut s, _)) = listener.accept() else {
                break;
            };
            let Some(head) = read_http_req_head(&mut s) else {
                continue;
            };
            req_count_srv.fetch_add(1, Ordering::SeqCst);
            let path = head
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("/");
            match path {
                "/204" => {
                    let _ = s.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                }
                "/bad-mime" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
                    );
                }
                "/u64max" => {
                    let body = format!("retry: {}\ndata: hi\n\n", u64::MAX);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
                "/quiet" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                    );
                    let _ = s.flush();
                    thread::sleep(Duration::from_secs(2));
                }
                _ => {}
            }
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    // 1. HTTP 204 terminates cleanly without reconnecting.
    let mut sse_204 = ReconnectingSseStream::connect(
        &client,
        HttpRequest::get(format!("http://{addr}/204")),
        SseReconnectConfig {
            enabled: true,
            max_reconnects: 3,
            default_retry_ms: nativeview_http::SseRetryMs(5),
            max_retry_ms: nativeview_http::SseRetryMs(50),
        },
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    assert_eq!(sse_204.next_event().unwrap(), None);
    assert_eq!(req_count.load(Ordering::SeqCst), 1);

    // 2. Non-`text/event-stream` MIME fails permanently without reconnecting.
    let err_mime = ReconnectingSseStream::connect(
        &client,
        HttpRequest::get(format!("http://{addr}/bad-mime")),
        SseReconnectConfig {
            enabled: true,
            max_reconnects: 3,
            default_retry_ms: nativeview_http::SseRetryMs(5),
            max_retry_ms: nativeview_http::SseRetryMs(50),
        },
        Arc::new(AtomicBool::new(false)),
    )
    .err()
    .expect("bad mime must fail");
    assert!(matches!(err_mime, HttpError::MalformedResponse(_)));
    assert_eq!(req_count.load(Ordering::SeqCst), 2);

    // 3. `retry: u64::MAX` must not panic in `sleep_cancellable` and must cancel promptly.
    let cancel_max = Arc::new(AtomicBool::new(false));
    let mut sse_max = ReconnectingSseStream::connect(
        &client,
        HttpRequest::get(format!("http://{addr}/u64max")),
        SseReconnectConfig {
            enabled: true,
            max_reconnects: 2,
            default_retry_ms: nativeview_http::SseRetryMs(10),
            max_retry_ms: nativeview_http::SseRetryMs(100),
        },
        Arc::clone(&cancel_max),
    )
    .unwrap();
    assert_eq!(sse_max.next_event().unwrap().unwrap().data, "hi");
    let c2 = Arc::clone(&cancel_max);
    let killer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(40));
        c2.store(true, Ordering::Release);
    });
    assert!(matches!(sse_max.next_event(), Err(HttpError::Cancelled)));
    killer.join().unwrap();

    // 4. Live `Arc<AtomicBool>` cancellation interrupts a quiet SSE socket promptly.
    let cancel_quiet = Arc::new(AtomicBool::new(false));
    let mut sse_quiet = ReconnectingSseStream::connect(
        &client,
        HttpRequest::get(format!("http://{addr}/quiet")),
        SseReconnectConfig {
            enabled: false,
            max_reconnects: 0,
            default_retry_ms: nativeview_http::SseRetryMs(10),
            max_retry_ms: nativeview_http::SseRetryMs(100),
        },
        Arc::clone(&cancel_quiet),
    )
    .unwrap();
    let c3 = Arc::clone(&cancel_quiet);
    let killer2 = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        c3.store(true, Ordering::Release);
    });
    let t0 = Instant::now();
    assert!(matches!(sse_quiet.next_event(), Err(HttpError::Cancelled)));
    assert!(t0.elapsed() < Duration::from_secs(1));
    killer2.join().unwrap();

    let _ = server.join();
}

#[test]
fn p1_11_sse_parser_trailing_cr_finish_does_not_false_dispatch() {
    let mut parser = SseParser::new();
    parser.try_push_bytes(b"data: unterminated\r").unwrap();
    parser.finish();
    assert!(
        parser.next_event().is_none(),
        "trailing CR at EOF must not falsely dispatch an unterminated SSE event"
    );

    let mut parser2 = SseParser::new();
    parser2.try_push_bytes(b"data: complete\r\r").unwrap();
    parser2.finish();
    assert_eq!(parser2.next_event().unwrap().data, "complete");
    assert!(parser2.next_event().is_none());
}

#[test]
fn p2_13_truncated_chunk_lines_and_dual_te_cl_forces_connection_close() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_srv = Arc::clone(&accepts);

    let server = thread::spawn(move || {
        // 1. Truncated chunk-size line without LF.
        let (mut s1, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s1);
        let _ = s1.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5");
        drop(s1);

        // 2. Truncated trailer line without LF.
        let (mut s2, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s2);
        let _ = s2.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX-Tr: v");
        drop(s2);

        // 3. Dual Transfer-Encoding: chunked + Content-Length forces keep_alive = false.
        let (mut s3, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let _ = read_http_req_head(&mut s3);
        let _ = s3.write_all(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 5\r\nConnection: keep-alive\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
        );
        let _ = s3.flush();

        // 4. Subsequent request MUST open a fresh TCP socket (accepts == 2).
        let (mut s4, _) = listener.accept().unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let _ = read_http_req_head(&mut s4);
        let _ =
            s4.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/t1"))),
        Err(HttpError::MalformedResponse(_))
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/t2"))),
        Err(HttpError::MalformedResponse(_))
    ));
    let r3 = client
        .send(&HttpRequest::get(format!("http://{addr}/t3")))
        .unwrap();
    assert_eq!(r3.body, b"hello");
    let r4 = client
        .send(&HttpRequest::get(format!("http://{addr}/t4")))
        .unwrap();
    assert_eq!(r4.body, b"ok");
    assert!(!r4.metrics.as_ref().unwrap().reused_connection);
    assert_eq!(accepts.load(Ordering::SeqCst), 2);

    server.join().unwrap();
}

#[test]
fn p2_14_redirect_refuses_chunked_stream_and_replays_open_file_fd() {
    let guard = EventSinkGuard::install();
    let cap = Arc::clone(&guard.capture);
    let tmp = TempDirGuard::new("http-v2-p2-14");
    let file_path = tmp.path().join("upload.bin");
    std::fs::write(&file_path, b"file-body-payload").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        // 1. 307 redirect on ChunkedStream -> client refuses before following.
        let (mut s1, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s1);
        let mut drain = [0u8; 64];
        let _ = s1.read(&mut drain);
        let resp = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{addr}/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = s1.write_all(resp.as_bytes());
        drop(s1);

        // 2. 307 redirect on File body -> replays from open fd cleanly.
        let (mut s2, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s2);
        let mut body1 = [0u8; 17];
        let _ = s2.read_exact(&mut body1);
        let resp2 = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{addr}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let _ = s2.write_all(resp2.as_bytes());
        drop(s2);

        let (mut s3, _) = listener.accept().unwrap();
        let _ = read_http_req_head(&mut s3);
        let mut body2 = [0u8; 17];
        s3.read_exact(&mut body2).unwrap();
        assert_eq!(&body2, b"file-body-payload");
        let _ =
            s3.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });

    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let mut sreq = HttpRequest::get(format!("http://{addr}/redir-stream"));
    sreq.method = HttpMethod::Post;
    sreq.follow_redirects = true;
    sreq.body_source = Some(HttpBodySource::Stream);
    let sid = engine.open_stream(0, sreq, 4096).unwrap();
    engine.write_stream_chunk(1, sid, b"abc", true, |_| {});
    assert_eq!(
        cap.wait_closed(sid, Duration::from_secs(3)),
        Some(NvModStatus::InvalidArg)
    );

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let mut freq = HttpRequest::get(format!("http://{addr}/redir-file"));
    freq.method = HttpMethod::Post;
    freq.follow_redirects = true;
    freq.body_source = Some(HttpBodySource::File {
        path: file_path.to_string_lossy().into_owned(),
        offset: 0,
        length: None,
    });
    let resp = client.send(&freq).unwrap();
    assert_eq!(resp.body, b"ok");

    server.join().unwrap();
}

#[test]
fn p2_16_sse_and_ndjson_preserve_http_error_and_enforce_sse_max_event_bytes() {
    // 1. SseParser & SseStream enforce configurable max_event_bytes.
    let mut capped = SseParser::with_max_event_bytes(16);
    let err = capped
        .try_push_bytes(b"data: 0123456789abcdef0123456789\n\n")
        .unwrap_err();
    assert!(matches!(err, HttpError::ResponseTooLarge { limit: 16, .. }));

    let mut sse_stream = SseStream::with_max_event_bytes(
        std::io::Cursor::new(b"data: 0123456789abcdef0123456789\n\n"),
        16,
    );
    assert!(matches!(
        sse_stream.next_event(),
        Err(HttpError::ResponseTooLarge { limit: 16, .. })
    ));

    // 2. SseStream and NdjsonStream preserve HttpError::Cancelled from HttpResponseStream.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        for _ in 0..2 {
            if let Ok((mut s, _)) = listener.accept() {
                let _ = read_http_req_head(&mut s);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
                let _ = s.flush();
                thread::sleep(Duration::from_millis(400));
            }
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let c1 = Arc::new(AtomicBool::new(false));
    let raw1 = client
        .open_response_stream_cancellable(
            &HttpRequest::get(format!("http://{addr}/s1")),
            Arc::clone(&c1),
        )
        .unwrap();
    c1.store(true, Ordering::Release);
    let mut sse_s = SseStream::new(raw1);
    assert!(matches!(sse_s.next_event(), Err(HttpError::Cancelled)));

    let c2 = Arc::new(AtomicBool::new(false));
    let raw2 = client
        .open_response_stream_cancellable(
            &HttpRequest::get(format!("http://{addr}/s2")),
            Arc::clone(&c2),
        )
        .unwrap();
    c2.store(true, Ordering::Release);
    let mut nd_s = NdjsonStream::new(raw2, 1024);
    assert!(matches!(nd_s.next_line(), Err(HttpError::Cancelled)));

    let _ = server.join();
}
