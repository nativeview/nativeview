//! Operation lifecycles: which time limits apply, pause/cancel races, partial-file ownership, and
//! what redirects, cookies, and sessions may retain.

#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;
use nativeview_http::{
    CookieJar, DirectHttpEngine, DownloadRequest, HttpBodySource, HttpCacheConfig, HttpCachePolicy,
    HttpClient, HttpClientConfig, HttpConflictPolicy, HttpCookieConfig, HttpCookieMode, HttpError,
    HttpHeader, HttpHybrid, HttpMethod, HttpRequest, HttpTransferMode, HttpTransferState,
    ResumeToken, ResumeTransferRequest, SsrfPolicy, UploadRequest, default_session_config,
    parse_url,
};
use nativeview_test_support::loader_common::TempDirGuard;

mod support;
use support::{EventSinkGuard, read_http_req_head};

const WAIT: Duration = Duration::from_secs(5);

/// Serves each connection on its own thread until the test process ends.
fn serve(handler: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let handler = Arc::clone(&handler);
            thread::spawn(move || {
                if let Some(head) = read_http_req_head(&mut stream) {
                    handler(&head, &mut stream);
                }
            });
        }
    });
    base
}

fn dribble(stream: &mut TcpStream, head: &str, chunk: &[u8], count: usize, gap: Duration) {
    let _ = stream.write_all(head.as_bytes());
    for _ in 0..count {
        thread::sleep(gap);
        if stream.write_all(chunk).is_err() {
            return;
        }
    }
}

fn short_default_client() -> HttpClient {
    HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        default_timeout: Duration::from_millis(250),
        ..HttpClientConfig::default()
    })
}

fn download_request(id: &str, url: String, dest: &std::path::Path) -> DownloadRequest {
    DownloadRequest {
        transfer_id: Some(id.into()),
        url,
        method: HttpMethod::Get,
        headers: Vec::new(),
        dest_path: dest.to_string_lossy().into_owned(),
        conflict_policy: HttpConflictPolicy::Overwrite,
        expected_sha256: None,
        mode: HttpTransferMode::Foreground,
        constraints: None,
        timeout_ms: 0,
    }
}

fn resume_request(id: &str, resume_token: Vec<u8>) -> ResumeTransferRequest {
    ResumeTransferRequest {
        transfer_id: Some(id.into()),
        resume_token,
        dest_path: None,
        conflict_policy: HttpConflictPolicy::Overwrite,
        expected_sha256: None,
        headers: Vec::new(),
        mode: HttpTransferMode::Foreground,
        constraints: None,
        timeout_ms: 0,
    }
}

fn pause(engine: &mut DirectHttpEngine, id: &str) -> Option<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    engine.pause_transfer(1, id, move |res| tx.send(res).unwrap());
    rx.recv_timeout(WAIT).unwrap().unwrap()
}

#[test]
fn default_timeout_limits_buffered_requests_but_not_streams_or_transfers() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, s| {
        dribble(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: 80\r\nConnection: close\r\n\r\n",
            b"0123456789",
            8,
            Duration::from_millis(80),
        );
    });
    let client = short_default_client();

    let buffered = client.send(&HttpRequest::get(&base));
    assert!(
        matches!(buffered, Err(HttpError::Timeout(_))),
        "{buffered:?}"
    );

    let mut stream = client
        .open_response_stream(&HttpRequest::get(&base))
        .unwrap();
    let (mut total, mut buf) = (0, [0u8; 64]);
    loop {
        match stream.read_chunk(&mut buf).unwrap() {
            0 => break,
            n => total += n,
        }
    }
    assert_eq!(total, 80);

    // An explicit limit still covers the whole stream, and a failed stream never looks complete.
    let mut limited = HttpRequest::get(&base);
    limited.timeout_ms = 250;
    let mut stream = client.open_response_stream(&limited).unwrap();
    let err = loop {
        match stream.read_chunk(&mut buf) {
            Ok(n) => assert_ne!(n, 0, "truncated stream reported EOF"),
            Err(err) => break err,
        }
    };
    assert!(matches!(err, HttpError::Timeout(_)), "{err:?}");
    assert!(stream.read_chunk(&mut buf).is_err());

    let tmp = TempDirGuard::new("http-v2-slow-download");
    let dest = tmp.path().join("slow.bin");
    let mut engine = DirectHttpEngine::with_client(client);
    engine
        .start_download(0, download_request("slow", base, &dest))
        .unwrap();
    assert!(
        sink.capture
            .wait_state("slow", HttpTransferState::Completed, WAIT)
            .is_some()
    );
    assert_eq!(std::fs::metadata(&dest).unwrap().len(), 80);
}

#[test]
fn stream_open_times_out_when_the_server_never_answers() {
    let base = serve(|_, _| thread::sleep(Duration::from_secs(2)));
    let started = Instant::now();
    let result = short_default_client().open_response_stream(&HttpRequest::get(&base));
    assert!(matches!(result, Err(HttpError::Timeout(_))));
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn cancel_racing_pause_always_cancels_last_and_removes_the_partial_file() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, s| {
        dribble(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n",
            b"x",
            400,
            Duration::from_millis(5),
        );
    });
    let tmp = TempDirGuard::new("http-v2-pause-cancel");
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    for round in 0..24u64 {
        let id = format!("race-{round}");
        let dest = tmp.path().join(&id);
        engine
            .start_download(0, download_request(&id, base.clone(), &dest))
            .unwrap();
        assert!(
            sink.capture
                .wait_state(&id, HttpTransferState::Running, WAIT)
                .is_some()
        );
        thread::sleep(Duration::from_millis(round % 6));
        let (tx, rx) = std::sync::mpsc::channel();
        engine.pause_transfer(round, &id, move |res| tx.send(res).unwrap());
        thread::sleep(Duration::from_micros(round * 200));
        engine.cancel_transfer(&id).unwrap();
        rx.recv_timeout(WAIT).unwrap().unwrap();

        assert!(
            sink.capture
                .wait_state(&id, HttpTransferState::Cancelled, WAIT)
                .is_some()
        );
        let states: Vec<_> = {
            let all = sink.capture.states.lock().unwrap();
            all.iter()
                .filter(|e| e.transfer_id == id)
                .map(|e| e.state)
                .collect()
        };
        assert_eq!(
            states.last(),
            Some(&HttpTransferState::Cancelled),
            "{states:?}"
        );
        assert_eq!(
            states
                .iter()
                .filter(|s| **s == HttpTransferState::Cancelled)
                .count(),
            1,
            "{states:?}"
        );
    }
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn pausing_before_the_first_byte_still_yields_a_token_that_completes() {
    let sink = EventSinkGuard::install();
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&hits);
    let base = serve(move |_, s| {
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            thread::sleep(Duration::from_secs(1));
        }
        let _ =
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndata");
    });
    let tmp = TempDirGuard::new("http-v2-early-pause");
    let dest = tmp.path().join("early.bin");
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    engine
        .start_download(0, download_request("early", base, &dest))
        .unwrap();
    assert!(
        sink.capture
            .wait_state("early", HttpTransferState::Running, WAIT)
            .is_some()
    );
    let token = pause(&mut engine, "early").expect("resumable");
    engine
        .resume_transfer(0, resume_request("early", token))
        .unwrap();
    assert!(
        sink.capture
            .wait_state("early", HttpTransferState::Completed, WAIT)
            .is_some()
    );
    assert_eq!(std::fs::read(&dest).unwrap(), b"data");
}

#[test]
fn a_partial_file_has_one_owner() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, s| {
        let resumed = head.to_ascii_lowercase().contains("range: bytes=5-");
        let head = if resumed {
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-14/15\r\nContent-Length: 10\r\nConnection: close\r\n\r\n"
        } else {
            "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: 15\r\nConnection: close\r\n\r\nhello"
        };
        let _ = s.write_all(head.as_bytes());
        thread::sleep(Duration::from_millis(400));
        let _ = s.write_all(b"0123456789");
    });
    let tmp = TempDirGuard::new("http-v2-one-owner");
    let dest = tmp.path().join("owned.bin");
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    engine
        .start_download(0, download_request("first", base, &dest))
        .unwrap();
    assert!(sink.capture.wait_for(WAIT, |c| {
        c.progress
            .lock()
            .unwrap()
            .iter()
            .any(|p| p.bytes_transferred == 5)
    }));
    let token = pause(&mut engine, "first").expect("resumable");

    engine
        .resume_transfer(0, resume_request("second", token.clone()))
        .unwrap();
    // The partial file moved to `second`: it cannot be resumed twice or deleted through `first`.
    assert_eq!(
        engine.resume_transfer(0, resume_request("third", token)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(engine.cancel_transfer("first"), Err(NvModStatus::NotFound));
    assert!(
        sink.capture
            .wait_state("second", HttpTransferState::Completed, WAIT)
            .is_some()
    );
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello0123456789");
}

#[test]
fn resuming_a_changed_file_fails_and_weak_etags_are_not_used_as_validators() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, s| {
        assert!(!head.contains("W/"), "{head}");
        let _ = s.write_all(
            b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-19/20\r\nContent-Length: 15\r\nConnection: close\r\n\r\n",
        );
    });
    let tmp = TempDirGuard::new("http-v2-changed");
    let partial = tmp.path().join("changed.part");
    std::fs::write(&partial, b"hello").unwrap();
    let token = ResumeToken {
        url: base,
        etag: Some("W/\"weak\"".into()),
        last_modified: None,
        bytes_written: 5,
        temp_path: partial.to_string_lossy().into_owned(),
        dest_path: tmp
            .path()
            .join("changed.bin")
            .to_string_lossy()
            .into_owned(),
        total_bytes: Some(15),
    };
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    engine
        .resume_transfer(0, resume_request("changed", token.encode_cbor().unwrap()))
        .unwrap();
    let failed = sink
        .capture
        .wait_state("changed", HttpTransferState::Failed, WAIT)
        .unwrap();
    assert!(failed.error_message.unwrap().contains("total 20"));
    assert!(!partial.exists());
}

#[test]
fn a_redirected_response_is_not_cached_under_the_original_url() {
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&hits);
    let base = serve(move |head, s| {
        let response: &[u8] = if head.starts_with("GET /moved ") {
            seen.fetch_add(1, Ordering::SeqCst);
            b"HTTP/1.1 302 Found\r\nLocation: /target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        } else {
            b"HTTP/1.1 200 OK\r\nCache-Control: max-age=60\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
        };
        let _ = s.write_all(response);
    });
    let client = HttpClient::with_config(HttpClientConfig {
        ssrf_policy: SsrfPolicy::AllowLoopback,
        cache_config: Some(HttpCacheConfig {
            policy: HttpCachePolicy::UseProtocol,
            memory_capacity_bytes: 1 << 20,
            disk_capacity_bytes: 0,
            disk_path: None,
        }),
        ..HttpClientConfig::default()
    });
    for _ in 0..2 {
        let response = client
            .send(&HttpRequest::get(format!("{base}/moved")))
            .unwrap();
        assert_eq!(response.body, b"ok");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[test]
fn cookies_seen_in_practice_round_trip() {
    let jar = CookieJar::new(&HttpCookieConfig {
        mode: HttpCookieMode::Ephemeral,
        storage_path: None,
    });
    let url = parse_url("https://app.example.test/", 4096).unwrap();
    let pairs = [
        "session=c2Vzc2lvbg==",
        "cart[id]=7",
        "prefs={\"theme\":\"dark\",\"zoom\":1}",
        "greeting=hello world",
        "quoted=\"a b\"",
        "empty=",
    ];
    for pair in pairs {
        jar.store_response_headers(
            &url,
            &[HttpHeader {
                name: "Set-Cookie".into(),
                value: format!("{pair}; Path=/"),
            }],
        );
    }
    assert_eq!(jar.cookie_header_for(&url).unwrap(), pairs.join("; "));
}

#[test]
fn sessions_refuse_options_they_cannot_honour() {
    let mut engine = DirectHttpEngine::new();
    let mut no_cellular = default_session_config();
    no_cellular.constraints.allows_cellular = false;
    let mut waits = default_session_config();
    waits.constraints.waits_for_connectivity = true;
    let mut background = default_session_config();
    background.background_session_id = Some("bg".into());
    let mut webview_cookies = default_session_config();
    webview_cookies.cookies.mode = HttpCookieMode::SharedWithWebView;
    for config in [no_cellular, waits, background, webview_cookies] {
        assert_eq!(engine.create_session(config), Err(NvModStatus::Unsupported));
    }
    assert!(engine.create_session(default_session_config()).is_ok());
}

#[test]
fn a_range_response_that_stops_short_never_completes_the_file() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, s| {
        let _ = s.write_all(
            b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-9/100\r\nContent-Length: 5\r\nConnection: close\r\n\r\n56789",
        );
    });
    let tmp = TempDirGuard::new("http-v2-capped");
    let partial = tmp.path().join("capped.part");
    std::fs::write(&partial, b"01234").unwrap();
    let dest = tmp.path().join("capped.bin");
    let token = ResumeToken {
        url: base,
        etag: Some("\"v1\"".into()),
        last_modified: None,
        bytes_written: 5,
        temp_path: partial.to_string_lossy().into_owned(),
        dest_path: dest.to_string_lossy().into_owned(),
        total_bytes: Some(100),
    };
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    engine
        .resume_transfer(0, resume_request("capped", token.encode_cbor().unwrap()))
        .unwrap();
    let failed = sink
        .capture
        .wait_state("capped", HttpTransferState::Failed, WAIT)
        .unwrap();
    assert!(failed.error_message.unwrap().contains("10 of 100"));
    assert!(!dest.exists());
}

#[test]
fn a_rejected_resume_leaves_the_paused_transfer_untouched() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, s| {
        dribble(
            s,
            "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n",
            b"x",
            300,
            Duration::from_millis(10),
        );
    });
    let tmp = TempDirGuard::new("http-v2-rejected-resume");
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    // A NUL in an id is legal input and must not reach a thread name.
    for id in ["kept\0", "busy"] {
        let dest = tmp.path().join(id.trim_end_matches('\0'));
        engine
            .start_download(0, download_request(id, base.clone(), &dest))
            .unwrap();
        assert!(sink.capture.wait_for(WAIT, |c| {
            let progress = c.progress.lock().unwrap();
            progress
                .iter()
                .any(|p| p.transfer_id == id && p.bytes_transferred > 0)
        }));
    }
    let token = pause(&mut engine, "kept\0").expect("resumable");
    let partial = ResumeToken::decode_cbor(&token).unwrap().temp_path;
    assert_eq!(
        engine.resume_transfer(0, resume_request("busy", token.clone())),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(pause(&mut engine, "kept\0"), Some(token));
    assert!(std::path::Path::new(&partial).exists());
    engine.cancel_transfer("kept\0").unwrap();
    assert!(!std::path::Path::new(&partial).exists());
    engine.cancel_transfer("busy").unwrap();
}

#[test]
fn pausing_an_upload_is_refused_and_does_not_interrupt_it() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, s| {
        thread::sleep(Duration::from_millis(200));
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    engine
        .start_upload(
            0,
            UploadRequest {
                transfer_id: Some("up".into()),
                url: base,
                method: HttpMethod::Put,
                headers: Vec::new(),
                body: HttpBodySource::Bytes(b"payload".to_vec()),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 0,
            },
        )
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    engine.pause_transfer(1, "up", move |res| tx.send(res).unwrap());
    assert_eq!(
        rx.recv_timeout(WAIT).unwrap(),
        Err(NvModStatus::Unsupported)
    );
    assert!(
        sink.capture
            .wait_state("up", HttpTransferState::Completed, WAIT)
            .is_some()
    );
}

#[test]
fn compressed_input_that_decodes_to_nothing_counts_against_the_output_limit() {
    let base = serve(|_, s| {
        // A gzip header whose comment field never ends.
        let _ = s.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nConnection: close\r\n\r\n\x1f\x8b\x08\x10\0\0\0\0\0\x03",
        );
        while s.write_all(&[b'c'; 4096]).is_ok() {}
    });
    let mut req = HttpRequest::get(&base);
    req.max_response_bytes = 1024;
    let client = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback);
    let mut stream = client.open_response_stream(&req).unwrap();
    let err = stream.read_chunk(&mut [0u8; 512]).unwrap_err();
    assert!(!matches!(err, HttpError::Timeout(_)), "{err:?}");
    assert!(stream.wire_bytes() <= 1024 + 64 * 1024 + 64 * 1024);
}

#[test]
fn a_beacon_cannot_hide_its_payload_behind_an_empty_body_source() {
    let mut engine = DirectHttpEngine::new();
    let mut req = HttpRequest::get("https://example.com/b");
    req.body = vec![0; 100_000];
    req.body_source = Some(HttpBodySource::Empty);
    assert_eq!(engine.send_beacon(0, req), Err(NvModStatus::InvalidArg));
}
