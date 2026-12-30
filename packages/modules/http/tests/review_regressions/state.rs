//! Regression tests for `nativeview-http` v2 adversarial review findings:
//! P0 #4 (HTTP-date UTF-8 panic), P1 #7 (transfer atomicity, 206 Content-Range, 416, duplicate ID,
//! nonced temps, quiet-socket pause, paused cancel cleanup, upload payload bytes),
//! P1 #8 (RFC 9111 cache 206/Range/effective Vary/cross-origin redirect/disk cap & zero-mem Vary),
//! P1 #9 (create_session fail-closed, Manual redirect, auth challenges),
//! P1 #10 (close_session(0) no side effects & buffered inflight cancel),
//! and P1 #12 (RFC 6265 Secure enforcement, token/octet validation, host_only key, creation_seq).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;
use nativeview_http::{
    DirectHttpEngine, DownloadRequest, HttpBodySource, HttpClient, HttpClientIdentity,
    HttpConflictPolicy, HttpHeader, HttpHostPin, HttpHybrid, HttpMethod, HttpProxyConfig,
    HttpRedirectPolicy, HttpRequest, HttpSsrfPolicy, HttpTlsVersion, HttpTransferMode,
    HttpTransferState, ResumeToken, ResumeTransferRequest, SsrfPolicy, UploadRequest,
    default_session_config, rust_engine_capabilities,
};
use nativeview_test_support::loader_common::TempDirGuard;

use crate::support::{EventSinkGuard, read_http_req_head};

#[test]
fn p1_7_transfer_atomicity_206_range_416_dup_id_quiet_pause_cancel_and_upload_bytes() {
    let guard = EventSinkGuard::install();
    let cap = Arc::clone(&guard.capture);
    let tmp = TempDirGuard::new("http-v2-p1-7");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let (race, race_ready) = std::sync::mpsc::channel();
    let server = thread::spawn(move || {
        loop {
            let (mut s, _) = listener.accept().unwrap();
            let Some(head) = read_http_req_head(&mut s) else {
                continue;
            };
            let path = head
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("/");
            match path {
                "/bad-206" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/100\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123456789",
                    );
                }
                "/r416" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */50\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
                "/quiet" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nETag: \"q1\"\r\nContent-Length: 50000\r\nConnection: close\r\n\r\nhello",
                    );
                    let _ = s.flush();
                    thread::sleep(Duration::from_secs(3));
                }
                "/race-fail-exists" => {
                    // Answers only once somebody else has written the destination.
                    let _ = race_ready.recv_timeout(Duration::from_secs(10));
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nnew-data",
                    );
                }
                "/upload-exact" => {
                    let cl = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    let mut body = vec![0u8; cl];
                    let _ = s.read_exact(&mut body);
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                }
                "/done" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    break;
                }
                other => panic!("unexpected request {other}"),
            }
        }
    });

    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));

    // 1. Mismatched 206 Content-Range start fails cleanly and removes temp file.
    let p_206 = tmp.path().join("bad206.part");
    std::fs::write(&p_206, [1u8; 50]).unwrap();
    let tok_206 = ResumeToken {
        url: format!("http://{addr}/bad-206"),
        etag: Some("\"e\"".into()),
        last_modified: None,
        bytes_written: 50,
        temp_path: p_206.to_string_lossy().into_owned(),
        dest_path: tmp.path().join("bad206.bin").to_string_lossy().into_owned(),
        total_bytes: Some(100),
        service_task: None,
    }
    .encode_cbor()
    .unwrap();
    let tid_206 = engine
        .resume_transfer(
            0,
            ResumeTransferRequest {
                transfer_id: Some("t-bad-206".into()),
                resume_token: tok_206,
                dest_path: None,
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: None,
                headers: Vec::new(),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 5_000,
            },
        )
        .unwrap();
    let ev_206 = cap
        .wait_state(&tid_206, HttpTransferState::Failed, Duration::from_secs(3))
        .unwrap();
    assert!(
        ev_206
            .error_message
            .as_deref()
            .unwrap()
            .contains("Content-Range")
    );
    assert!(!p_206.exists());

    // 2. HTTP 416 Range Not Satisfiable fails cleanly with status_code=416 and deletes temp.
    let p_416 = tmp.path().join("r416.part");
    std::fs::write(&p_416, [2u8; 60]).unwrap();
    let tok_416 = ResumeToken {
        url: format!("http://{addr}/r416"),
        etag: None,
        last_modified: None,
        bytes_written: 60,
        temp_path: p_416.to_string_lossy().into_owned(),
        dest_path: tmp.path().join("r416.bin").to_string_lossy().into_owned(),
        total_bytes: Some(60),
        service_task: None,
    }
    .encode_cbor()
    .unwrap();
    let tid_416 = engine
        .resume_transfer(
            0,
            ResumeTransferRequest {
                transfer_id: Some("t-416".into()),
                resume_token: tok_416,
                dest_path: None,
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: None,
                headers: Vec::new(),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 5_000,
            },
        )
        .unwrap();
    let ev_416 = cap
        .wait_state(&tid_416, HttpTransferState::Failed, Duration::from_secs(3))
        .unwrap();
    assert_eq!(ev_416.status_code, Some(416));
    assert!(!p_416.exists());

    // 3. Quiet-socket pause interrupts read_chunk promptly; duplicate active ID rejected;
    //    cancelling while Paused deletes temp file and emits Cancelled.
    let dest_q = tmp.path().join("quiet.bin");
    let tid_q = engine
        .start_download(
            0,
            DownloadRequest {
                transfer_id: Some("a/b".into()),
                url: format!("http://{addr}/quiet"),
                method: HttpMethod::Get,
                headers: Vec::new(),
                dest_path: dest_q.to_string_lossy().into_owned(),
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: None,
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    assert!(
        cap.wait_state(&tid_q, HttpTransferState::Running, Duration::from_secs(2))
            .is_some()
    );
    // Duplicate active transfer_id rejected.
    let dup = engine.start_download(
        0,
        DownloadRequest {
            transfer_id: Some("a/b".into()),
            url: format!("http://{addr}/quiet"),
            method: HttpMethod::Get,
            headers: Vec::new(),
            dest_path: tmp.path().join("dup.bin").to_string_lossy().into_owned(),
            conflict_policy: HttpConflictPolicy::Overwrite,
            expected_sha256: None,
            mode: HttpTransferMode::Foreground,
            constraints: None,
            timeout_ms: 5_000,
        },
    );
    assert_eq!(dup, Err(NvModStatus::InvalidArg));

    // The first bytes have arrived once the download keeps a file.
    let keeps_file = |_: &_| std::fs::read_dir(tmp.path()).unwrap().next().is_some();
    assert!(cap.wait_for(Duration::from_secs(5), keeps_file));
    let pause_start = Instant::now();
    let (ptx, prx) = std::sync::mpsc::channel();
    engine.pause_transfer(1, &tid_q, move |res| {
        let _ = ptx.send(res);
    });
    let tok_bytes = prx
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        pause_start.elapsed() < Duration::from_secs(1),
        "pause must interrupt quiet socket promptly"
    );
    let tok_q = ResumeToken::decode_cbor(&tok_bytes).unwrap();
    assert!(std::path::Path::new(&tok_q.temp_path).exists());

    engine.cancel_transfer(&tid_q).unwrap();
    assert!(
        cap.wait_state(&tid_q, HttpTransferState::Cancelled, Duration::from_secs(2))
            .is_some()
    );
    assert!(
        !std::path::Path::new(&tok_q.temp_path).exists(),
        "cancel while Paused must delete temp file"
    );

    // 4. Atomic FailIfExists via hard_link never overwrites file created mid-download.
    let dest_race = tmp.path().join("race.bin");
    let tid_race = engine
        .start_download(
            0,
            DownloadRequest {
                transfer_id: Some("a_b".into()),
                url: format!("http://{addr}/race-fail-exists"),
                method: HttpMethod::Get,
                headers: Vec::new(),
                dest_path: dest_race.to_string_lossy().into_owned(),
                conflict_policy: HttpConflictPolicy::FailIfExists,
                expected_sha256: None,
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 5_000,
            },
        )
        .unwrap();
    std::fs::write(&dest_race, b"original-keep").unwrap();
    race.send(()).unwrap();
    assert!(
        cap.wait_state(&tid_race, HttpTransferState::Failed, Duration::from_secs(3))
            .is_some()
    );
    assert_eq!(std::fs::read(&dest_race).unwrap(), b"original-keep");

    // 5. Upload final progress reports exact payload bytes (4096), not wire bytes with headers.
    let up_file = tmp.path().join("up4k.bin");
    std::fs::write(&up_file, vec![0x5Au8; 4096]).unwrap();
    let tid_up = engine
        .start_upload(
            0,
            UploadRequest {
                transfer_id: Some("ul-exact".into()),
                url: format!("http://{addr}/upload-exact"),
                method: HttpMethod::Put,
                headers: vec![HttpHeader {
                    name: "X-Pad".into(),
                    value: "1234567890".into(),
                }],
                body: HttpBodySource::File {
                    path: up_file.to_string_lossy().into_owned(),
                    offset: 0,
                    length: None,
                },
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 5_000,
            },
        )
        .unwrap();
    assert!(
        cap.wait_state(
            &tid_up,
            HttpTransferState::Completed,
            Duration::from_secs(3)
        )
        .is_some()
    );
    let final_prog = cap
        .progress
        .lock()
        .unwrap()
        .iter()
        .rfind(|p| p.transfer_id == tid_up)
        .cloned()
        .unwrap();
    assert_eq!(final_prog.bytes_transferred, 4096);
    assert_eq!(final_prog.total_bytes, Some(4096));

    let _ = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback)
        .send(&HttpRequest::get(format!("http://{addr}/done")));
    let _ = server.join();
}

#[test]
fn p1_9_and_p1_10_session_fail_closed_manual_redirect_and_close_session_isolation() {
    assert!(rust_engine_capabilities().auth_challenges);
    assert_eq!(rust_engine_capabilities().http2, cfg!(feature = "https"));
    assert!(!rust_engine_capabilities().http3);

    let mut engine = DirectHttpEngine::new();

    // Unsupported TLS pin / mTLS / TLS 1.3-only / a proxy under an address policy fail closed with Unsupported.
    let mut c_pin = default_session_config();
    c_pin.tls.spki_sha256_pins.push(HttpHostPin {
        host: "example.com".into(),
        spki_sha256_pins: vec![vec![0u8; 32]],
        include_subdomains: false,
    });
    if cfg!(feature = "https") {
        assert!(engine.create_session(c_pin).is_ok());
    } else {
        assert_eq!(engine.create_session(c_pin), Err(NvModStatus::Unsupported));
    }

    let mut c_mtls = default_session_config();
    c_mtls.tls.client_identity = Some(HttpClientIdentity::OsKeystoreAlias("id".into()));
    assert_eq!(engine.create_session(c_mtls), Err(NvModStatus::Unsupported));

    let mut c_tls13 = default_session_config();
    c_tls13.tls.min_version = HttpTlsVersion::Tls13;
    if cfg!(feature = "https") {
        assert!(engine.create_session(c_tls13).is_ok());
    } else {
        assert_eq!(
            engine.create_session(c_tls13),
            Err(NvModStatus::Unsupported)
        );
    }

    let mut c_bad_tls_bounds = default_session_config();
    c_bad_tls_bounds.tls.min_version = HttpTlsVersion::Tls13;
    c_bad_tls_bounds.tls.max_version = HttpTlsVersion::Tls12;
    assert_eq!(
        engine.create_session(c_bad_tls_bounds),
        Err(NvModStatus::InvalidArg)
    );

    let mut c_proxy = default_session_config();
    // A proxy hides the target's address, which this session's address policy has to check.
    c_proxy.proxy = HttpProxyConfig::Manual {
        url: "http://proxy.test:8080".into(),
        username: None,
        password: None,
        bypass_hosts: Vec::new(),
    };
    assert_eq!(
        engine.create_session(c_proxy),
        Err(NvModStatus::Unsupported)
    );

    // Manual redirect session returns 302 cleanly (never TooManyRedirects { limit: 0 }).
    let (arrive, arrived) = std::sync::mpsc::channel();
    let base = crate::support::serve(move |head, socket| {
        if head.starts_with("GET /redir ") {
            socket.write_all(
                b"HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ).unwrap();
            return;
        }
        // Hold both replies until the test has actually closed the sessions. A timer here
        // raced the worker pool and could leave accept() waiting for a cancelled connection.
        let (release, wait) = std::sync::mpsc::channel();
        arrive.send(release).unwrap();
        if wait.recv_timeout(Duration::from_secs(10)).is_ok() {
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        }
    });
    let started = || arrived.recv_timeout(Duration::from_secs(5)).unwrap();

    let mut c_man = default_session_config();
    c_man.ssrf_policy = HttpSsrfPolicy::AllowLoopback;
    c_man.redirect_policy = HttpRedirectPolicy::Manual;
    let sess = engine.create_session(c_man).unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    engine.send_with_session(
        1,
        sess,
        HttpRequest::get(format!("{base}/redir")),
        move |r| {
            let _ = tx.send(r);
        },
    );
    let resp = rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
    assert_eq!(resp.status, 302);
    assert_eq!(resp.header("location"), Some("/next"));

    // P1 #10: close_session(0) MUST NOT cancel session 0's active streams or requests.
    let mut engine2 =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));
    let (tx0, rx0) = std::sync::mpsc::channel();
    engine2.send_with_session(10, 0, HttpRequest::get(format!("{base}/slow0")), move |r| {
        let _ = tx0.send(r);
    });
    let release_default = started();
    assert_eq!(engine2.close_session(0), Err(NvModStatus::InvalidArg));

    // Closing a real session cancels its buffered in-flight request promptly.
    let (txs, rxs) = std::sync::mpsc::channel();
    engine.send_with_session(
        20,
        sess,
        HttpRequest::get(format!("{base}/slows")),
        move |r| {
            let _ = txs.send(r);
        },
    );
    let release_session = started();
    engine.close_session(sess).unwrap();
    assert_eq!(
        rxs.recv_timeout(Duration::from_secs(2)).unwrap(),
        Err(NvModStatus::Cancelled)
    );

    drop(release_session);
    release_default.send(()).unwrap();
    // Session 0's request completed unaffected by close_session(0).
    assert_eq!(
        rx0.recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
            .body,
        b"ok"
    );
}
