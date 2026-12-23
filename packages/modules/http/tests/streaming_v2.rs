//! Comprehensive integration tests for `nativeview-http` v2 streaming:
//! - Credit-gated response backpressure (credits=0 stalls, refill resumes, >32 MiB bounded RAM)
//! - Streaming chunked request upload (`HttpBodySource::Stream` + `write_stream_chunk`)
//! - Lazy disk `Multipart` & `File` streaming (binary + UTF-8, offsets, custom/auto boundary)
//! - Pure-Rust WHATWG `SseParser` / `SseStream` / `ReconnectingSseStream` (BOM, split UTF-8, CR/LF/CRLF, `Last-Event-ID`)
//! - Pure-Rust `NdjsonParser` / `NdjsonStream` (split chunks, no trailing newline, blank lines, oversized line error)

use core::ffi::c_void;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_abi::codec::ByteReader;
use nativeview_abi::{
    HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken, set_rust_module_event_sink,
};
use nativeview_http::{
    DirectHttpEngine, HttpBodySource, HttpClient, HttpError, HttpHeader, HttpHybrid, HttpMethod,
    HttpMultipartPart, HttpMultipartSource, HttpRequest, HttpResponseHead, HttpTransactionMetrics,
    NV_MOD_HTTP_EVENT_RESPONSE_HEAD, NV_MOD_HTTP_EVENT_STREAM_CHUNK,
    NV_MOD_HTTP_EVENT_STREAM_CLOSED, NV_MOD_HTTP_SERVICE_ID, NdjsonParser, NdjsonStream,
    ReconnectingSseStream, SseEvent, SseParser, SseReconnectConfig, SseStream, SsrfPolicy,
};
use nativeview_test_support::loader_common::TempDirGuard;

static EVENT_SINK_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct CapturedStreamEvents {
    heads: Mutex<Vec<(u64, HttpResponseHead)>>,
    chunks: Mutex<Vec<(u64, Vec<u8>, bool)>>,
    closed: Mutex<Vec<(u64, NvModStatus, Option<HttpTransactionMetrics>)>>,
    bytes_delivered: AtomicUsize,
    cv: Condvar,
    notify_mu: Mutex<u64>,
}

impl CapturedStreamEvents {
    fn bump(&self) {
        let mut g = self.notify_mu.lock().unwrap();
        *g += 1;
        self.cv.notify_all();
    }

    fn wait_for(&self, timeout: Duration, mut pred: impl FnMut(&Self) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        let mut g = self.notify_mu.lock().unwrap();
        while !pred(self) {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (next, _) = self.cv.wait_timeout(g, rem.min(Duration::from_millis(25))).unwrap();
            g = next;
        }
        true
    }
}

unsafe extern "C" fn capture_http_event(
    ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    if service_id != NV_MOD_HTTP_SERVICE_ID {
        return NvModStatus::Ok.as_i32();
    }
    let cap = unsafe { &*ctx.cast::<CapturedStreamEvents>() };
    let bytes = if len == 0 || ptr.is_null() {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(ptr, len) }
    };
    let mut r = ByteReader::new(bytes);
    match event_id {
        NV_MOD_HTTP_EVENT_RESPONSE_HEAD => {
            if let (Ok(sid), Ok(head)) = (
                r.read_u64(),
                <HttpResponseHead as nativeview_abi::codec::NvDecode>::decode(&mut r),
            ) {
                cap.heads.lock().unwrap().push((sid, head));
                cap.bump();
            }
        }
        NV_MOD_HTTP_EVENT_STREAM_CHUNK => {
            if let (Ok(sid), Ok(chunk), Ok(eof)) = (
                r.read_u64(),
                <Vec<u8> as nativeview_abi::codec::NvDecode>::decode(&mut r),
                r.read_bool(),
            ) {
                cap.bytes_delivered.fetch_add(chunk.len(), Ordering::Relaxed);
                cap.chunks.lock().unwrap().push((sid, chunk, eof));
                cap.bump();
            }
        }
        NV_MOD_HTTP_EVENT_STREAM_CLOSED => {
            if let (Ok(sid), Ok(status), Ok(metrics)) = (
                r.read_u64(),
                <NvModStatus as nativeview_abi::codec::NvDecode>::decode(&mut r),
                <Option<HttpTransactionMetrics> as nativeview_abi::codec::NvDecode>::decode(&mut r),
            ) {
                cap.closed.lock().unwrap().push((sid, status, metrics));
                cap.bump();
            }
        }
        _ => {}
    }
    NvModStatus::Ok.as_i32()
}

struct SinkGuard(Arc<CapturedStreamEvents>);

impl SinkGuard {
    fn install() -> Self {
        let cap = Arc::new(CapturedStreamEvents::default());
        let ptr = Arc::as_ptr(&cap) as *mut c_void;
        set_rust_module_event_sink(NvDirectEventSink {
            sink_ctx: ptr,
            emit_fn: Some(capture_http_event),
        });
        Self(cap)
    }
}

impl Drop for SinkGuard {
    fn drop(&mut self) {
        set_rust_module_event_sink(NvDirectEventSink::EMPTY);
    }
}

#[test]
fn credit_gated_stream_stalls_at_zero_and_streams_33_mib_bounded() {
    let _serial = EVENT_SINK_LOCK.lock().unwrap();
    let guard = SinkGuard::install();
    let cap = Arc::clone(&guard.0);

    // 33 MiB payload (> 32 MiB) to prove streaming works cleanly beyond the 16 MiB buffered cap.
    const TOTAL_BYTES: usize = 33 * 1024 * 1024;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().unwrap();

    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut req_buf = [0u8; 1024];
        let _ = stream.read(&mut req_buf);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {TOTAL_BYTES}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).unwrap();
        let mut chunk = vec![0u8; 64 * 1024];
        let mut sent = 0usize;
        while sent < TOTAL_BYTES {
            let n = (TOTAL_BYTES - sent).min(chunk.len());
            for (i, b) in chunk[..n].iter_mut().enumerate() {
                *b = ((sent + i) % 251) as u8;
            }
            if stream.write_all(&chunk[..n]).is_err() {
                break;
            }
            sent += n;
        }
        let _ = stream.flush();
    });

    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let mut req = HttpRequest::get(format!("http://{addr}/big"));
    req.timeout_ms = 30_000;

    // Open with ZERO initial read credits -> head arrives, body MUST stall at 0 bytes.
    let sid = engine
        .open_stream(0, req, 0)
        .expect("open_stream succeeds");
    assert!(
        cap.wait_for(Duration::from_secs(3), |c| !c.heads.lock().unwrap().is_empty()),
        "response_head must arrive even when initial_read_credits == 0"
    );
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        cap.bytes_delivered.load(Ordering::Relaxed),
        0,
        "backpressure violated: bytes delivered while credits == 0"
    );

    // Grant 128 KiB and verify delivered bytes never exceed granted window.
    engine.grant_read_credits(sid, 128 * 1024).unwrap();
    assert!(cap.wait_for(Duration::from_secs(3), |c| {
        c.bytes_delivered.load(Ordering::Relaxed) >= 128 * 1024
    }));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(
        cap.bytes_delivered.load(Ordering::Relaxed),
        128 * 1024,
        "delivered bytes must not overshoot granted credit window"
    );

    // Refill incrementally until EOF while verifying exact byte content and discarding chunks so RAM stays tiny.
    let mut verified_offset = 0usize;
    let drain_and_verify = |verified_offset: &mut usize| {
        let drained: Vec<_> = {
            let mut q = cap.chunks.lock().unwrap();
            std::mem::take(&mut *q)
        };
        for (ev_sid, data, _eof) in drained {
            assert_eq!(ev_sid, sid);
            for &b in &data {
                assert_eq!(
                    b,
                    (*verified_offset % 251) as u8,
                    "corrupted byte at offset {}",
                    *verified_offset
                );
                *verified_offset += 1;
            }
        }
    };
    drain_and_verify(&mut verified_offset);

    while verified_offset < TOTAL_BYTES {
        let grant = (TOTAL_BYTES - verified_offset).min(1024 * 1024) as u32;
        engine.grant_read_credits(sid, grant).unwrap();
        let target = verified_offset + grant as usize;
        assert!(
            cap.wait_for(Duration::from_secs(10), |c| {
                c.bytes_delivered.load(Ordering::Relaxed) >= target
                    || !c.closed.lock().unwrap().is_empty()
            }),
            "timed out waiting for stream progress at {verified_offset}/{TOTAL_BYTES}"
        );
        drain_and_verify(&mut verified_offset);
    }
    // Grant 1 byte so EOF read completes cleanly.
    let _ = engine.grant_read_credits(sid, 64);
    assert!(
        cap.wait_for(Duration::from_secs(5), |c| !c.closed.lock().unwrap().is_empty()),
        "stream_closed event must arrive at EOF"
    );
    drain_and_verify(&mut verified_offset);
    assert_eq!(verified_offset, TOTAL_BYTES);

    let closed = cap.closed.lock().unwrap();
    assert_eq!(closed[0].0, sid);
    assert_eq!(closed[0].1, NvModStatus::Ok);
    let metrics = closed[0].2.as_ref().expect("metrics present");
    assert_eq!(metrics.response_decoded_bytes, TOTAL_BYTES as u64);

    server.join().unwrap();
}

#[test]
fn cancel_stream_unblocks_stalled_zero_credit_stream() {
    let _serial = EVENT_SINK_LOCK.lock().unwrap();
    let guard = SinkGuard::install();
    let cap = Arc::clone(&guard.0);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n");
            let _ = stream.write_all(&[b'x'; 4096]);
            thread::sleep(Duration::from_secs(3));
        }
    });

    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let sid = engine
        .open_stream(0, HttpRequest::get(format!("http://{addr}/stall")), 0)
        .unwrap();
    assert!(cap.wait_for(Duration::from_secs(3), |c| !c.heads.lock().unwrap().is_empty()));

    let start = Instant::now();
    engine.cancel_stream(sid).unwrap();
    assert!(cap.wait_for(Duration::from_secs(2), |c| !c.closed.lock().unwrap().is_empty()));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(cap.closed.lock().unwrap()[0].1, NvModStatus::Cancelled);

    drop(engine);
    let _ = server.join();
}

#[test]
fn streaming_chunked_request_upload_via_write_stream_chunk() {
    let _serial = EVENT_SINK_LOCK.lock().unwrap();
    let guard = SinkGuard::install();
    let cap = Arc::clone(&guard.0);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut raw = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            if raw.windows(5).any(|w| w == b"0\r\n\r\n") {
                break;
            }
        }
        let text = String::from_utf8_lossy(&raw).into_owned();
        assert!(text.to_ascii_lowercase().contains("transfer-encoding: chunked"));
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            text.len(),
            text
        );
        stream.write_all(resp.as_bytes()).unwrap();
    });

    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let mut req = HttpRequest::get(format!("http://{addr}/push"));
    req.method = HttpMethod::Post;
    req.body_source = Some(HttpBodySource::Stream);

    let sid = engine.open_stream(0, req, 64 * 1024).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    engine.write_stream_chunk(1, sid, b"hello ", false, {
        let tx = tx.clone();
        move |r| {
            let _ = tx.send(r);
        }
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), Ok(()));

    engine.write_stream_chunk(2, sid, b"chunked world!", true, move |r| {
        let _ = tx.send(r);
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), Ok(()));

    assert!(cap.wait_for(Duration::from_secs(3), |c| !c.closed.lock().unwrap().is_empty()));
    assert_eq!(cap.closed.lock().unwrap()[0].1, NvModStatus::Ok);
    let body: Vec<u8> = cap
        .chunks
        .lock()
        .unwrap()
        .iter()
        .flat_map(|(_, b, _)| b.iter().copied())
        .collect();
    let body_str = String::from_utf8_lossy(&body);
    assert!(body_str.contains("hello "));
    assert!(body_str.contains("chunked world!"));
    server.join().unwrap();
}

#[test]
fn multipart_file_streaming_and_file_slice_upload_edge_cases() {
    let tmp = TempDirGuard::new("http-v2-multipart");
    let bin_path = tmp.path().join("blob.bin");
    let mut bin_data = Vec::with_capacity(128 * 1024);
    for i in 0..(128 * 1024) {
        bin_data.push((i % 256) as u8);
    }
    std::fs::write(&bin_path, &bin_data).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let received = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let rec_srv = Arc::clone(&received);

    let server = thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            let mut expected_total: Option<usize> = None;
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if expected_total.is_none()
                    && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let hdr = core::str::from_utf8(&raw[..pos]).unwrap();
                    let cl = hdr
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    expected_total = Some(pos + 4 + cl);
                }
                if let Some(tot) = expected_total
                    && raw.len() >= tot
                {
                    break;
                }
            }
            rec_srv.lock().unwrap().push(raw);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);

    // 1. Multipart with UTF-8 field + sliced binary file part + explicit boundary.
    let mut mp_req = HttpRequest::get(format!("http://{addr}/upload-mp"));
    mp_req.method = HttpMethod::Post;
    mp_req.body_source = Some(HttpBodySource::Multipart {
        boundary: Some("NVTestBoundary123".into()),
        parts: vec![
            HttpMultipartPart {
                name: "caption".into(),
                filename: None,
                content_type: Some("text/plain; charset=utf-8".into()),
                headers: Vec::new(),
                source: HttpMultipartSource::Bytes("Hello 🦀 UTF-8".as_bytes().to_vec()),
            },
            HttpMultipartPart {
                name: "attachment".into(),
                filename: Some("slice.bin".into()),
                content_type: Some("application/octet-stream".into()),
                headers: vec![HttpHeader {
                    name: "X-Part-Check".into(),
                    value: "yes".into(),
                }],
                source: HttpMultipartSource::File {
                    path: bin_path.to_string_lossy().into_owned(),
                    offset: 1024,
                    length: Some(65_536),
                },
            },
        ],
    });
    let resp1 = client.send(&mp_req).expect("multipart send");
    assert_eq!(resp1.status, 200);

    // 2. Direct file slice upload with auto-length.
    let mut file_req = HttpRequest::get(format!("http://{addr}/upload-file"));
    file_req.method = HttpMethod::Put;
    file_req.body_source = Some(HttpBodySource::File {
        path: bin_path.to_string_lossy().into_owned(),
        offset: 100,
        length: Some(4096),
    });
    let resp2 = client.send(&file_req).expect("file send");
    assert_eq!(resp2.status, 200);

    server.join().unwrap();

    let captured = received.lock().unwrap();
    let mp_raw = &captured[0];
    let split = mp_raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let mp_head = core::str::from_utf8(&mp_raw[..split]).unwrap();
    let mp_body = &mp_raw[split + 4..];
    assert!(mp_head.contains("Content-Type: multipart/form-data; boundary=NVTestBoundary123"));
    assert!(mp_body.windows("Hello 🦀 UTF-8".len()).any(|w| w == "Hello 🦀 UTF-8".as_bytes()));
    assert!(mp_body.windows(65_536).any(|w| w == &bin_data[1024..1024 + 65_536]));
    assert!(mp_body.ends_with(b"--NVTestBoundary123--\r\n"));

    let file_raw = &captured[1];
    let fsplit = file_raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    assert_eq!(&file_raw[fsplit + 4..], &bin_data[100..100 + 4096]);

    // 3. Validation errors: conflicting body + body_source, out-of-bounds offset.
    let mut bad = HttpRequest::post(format!("http://{addr}/bad"), b"inline".to_vec());
    bad.body_source = Some(HttpBodySource::Empty);
    assert!(matches!(client.send(&bad), Err(HttpError::InvalidRequest(_))));

    let mut bad_offset = HttpRequest::get(format!("http://{addr}/bad2"));
    bad_offset.method = HttpMethod::Post;
    bad_offset.body_source = Some(HttpBodySource::File {
        path: bin_path.to_string_lossy().into_owned(),
        offset: 999_999,
        length: None,
    });
    assert!(matches!(client.send(&bad_offset), Err(HttpError::InvalidRequest(_))));
}

#[test]
fn sse_parser_covers_bom_split_utf8_crlf_comments_retry_id_and_reconnect() {
    // 1. Feed byte-by-byte to stress split BOM, split multi-byte UTF-8, split CRLF, comments,
    //    multi-line data, id with NUL (ignored), retry numeric vs invalid, and unterminated tail.
    let raw = concat!(
        "\u{FEFF}",
        ": a comment line\r\n",
        "event: token\r\n",
        "id: 42\r",
        "retry: 150\n",
        "data: hello 🦀\r\n",
        "data:  world 日本語\n",
        "\r\n",
        "id: bad\0id\n",
        "retry: abc\n",
        "data:second\r\r",
        "data: unterminated-without-blank-line"
    );

    let mut parser = SseParser::new();
    for b in raw.as_bytes() {
        parser.push_bytes(&[*b]);
    }
    parser.finish();

    let ev1 = parser.next_event().expect("first event");
    assert_eq!(
        ev1,
        SseEvent {
            event: "token".into(),
            data: "hello 🦀\n world 日本語".into(),
            id: "42".into(),
            retry_ms: Some(150),
        }
    );

    let ev2 = parser.next_event().expect("second event");
    assert_eq!(ev2.event, "message");
    assert_eq!(ev2.data, "second");
    // NUL id was ignored so `42` persisted; invalid retry ignored so `150` persisted.
    assert_eq!(ev2.id, "42");
    assert_eq!(ev2.retry_ms, Some(150));
    // Unterminated event must not dispatch on EOF.
    assert!(parser.next_event().is_none());

    // 2. SseStream over std::io::Cursor.
    let mut stream = SseStream::new(std::io::Cursor::new(b"data: one\n\ndata: two\n\n"));
    assert_eq!(stream.next_event().unwrap().unwrap().data, "one");
    assert_eq!(stream.next_event().unwrap().unwrap().data, "two");
    assert!(stream.next_event().unwrap().is_none());

    // 3. Live loopback ReconnectingSseStream verifying `Last-Event-ID` header on reconnect.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_last_ids = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let seen_srv = Arc::clone(&seen_last_ids);

    let server = thread::spawn(move || {
        for attempt in 0..2 {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).unwrap();
            let req_text = String::from_utf8_lossy(&buf[..n]);
            let last_id = req_text.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("last-event-id")
                    .then(|| v.trim().to_owned())
            });
            seen_srv.lock().unwrap().push(last_id);
            let body = if attempt == 0 {
                "retry: 10\nid: seq-1\ndata: first-hop\n\n"
            } else {
                "id: seq-2\ndata: resumed-hop\n\n"
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).unwrap();
        }
    });

    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let cancel = AtomicBool::new(false);
    let mut sse = ReconnectingSseStream::connect(
        &client,
        HttpRequest::get(format!("http://{addr}/events")),
        SseReconnectConfig {
            enabled: true,
            max_reconnects: 1,
            default_retry_ms: 10,
        },
        &cancel,
    )
    .expect("connect SSE");

    let e1 = sse.next_event().unwrap().unwrap();
    assert_eq!(e1.id, "seq-1");
    assert_eq!(e1.data, "first-hop");
    let e2 = sse.next_event().unwrap().unwrap();
    assert_eq!(e2.id, "seq-2");
    assert_eq!(e2.data, "resumed-hop");
    assert!(sse.next_event().unwrap().is_none());

    server.join().unwrap();
    let ids = seen_last_ids.lock().unwrap();
    assert_eq!(*ids, vec![None, Some("seq-1".to_owned())]);
}

#[test]
fn ndjson_parser_and_stream_edge_cases() {
    let mut parser = NdjsonParser::new(32);
    parser.push_bytes(b"{\"a\":1}\r\n\n   \n{\"b\":").unwrap();
    assert_eq!(parser.next_line().as_deref(), Some("{\"a\":1}"));
    assert_eq!(parser.next_line(), None);

    // No trailing newline flushed cleanly on finish().
    parser.push_bytes(b"2}").unwrap();
    assert_eq!(parser.next_line(), None);
    parser.finish().unwrap();
    assert_eq!(parser.next_line().as_deref(), Some("{\"b\":2}"));
    assert_eq!(parser.next_line(), None);

    // Oversized line fails immediately with ResponseTooLarge.
    let mut strict = NdjsonParser::new(10);
    let err = strict.push_bytes(b"{\"oversized\":12345}").unwrap_err();
    assert!(matches!(err, HttpError::ResponseTooLarge { limit: 10, .. }));

    // NdjsonStream over io::Cursor.
    let mut stream = NdjsonStream::new(
        std::io::Cursor::new(b"{\"x\":1}\n\n{\"x\":2}"),
        1024,
    );
    assert_eq!(stream.next_line().unwrap().as_deref(), Some("{\"x\":1}"));
    assert_eq!(stream.next_line().unwrap().as_deref(), Some("{\"x\":2}"));
    assert_eq!(stream.next_line().unwrap(), None);
}
