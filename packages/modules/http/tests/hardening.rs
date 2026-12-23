//! Targeted adversarial hardening tests for P0/P1/P2 findings in `nativeview-http`:
//! header caps, premature EOF, 1xx interim responses, 3xx body/method semantics, Transfer-Encoding
//! & Content-Encoding strictness, MultiGzDecoder, leading `+` rejection, up-front request header
//! validation, DirectHttpEngine panic/self-drop/duplicate-id/wire-cancel safety, and clock overflow.

#![cfg(not(target_arch = "wasm32"))]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::GzEncoder;
use nativeview_abi::NvModStatus;
use nativeview_abi::codec::TransportError;
use nativeview_http::{
    DirectHttpEngine, HttpAsyncBackend, HttpClient, HttpClientConfig, HttpError, HttpHeader,
    HttpHybrid, HttpMethod, HttpRequest, MAX_RESPONSE_HEADERS, SsrfPolicy,
    dispatch_http_wire_async,
};

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    nb.is_empty() || hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

fn read_request(stream: &mut std::net::TcpStream) -> String {
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn spawn_raw_server(
    responses: Vec<Vec<u8>>,
) -> (
    std::net::SocketAddr,
    Arc<Mutex<Vec<String>>>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local_addr");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rec_srv = Arc::clone(&recorded);
    let handle = thread::spawn(move || {
        for raw_resp in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let req = read_request(&mut stream);
            rec_srv.lock().expect("lock").push(req);
            let _ = stream.write_all(&raw_resp);
            let _ = stream.flush();
        }
    });
    (addr, recorded, handle)
}

#[test]
fn rejects_excess_response_headers_and_premature_eof_before_terminator() {
    // 1. 129 response headers (> MAX_RESPONSE_HEADERS = 128) must fail with MalformedResponse.
    let mut too_many = String::from("HTTP/1.1 200 OK\r\n");
    for i in 0..=MAX_RESPONSE_HEADERS {
        too_many.push_str(&format!("X-H-{i}: v{i}\r\n"));
    }
    too_many.push_str("\r\nbody");

    // 2. Premature TCP EOF before blank-line header terminator must fail with MalformedResponse.
    let premature_eof = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n".to_vec();

    // 3. Exactly MAX_RESPONSE_HEADERS headers + blank-line terminator succeeds.
    let mut exact = String::from("HTTP/1.1 200 OK\r\n");
    for i in 0..(MAX_RESPONSE_HEADERS - 1) {
        exact.push_str(&format!("X-Ok-{i}: v{i}\r\n"));
    }
    exact.push_str("Content-Length: 2\r\n\r\nok");

    let (addr, _, srv) = spawn_raw_server(vec![
        too_many.into_bytes(),
        premature_eof,
        exact.into_bytes(),
    ]);
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/too-many"))),
        Err(HttpError::MalformedResponse(_))
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/eof"))),
        Err(HttpError::MalformedResponse(_))
    ));
    let ok = client
        .send(&HttpRequest::get(format!("http://{addr}/exact")))
        .expect("exact MAX_RESPONSE_HEADERS must succeed");
    assert_eq!(ok.headers.len(), MAX_RESPONSE_HEADERS);
    assert_eq!(ok.body, b"ok");
    let _ = srv.join();
}

#[test]
fn loops_past_1xx_interim_responses_and_caps_excess_1xx() {
    let with_interims = concat!(
        "HTTP/1.1 100 Continue\r\n\r\n",
        "HTTP/1.1 103 Early Hints\r\nLink: </app.css>; rel=preload\r\n\r\n",
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nfinal"
    )
    .as_bytes()
    .to_vec();

    let mut too_many_1xx = Vec::new();
    for _ in 0..10 {
        too_many_1xx.extend_from_slice(b"HTTP/1.1 103 Early Hints\r\n\r\n");
    }
    too_many_1xx.extend_from_slice(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");

    let (addr, _, srv) = spawn_raw_server(vec![with_interims, too_many_1xx]);
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    let resp = client
        .send(&HttpRequest::get(format!("http://{addr}/interim")))
        .expect("100 + 103 followed by 200 must succeed");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"final");

    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/too-many-1xx"))),
        Err(HttpError::MalformedResponse(_))
    ));
    let _ = srv.join();
}

#[test]
fn redirect_body_preservation_303_head_and_representation_header_stripping() {
    let responses = vec![
        // 1. 300 Multiple Choices retains body even when follow_redirects=true.
        b"HTTP/1.1 300 Multiple Choices\r\nContent-Length: 7\r\nConnection: close\r\n\r\nchoices".to_vec(),
        // 2. 302 with follow_redirects=false retains body.
        b"HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 6\r\nConnection: close\r\n\r\nmanual".to_vec(),
        // 3a. 303 to HEAD preserves HEAD method.
        b"HTTP/1.1 303 See Other\r\nLocation: /head-landed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        // 3b. Final HEAD response (must preserve Content-Length & Content-Encoding without decompressing).
        b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 99999999\r\nConnection: close\r\n\r\n".to_vec(),
        // 4a. 303 to POST switches to GET and strips Content-Type/Length/Encoding/Language.
        b"HTTP/1.1 303 See Other\r\nLocation: /post-landed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        // 4b. Final GET response.
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec(),
    ];

    let (addr, recorded, srv) = spawn_raw_server(responses);
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    let r300 = client
        .send(&HttpRequest::get(format!("http://{addr}/choices")))
        .expect("300 response");
    assert_eq!(r300.status, 300);
    assert_eq!(r300.body, b"choices");

    let mut no_follow = HttpRequest::get(format!("http://{addr}/manual"));
    no_follow.follow_redirects = false;
    let r302 = client.send(&no_follow).expect("302 manual response");
    assert_eq!(r302.status, 302);
    assert_eq!(r302.body, b"manual");

    let mut head_req = HttpRequest::get(format!("http://{addr}/head"));
    head_req.method = HttpMethod::Head;
    let head_resp = client.send(&head_req).expect("HEAD 303 redirect");
    assert_eq!(head_resp.status, 200);
    assert!(head_resp.body.is_empty());
    assert_eq!(head_resp.header("content-encoding"), Some("gzip"));
    assert_eq!(head_resp.header("content-length"), Some("99999999"));

    let mut post_req = HttpRequest::post(format!("http://{addr}/post"), b"payload".to_vec());
    post_req.follow_redirects = true;
    post_req.headers = vec![
        HttpHeader {
            name: "Content-Type".into(),
            value: "application/octet-stream".into(),
        },
        HttpHeader {
            name: "Content-Encoding".into(),
            value: "gzip".into(),
        },
        HttpHeader {
            name: "Content-Language".into(),
            value: "en-US".into(),
        },
        HttpHeader {
            name: "X-Keep".into(),
            value: "yes".into(),
        },
    ];
    let post_resp = client.send(&post_req).expect("POST 303 redirect");
    assert_eq!(post_resp.body, b"ok");

    let _ = srv.join();
    let reqs = recorded.lock().expect("lock");
    assert!(
        reqs[3].starts_with("HEAD /head-landed HTTP/1.1"),
        "303 must preserve HEAD, saw: {}",
        reqs[3]
    );
    let post_landed = &reqs[5];
    assert!(
        post_landed.starts_with("GET /post-landed HTTP/1.1"),
        "303 POST must switch to GET, saw: {post_landed}"
    );
    assert!(!contains_ascii_ci(post_landed, "content-type:"));
    assert!(!contains_ascii_ci(post_landed, "content-encoding:"));
    assert!(!contains_ascii_ci(post_landed, "content-language:"));
    assert!(!contains_ascii_ci(post_landed, "content-length:"));
    assert!(contains_ascii_ci(post_landed, "x-keep: yes"));
}

#[test]
fn validates_transfer_encoding_content_encoding_multi_gzip_plus_signs_and_compressed_cap() {
    // Multi-member gzip payload (two concatenated gzip streams).
    let mut member1 = GzEncoder::new(Vec::new(), Compression::default());
    member1.write_all(b"part-one-").expect("m1");
    let mut multi_gz = member1.finish().expect("m1 finish");
    let mut member2 = GzEncoder::new(Vec::new(), Compression::default());
    member2.write_all(b"part-two").expect("m2");
    multi_gz.extend_from_slice(&member2.finish().expect("m2 finish"));

    let multi_gz_resp = [
        format!(
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nX-Keep: 1\r\nConnection: close\r\n\r\n",
            multi_gz.len()
        )
        .into_bytes(),
        multi_gz,
    ]
    .concat();

    // Compressed EOF-delimited body exceeding raw_cap (max_bytes=16 -> raw_cap=16+65536) must report limit=16.
    // Use a valid RFC 1952 gzip header with FCOMMENT (0x10) and > 64 KiB of comment bytes so
    // MultiGzDecoder keeps pulling raw bytes until BoundedEofReader enforces raw_cap.
    let mut huge_gz = vec![0x1f, 0x8b, 0x08, 0x10, 0, 0, 0, 0, 0, 0xff];
    huge_gz.resize(huge_gz.len() + 70 * 1024, b'a');
    huge_gz.push(0);
    let huge_gz_eof = [
        b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nConnection: close\r\n\r\n".to_vec(),
        huge_gz,
    ]
    .concat();

    let responses = vec![
        // 1. Unsupported Transfer-Encoding: gzip, chunked
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\nConnection: close\r\n\r\n0\r\n\r\n".to_vec(),
        // 2. Duplicate Transfer-Encoding: chunked, chunked
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked, chunked\r\nConnection: close\r\n\r\n0\r\n\r\n".to_vec(),
        // 3. Duplicate Content-Encoding headers
        b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Encoding: gzip\r\nContent-Length: 0\r\n\r\n".to_vec(),
        // 4. Leading '+' in Content-Length
        b"HTTP/1.1 200 OK\r\nContent-Length: +5\r\n\r\nhello".to_vec(),
        // 5. Leading '+' in chunk size
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n+5\r\nhello\r\n0\r\n\r\n".to_vec(),
        // 6. Multi-member gzip + stale header stripping
        multi_gz_resp,
        // 7. Compressed EOF body exceeding raw_cap reports max_bytes as limit
        huge_gz_eof,
    ];

    let (addr, _, srv) = spawn_raw_server(responses);
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/te-gzip"))),
        Err(HttpError::MalformedResponse(_))
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/te-dup"))),
        Err(HttpError::MalformedResponse(_))
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/ce-dup"))),
        Err(HttpError::Decompression(_))
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/cl-plus"))),
        Err(HttpError::MalformedResponse(_))
    ));
    assert!(matches!(
        client.send(&HttpRequest::get(format!("http://{addr}/chunk-plus"))),
        Err(HttpError::MalformedResponse(_))
    ));

    let gz = client
        .send(&HttpRequest::get(format!("http://{addr}/multi-gz")))
        .expect("multi-member gzip must decode");
    assert_eq!(gz.body, b"part-one-part-two");
    assert!(
        gz.header("content-encoding").is_none(),
        "stale Content-Encoding must be stripped after auto-decompression"
    );
    assert!(
        gz.header("content-length").is_none(),
        "stale compressed Content-Length must be stripped after auto-decompression"
    );
    assert_eq!(gz.header("x-keep"), Some("1"));

    let mut capped = HttpRequest::get(format!("http://{addr}/huge-gz-eof"));
    capped.max_response_bytes = 16;
    assert!(matches!(
        client.send(&capped),
        Err(HttpError::ResponseTooLarge { limit: 16, .. })
    ));

    let _ = srv.join();
}

#[test]
fn request_headers_are_validated_upfront_before_dialing_and_duration_max_does_not_panic() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let addr = listener.local_addr().expect("addr");

    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        default_timeout: Duration::MAX,
        ..HttpClientConfig::default()
    });

    let mut bad = HttpRequest::get(format!("http://{addr}/never-dialed"));
    bad.headers.push(HttpHeader {
        name: "X-Bad".into(),
        value: "evil\r\nInjected: 1".into(),
    });
    assert!(matches!(
        client.send(&bad),
        Err(HttpError::InvalidHeader(_))
    ));
    assert!(
        listener.accept().is_err(),
        "invalid request header must fail before opening TCP connection"
    );
}

#[test]
fn direct_engine_survives_callback_panic_rejects_duplicate_id_supports_wire_cancel_and_self_drop() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let release_stall = Arc::new(AtomicBool::new(false));
    let release_srv = Arc::clone(&release_stall);
    let stalled_accepted = Arc::new(AtomicUsize::new(0));
    let acc_srv = Arc::clone(&stalled_accepted);

    let srv = thread::spawn(move || {
        let mut conn_handles = Vec::new();
        for _ in 0..5 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let release_conn = Arc::clone(&release_srv);
            let acc_conn = Arc::clone(&acc_srv);
            conn_handles.push(thread::spawn(move || {
                let req = read_request(&mut stream);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if path.starts_with("/stall") {
                    acc_conn.fetch_add(1, Ordering::Release);
                    while !release_conn.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(10));
                    }
                } else {
                    let resp =
                        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
            }));
        }
        for h in conn_handles {
            let _ = h.join();
        }
    });

    // 1. Single-worker engine survives a panicking `on_done` callback and serves the next request.
    let engine = Arc::new(DirectHttpEngine::with_pool(
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback),
        1,
        8,
    ));
    let (panic_done_tx, panic_done_rx) = mpsc::channel();
    engine.send(
        HttpRequest::get(format!("http://{addr}/ok1")),
        Box::new(move |_| {
            let _ = panic_done_tx.send(());
            panic!("intentional callback panic");
        }),
    );
    panic_done_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("panicking callback executed");

    let (ok_tx, ok_rx) = mpsc::channel();
    engine.send(
        HttpRequest::get(format!("http://{addr}/ok2")),
        Box::new(move |res| {
            let _ = ok_tx.send(res);
        }),
    );
    let resp = ok_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("worker survived panic")
        .expect("second request ok");
    assert_eq!(resp.body, b"ok");
    assert_eq!(engine.inflight_count(), 0);

    // 2. Wire cancel (`method_id == 0`, 8-byte LE cancel_id) cancels an in-flight request,
    //    and invalid payload length returns TransportError::Invalid.
    let (bad_cancel_tx, bad_cancel_rx) = mpsc::channel();
    let mut engine_ref = &*engine;
    dispatch_http_wire_async(
        &mut engine_ref,
        1,
        0,
        &[1, 2, 3],
        Box::new(move |r| {
            let _ = bad_cancel_tx.send(r.map(|b| b.to_vec()));
        }),
    );
    assert!(matches!(
        bad_cancel_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("bad cancel reply"),
        Err(TransportError::Invalid(_))
    ));

    let (stall_tx, stall_rx) = mpsc::channel();
    let mut stall_req = HttpRequest::get(format!("http://{addr}/stall1"));
    stall_req.timeout_ms = 30_000;
    let cancel_id = engine
        .send(
            stall_req,
            Box::new(move |res| {
                let _ = stall_tx.send(res);
            }),
        )
        .expect("stall request id");

    let t_wait = Instant::now();
    while stalled_accepted.load(Ordering::Acquire) < 1 && t_wait.elapsed() < Duration::from_secs(2)
    {
        thread::sleep(Duration::from_millis(5));
    }

    let (wire_ok_tx, wire_ok_rx) = mpsc::channel();
    dispatch_http_wire_async(
        &mut engine_ref,
        2,
        0,
        &cancel_id.to_le_bytes(),
        Box::new(move |r| {
            let _ = wire_ok_tx.send(r.map(|b| b.to_vec()));
        }),
    );
    assert!(matches!(
        wire_ok_rx.recv_timeout(Duration::from_secs(1)).expect("wire cancel ack"),
        Ok(ref b) if b.is_empty()
    ));
    assert_eq!(
        stall_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("wire-cancelled"),
        Err(NvModStatus::Cancelled)
    );
    drop(engine);

    // 3. Duplicate in-flight request_id via HttpHybrid::send is rejected with InvalidArg
    //    without clobbering the original request's cancel token.
    let mut hybrid = DirectHttpEngine::with_pool(
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback),
        2,
        8,
    );
    let (orig_tx, orig_rx) = mpsc::channel();
    let mut stall_req2 = HttpRequest::get(format!("http://{addr}/stall2"));
    stall_req2.timeout_ms = 30_000;
    HttpHybrid::send(&mut hybrid, 777, stall_req2, move |res| {
        let _ = orig_tx.send(res);
    });
    let t_wait2 = Instant::now();
    while stalled_accepted.load(Ordering::Acquire) < 2 && t_wait2.elapsed() < Duration::from_secs(2)
    {
        thread::sleep(Duration::from_millis(5));
    }

    let (dup_tx, dup_rx) = mpsc::channel();
    HttpHybrid::send(
        &mut hybrid,
        777,
        HttpRequest::get(format!("http://{addr}/ok-dup")),
        move |res| {
            let _ = dup_tx.send(res);
        },
    );
    assert_eq!(
        dup_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("dup rejected"),
        Err(NvModStatus::InvalidArg)
    );
    // Original cancel token for 777 must still work!
    HttpHybrid::send_cancel(&mut hybrid, 777);
    assert_eq!(
        orig_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("orig cancelled"),
        Err(NvModStatus::Cancelled)
    );
    drop(hybrid);

    // 4. Dropping the final Arc<DirectHttpEngine> inside a worker's own on_done callback must NOT deadlock.
    let self_drop_engine = Arc::new(DirectHttpEngine::with_pool(
        HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback),
        1,
        4,
    ));
    let holder = Arc::new(Mutex::new(Some(Arc::clone(&self_drop_engine))));
    let holder_cb = Arc::clone(&holder);
    let (done_tx, done_rx) = mpsc::channel();
    self_drop_engine.send(
        HttpRequest::get(format!("http://{addr}/self-drop")),
        Box::new(move |res| {
            let engine_owned = holder_cb.lock().expect("lock").take();
            drop(engine_owned);
            let _ = done_tx.send(res.map(|r| r.status));
        }),
    );
    drop(self_drop_engine);
    assert_eq!(
        done_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("self-drop must not deadlock"),
        Ok(200)
    );

    release_stall.store(true, Ordering::Release);
    let _ = srv.join();
}

#[test]
fn connect_cancellation_aborts_promptly_without_stalling_for_connect_timeout() {
    // 1. Pre-cancelled flag aborts before dialing a listening loopback server.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let addr = listener.local_addr().expect("addr");
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let cancel = AtomicBool::new(true);
    let err = client
        .send_cancellable(
            &HttpRequest::get(format!("http://{addr}/cancelled")),
            &cancel,
        )
        .expect_err("pre-cancelled must fail");
    assert_eq!(err, HttpError::Cancelled);
    assert!(
        listener.accept().is_err(),
        "pre-cancelled request must not dial"
    );

    // 2. Cancelling a long connect attempt to a non-routable TEST-NET-1 IP must return
    //    promptly (< 2s) rather than stalling for the 10s connect timeout.
    let blackhole_client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowAll,
        connect_timeout: Duration::from_secs(10),
        default_timeout: Duration::from_secs(15),
        ..HttpClientConfig::default()
    });
    let cancel2 = Arc::new(AtomicBool::new(false));
    let cancel2_bg = Arc::clone(&cancel2);
    let flipper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        cancel2_bg.store(true, Ordering::Release);
    });
    let t0 = Instant::now();
    let res =
        blackhole_client.send_cancellable(&HttpRequest::get("http://192.0.2.1:81/"), &cancel2);
    let elapsed = t0.elapsed();
    let _ = flipper.join();
    assert!(res.is_err(), "TEST-NET-1 dial must not succeed");
    assert!(
        elapsed < Duration::from_secs(2),
        "interruptible connect must not stall for 10s connect_timeout, elapsed={elapsed:?}"
    );
    // If the host has a default route (so the SYN hangs), cancellation must fire as HttpError::Cancelled.
    // On offline/sandboxed hosts without a route, the kernel may return immediate ENETUNREACH (HttpError::Io).
    assert!(
        matches!(res, Err(HttpError::Cancelled) | Err(HttpError::Io(_))),
        "expected Cancelled or immediate Io error, got {res:?}"
    );
}
