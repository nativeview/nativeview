//! Security, concurrency, DoS, and RFC 9113 protocol edge-case regression tests for HTTP/2 & TLS.

use std::io::Read;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_http::{
    HttpClientIdentity, HttpError, HttpProtocol, HttpRequest, HttpTlsConfig, tls_config_from_spec,
};

use super::{
    H2_PREFACE, accept_h2, base_tls, build_pki, client_from_tls, h2_dec_req, h2_enc, h2_finish,
    h2_hdr, h2_read, h2_reply, h2_write, srv_tls,
};

fn h2_cfg(pki: &super::TestPki) -> Arc<rustls::ServerConfig> {
    srv_tls(
        vec![pki.server_cert.der().clone(), pki.inter_cert.der().clone()],
        &pki.server_key,
        rustls::ALL_VERSIONS,
        vec![b"h2".to_vec()],
        None,
    )
}

#[test]
fn h2_concurrent_stream_opens_are_monotonic_and_respect_max_concurrent_zero() {
    let pki = build_pki();
    let cfg = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_srv = Arc::clone(&accepts);

    let server = thread::spawn(move || {
        let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        let mut last_sid = 0u32;
        let mut handled = 0usize;
        while handled < 13 {
            let Some((ft, fl, sid, _payload)) = h2_read(&mut tls) else {
                break;
            };
            if ft == 0x4 && fl & 0x1 == 0 {
                h2_write(&mut tls, 0x4, 0x1, 0, &[]);
            } else if ft == 0x1 {
                assert!(sid % 2 == 1 && sid > last_sid, "out-of-order stream id {sid} <= {last_sid}");
                last_sid = sid;
                h2_reply(&mut tls, sid, &[(":status", "200")], b"ok");
                handled += 1;
            }
        }
        // Advertise SETTINGS_MAX_CONCURRENT_STREAMS = 0 on conn 1 so the next request MUST open conn 2.
        let mut zero_setting = Vec::with_capacity(6);
        zero_setting.extend_from_slice(&3u16.to_be_bytes());
        zero_setting.extend_from_slice(&0u32.to_be_bytes());
        h2_write(&mut tls, 0x4, 0x0, 0, &zero_setting);
        // Wait for SETTINGS ACK from client before accepting conn 2.
        while let Some((ft, fl, _, _)) = h2_read(&mut tls) {
            if ft == 0x4 && fl & 0x1 != 0 {
                break;
            }
        }
        let mut tls2 = accept_h2(&listener, cfg).unwrap();
        accepts_srv.fetch_add(1, Ordering::SeqCst);
        while let Some((ft, fl, sid, _)) = h2_read(&mut tls2) {
            if ft == 0x4 && fl & 0x1 == 0 {
                h2_write(&mut tls2, 0x4, 0x1, 0, &[]);
            } else if ft == 0x1 {
                h2_reply(&mut tls2, sid, &[(":status", "200")], b"conn2-ok");
                h2_finish(&mut tls2);
                break;
            }
        }
        h2_finish(&mut tls);
    });

    let client = client_from_tls(&base_tls(&pki));
    let base = format!("https://localhost:{port}");
    assert_eq!(
        client.send(&HttpRequest::get(format!("{base}/prime"))).unwrap().body,
        b"ok"
    );

    let barrier = Arc::new(Barrier::new(12));
    let threads: Vec<_> = (0..12)
        .map(|i| {
            let (c, b, u) = (client.clone(), Arc::clone(&barrier), format!("{base}/c-{i}"));
            thread::spawn(move || {
                b.wait();
                c.send(&HttpRequest::get(u)).unwrap()
            })
        })
        .collect();
    for h in threads {
        let r = h.join().unwrap();
        assert_eq!((r.protocol, r.body.as_slice()), (HttpProtocol::Http2, &b"ok"[..]));
    }
    // Give the driver a moment to process SETTINGS(MAX_CONCURRENT_STREAMS=0) and send ACK.
    thread::sleep(Duration::from_millis(50));
    let after_zero = client.send(&HttpRequest::get(format!("{base}/after-zero"))).unwrap();
    assert_eq!(after_zero.body, b"conn2-ok");
    assert_eq!(accepts.load(Ordering::SeqCst), 2);
    client.clear_pool();
    server.join().unwrap();
}

#[test]
fn h2_tls_clean_tcp_eof_without_close_notify_fails_promptly_without_spin() {
    let pki = build_pki();
    let cfg = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = thread::spawn(move || {
        let mut tls = accept_h2(&listener, cfg).unwrap();
        while let Some((ft, fl, _, _)) = h2_read(&mut tls) {
            if ft == 0x4 && fl & 0x1 == 0 {
                h2_write(&mut tls, 0x4, 0x1, 0, &[]);
            } else if ft == 0x1 {
                // Close raw TCP FIN cleanly WITHOUT sending TLS close_notify.
                let _ = tls.sock.shutdown(std::net::Shutdown::Both);
                drop(tls);
                break;
            }
        }
    });

    let client = client_from_tls(&base_tls(&pki));
    let mut req = HttpRequest::get(format!("https://localhost:{port}/abrupt"));
    req.timeout_ms = 5_000;
    let start = Instant::now();
    let res = client.send(&req);
    assert!(matches!(res, Err(HttpError::Io(_))), "got {res:?}");
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "abrupt TLS EOF stalled for {:?}",
        start.elapsed()
    );
    client.clear_pool();
    server.join().unwrap();
}

#[test]
fn h2_rejects_smuggled_response_headers_trailers_and_status_101() {
    let pki = build_pki();
    let cfg = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    type BadResponder = fn(&mut dyn std::io::Write, u32);
    let cases: &[(&str, BadResponder)] = &[
        ("/101", |w, sid| {
            h2_write(w, 0x1, 0x5, sid, &h2_enc(&[(":status", "101")]));
        }),
        ("/crlf-hdr", |w, sid| {
            h2_write(
                w,
                0x1,
                0x5,
                sid,
                &h2_enc(&[(":status", "200"), ("x-bad", "a\r\nInjected: yes")]),
            );
        }),
        ("/lead-ws", |w, sid| {
            h2_write(
                w,
                0x1,
                0x5,
                sid,
                &h2_enc(&[(":status", "200"), ("x-ws", " leading")]),
            );
        }),
        ("/bad-trailer-crlf", |w, sid| {
            h2_write(w, 0x1, 0x4, sid, &h2_enc(&[(":status", "200")]));
            h2_write(w, 0x0, 0x0, sid, b"hi");
            h2_write(w, 0x1, 0x5, sid, &h2_enc(&[("x-tr", "ok\r\nbad")]));
        }),
        ("/bad-trailer-conn", |w, sid| {
            h2_write(w, 0x1, 0x4, sid, &h2_enc(&[(":status", "200")]));
            h2_write(w, 0x0, 0x0, sid, b"hi");
            h2_write(w, 0x1, 0x5, sid, &h2_enc(&[("connection", "close")]));
        }),
    ];

    let case_count = cases.len();
    let server = thread::spawn(move || {
        for &(_, respond) in cases {
            let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
            while let Some((ft, fl, sid, _)) = h2_read(&mut tls) {
                if ft == 0x4 && fl & 0x1 == 0 {
                    h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                } else if ft == 0x1 {
                    respond(&mut tls, sid);
                    // Wait for client's RST_STREAM before closing.
                    let _ = tls.sock.set_read_timeout(Some(Duration::from_millis(200)));
                    let _ = h2_read(&mut tls);
                    h2_finish(&mut tls);
                    break;
                }
            }
        }
    });

    for (path, _) in cases {
        let client = client_from_tls(&base_tls(&pki));
        let res = client.send(&HttpRequest::get(format!("https://localhost:{port}{path}")));
        assert!(
            matches!(res, Err(HttpError::MalformedResponse(_))),
            "case {path} expected MalformedResponse, got {res:?}"
        );
        client.clear_pool();
    }
    assert_eq!(case_count, 5);
    server.join().unwrap();
}

#[test]
fn h2_dos_limits_preface_idle_stream_and_content_length_mismatch() {
    let pki = build_pki();
    let cfg = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let goaway_codes = Arc::new(std::sync::Mutex::new(Vec::<u32>::new()));
    let goaway_srv = Arc::clone(&goaway_codes);

    let read_goaway = |tls: &mut rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>| {
        let _ = tls.sock.set_read_timeout(Some(Duration::from_millis(500)));
        while let Some((ft, _, _, payload)) = h2_read(tls) {
            if ft == 0x7 && payload.len() >= 8 {
                let last_id = u32::from_be_bytes(payload[..4].try_into().unwrap()) & 0x7FFF_FFFF;
                assert_eq!(last_id, 0, "client GOAWAY must report last_stream_id == 0");
                return Some(u32::from_be_bytes(payload[4..8].try_into().unwrap()));
            }
        }
        None
    };

    let server = thread::spawn(move || {
        // 1. Missing server SETTINGS preface (sends PING first instead).
        {
            let (tcp, _) = listener.accept().unwrap();
            let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::clone(&cfg)).unwrap(), tcp);
            let mut pre = [0u8; 24];
            tls.read_exact(&mut pre).unwrap();
            assert_eq!(&pre, H2_PREFACE);
            h2_write(&mut tls, 0x6, 0x0, 0, &[1; 8]);
            if let Some(code) = read_goaway(&mut tls) {
                goaway_srv.lock().unwrap().push(code);
            }
        }
        // 2. CONTINUATION flood (>16 empty CONTINUATION frames, CVE-2024-27983).
        {
            let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
            while let Some((ft, fl, sid, _)) = h2_read(&mut tls) {
                if ft == 0x4 && fl & 0x1 == 0 {
                    h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                } else if ft == 0x1 {
                    h2_write(&mut tls, 0x1, 0x0, sid, &h2_enc(&[(":status", "200")]));
                    for _ in 0..20 {
                        h2_write(&mut tls, 0x9, 0x0, sid, &[]);
                    }
                    if let Some(code) = read_goaway(&mut tls) {
                        goaway_srv.lock().unwrap().push(code);
                    }
                    break;
                }
            }
        }
        // 3. Even / server-initiated stream frame (stream 2).
        {
            let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
            while let Some((ft, fl, _, _)) = h2_read(&mut tls) {
                if ft == 0x4 && fl & 0x1 == 0 {
                    h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                } else if ft == 0x1 {
                    h2_write(&mut tls, 0x1, 0x5, 2, &h2_enc(&[(":status", "200")]));
                    if let Some(code) = read_goaway(&mut tls) {
                        goaway_srv.lock().unwrap().push(code);
                    }
                    break;
                }
            }
        }
        // 4. Content-Length oversize (declares 5, sends 8 bytes).
        {
            let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
            while let Some((ft, fl, sid, _)) = h2_read(&mut tls) {
                if ft == 0x4 && fl & 0x1 == 0 {
                    h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                } else if ft == 0x1 {
                    h2_write(&mut tls, 0x1, 0x4, sid, &h2_enc(&[(":status", "200"), ("content-length", "5")]));
                    h2_write(&mut tls, 0x0, 0x1, sid, b"12345678");
                    h2_finish(&mut tls);
                    break;
                }
            }
        }
        // 5. Content-Length truncated (declares 10, sends 4 bytes + END_STREAM).
        {
            let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
            while let Some((ft, fl, sid, _)) = h2_read(&mut tls) {
                if ft == 0x4 && fl & 0x1 == 0 {
                    h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                } else if ft == 0x1 {
                    h2_write(&mut tls, 0x1, 0x4, sid, &h2_enc(&[(":status", "200"), ("content-length", "10")]));
                    h2_write(&mut tls, 0x0, 0x1, sid, b"1234");
                    h2_finish(&mut tls);
                    break;
                }
            }
        }
    });

    for path in ["/no-preface", "/cont-flood", "/even-sid", "/cl-over", "/cl-short"] {
        let client = client_from_tls(&base_tls(&pki));
        let res = client.send(&HttpRequest::get(format!("https://localhost:{port}{path}")));
        assert!(
            matches!(res, Err(HttpError::MalformedResponse(_))),
            "case {path} expected MalformedResponse, got {res:?}"
        );
        client.clear_pool();
    }
    server.join().unwrap();
    let codes = goaway_codes.lock().unwrap().clone();
    assert_eq!(codes, vec![0x1, 0xb, 0x1]);
}

#[test]
fn h2_early_server_response_unblocks_large_upload_and_rejects_window_overflow() {
    let pki = build_pki();
    let cfg = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let saw_no_error_rst = Arc::new(AtomicBool::new(false));
    let saw_rst_srv = Arc::clone(&saw_no_error_rst);
    let saw_flow_err_goaway = Arc::new(AtomicBool::new(false));
    let saw_flow_srv = Arc::clone(&saw_flow_err_goaway);

    let server = thread::spawn(move || {
        // 1. Early 413 response while client is still uploading >64 KiB without any WINDOW_UPDATE.
        {
            let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
            let mut target_sid = 0u32;
            while let Some((ft, fl, sid, payload)) = h2_read(&mut tls) {
                if ft == 0x4 && fl & 0x1 == 0 {
                    h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                } else if ft == 0x1 {
                    assert_eq!(h2_hdr(&h2_dec_req(&payload), ":path"), Some("/upload"));
                    target_sid = sid;
                    h2_reply(&mut tls, sid, &[(":status", "413")], b"too-large");
                } else if ft == 0x3 && sid == target_sid && payload == 0u32.to_be_bytes() {
                    saw_rst_srv.store(true, Ordering::SeqCst);
                    h2_finish(&mut tls);
                    break;
                }
            }
        }
        // 2. SETTINGS_INITIAL_WINDOW_SIZE overflow past 2^31 - 1 -> GOAWAY(FLOW_CONTROL_ERROR).
        {
            let mut tls = accept_h2(&listener, Arc::clone(&cfg)).unwrap();
            while let Some((ft, fl, sid, _)) = h2_read(&mut tls) {
                if ft == 0x4 && fl & 0x1 == 0 {
                    h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                } else if ft == 0x1 {
                    // Push stream window close to MAX_WINDOW_SIZE, then increase INITIAL_WINDOW_SIZE.
                    h2_write(&mut tls, 0x8, 0x0, sid, &0x7FFE_0000u32.to_be_bytes());
                    let mut setting = Vec::with_capacity(6);
                    setting.extend_from_slice(&4u16.to_be_bytes());
                    setting.extend_from_slice(&0x7FFF_FFFFu32.to_be_bytes());
                    h2_write(&mut tls, 0x4, 0x0, 0, &setting);
                    let _ = tls.sock.set_read_timeout(Some(Duration::from_millis(500)));
                    while let Some((rft, _, _, rpay)) = h2_read(&mut tls) {
                        if rft == 0x7 && rpay.len() >= 8 && u32::from_be_bytes(rpay[4..8].try_into().unwrap()) == 0x3 {
                            saw_flow_srv.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                    break;
                }
            }
        }
    });

    let client = client_from_tls(&base_tls(&pki));
    let mut upload = HttpRequest::post(format!("https://localhost:{port}/upload"), vec![0xABu8; 512 * 1024]);
    upload.timeout_ms = 5_000;
    let resp = client.send(&upload).unwrap();
    assert_eq!((resp.status, resp.protocol, resp.body.as_slice()), (413, HttpProtocol::Http2, &b"too-large"[..]));
    client.clear_pool();

    let client2 = client_from_tls(&base_tls(&pki));
    let mut req2 = HttpRequest::get(format!("https://localhost:{port}/overflow"));
    req2.timeout_ms = 5_000;
    assert!(matches!(client2.send(&req2), Err(HttpError::MalformedResponse(_))));
    client2.clear_pool();

    server.join().unwrap();
    assert!(saw_no_error_rst.load(Ordering::SeqCst));
    assert!(saw_flow_err_goaway.load(Ordering::SeqCst));
}

#[test]
fn legacy_proc_type_encrypted_pem_key_is_rejected_with_clear_error() {
    let pki = build_pki();
    let legacy_enc = b"-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,0123456789ABCDEF0123456789ABCDEF\n\nAAAA\n-----END RSA PRIVATE KEY-----\n";
    let tls = HttpTlsConfig {
        client_identity: Some(HttpClientIdentity::Pem {
            cert_pem: pki.client_cert.pem().into_bytes(),
            key_pem: legacy_enc.to_vec(),
        }),
        ..base_tls(&pki)
    };
    assert!(matches!(
        tls_config_from_spec(&tls),
        Err(HttpError::InvalidRequest(ref msg)) if msg.contains("encrypted")
    ));
}

#[test]
fn h2_concurrent_open_vs_idle_expiry_and_shutdown_never_hangs() {
    let pki = build_pki();
    let cfg = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let _ = listener.set_nonblocking(true);

    let server = thread::spawn(move || {
        let mut workers = Vec::new();
        while !stop_srv.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((tcp, _)) => {
                    let _ = tcp.set_nonblocking(false);
                    let cfg = Arc::clone(&cfg);
                    workers.push(thread::spawn(move || {
                        let mut tls = rustls::StreamOwned::new(
                            rustls::ServerConnection::new(cfg).unwrap(),
                            tcp,
                        );
                        let mut pre = [0u8; 24];
                        if tls.read_exact(&mut pre).is_err() {
                            return;
                        }
                        h2_write(&mut tls, 0x4, 0x0, 0, &[]);
                        while let Some((ft, fl, sid, _)) = h2_read(&mut tls) {
                            if ft == 0x4 && fl & 0x1 == 0 {
                                h2_write(&mut tls, 0x4, 0x1, 0, &[]);
                            } else if ft == 0x1 {
                                h2_reply(&mut tls, sid, &[(":status", "200")], b"ok");
                            } else if ft == 0x7 {
                                break;
                            }
                        }
                        h2_finish(&mut tls);
                    }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
        for w in workers {
            let _ = w.join();
        }
    });

    let client = nativeview_http::HttpClient::with_config(nativeview_http::HttpClientConfig {
        ssrf_policy: nativeview_http::SsrfPolicy::AllowLoopback,
        pool_idle_ttl: Duration::from_millis(12),
        tls_config: Some(tls_config_from_spec(&base_tls(&pki)).unwrap()),
        ..nativeview_http::HttpClientConfig::default()
    });
    let url = format!("https://localhost:{port}/race");
    let start = Instant::now();
    for round in 0..10 {
        let mut req = HttpRequest::get(&url);
        req.timeout_ms = 5_000;
        assert_eq!(client.send(&req).unwrap().body, b"ok");
        // Race concurrent stream opens directly against the 12 ms idle TTL and explicit shutdown.
        thread::sleep(Duration::from_millis(if round % 2 == 0 { 11 } else { 0 }));
        let barrier = Arc::new(Barrier::new(5));
        let mut joins = Vec::new();
        for _ in 0..4 {
            let (c, b, u) = (client.clone(), Arc::clone(&barrier), url.clone());
            joins.push(thread::spawn(move || {
                b.wait();
                let mut r = HttpRequest::get(u);
                r.timeout_ms = 5_000;
                c.send(&r).unwrap()
            }));
        }
        let c_clear = client.clone();
        let b_clear = Arc::clone(&barrier);
        let clear_handle = thread::spawn(move || {
            b_clear.wait();
            if round % 2 == 1 {
                c_clear.clear_pool();
            }
        });
        for h in joins {
            assert_eq!(h.join().unwrap().body, b"ok");
        }
        clear_handle.join().unwrap();
    }
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "open vs shutdown/idle-expiry race stalled for {:?}",
        start.elapsed()
    );
    client.clear_pool();
    stop.store(true, Ordering::Release);
    server.join().unwrap();
}

#[test]
fn h2_settings_window_shrink_gates_queued_upload_without_flow_control_violation() {
    let pki = build_pki();
    let cfg = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let drain_body = vec![0x11u8; 61_439]; // Leaves conn_send_window == 4096 (65535 - 61439).
    let payload: Vec<u8> = (0..40_000usize).map(|i| (i % 251) as u8).collect();
    let expected = payload.clone();

    let server = thread::spawn(move || {
        let mut tls = accept_h2(&listener, cfg).unwrap();
        let mut drain_sid = 0u32;
        let mut shrink_sid = 0u32;
        let mut received = Vec::new();
        let mut stream_window: i64 = 65_535;
        let mut shrunk = false;
        while let Some((ft, fl, sid, data)) = h2_read(&mut tls) {
            match ft {
                0x4 if fl & 0x1 == 0 => h2_write(&mut tls, 0x4, 0x1, 0, &[]),
                0x4 if fl & 0x1 != 0 && shrunk => {
                    // Client ACKed SETTINGS(INITIAL_WINDOW_SIZE=4096); now grant stream window
                    // incrementally so the pre-queued bytes can flush without exceeding 4096.
                    h2_write(&mut tls, 0x8, 0x0, shrink_sid, &4096u32.to_be_bytes());
                    stream_window += 4096;
                }
                0x1 => match h2_hdr(&h2_dec_req(&data), ":path").unwrap_or("/") {
                    "/drain" => drain_sid = sid,
                    "/shrink" => shrink_sid = sid,
                    _ => {}
                },
                0x0 if sid == drain_sid && fl & 0x1 != 0 => {
                    // Intentionally omit conn WINDOW_UPDATE so conn_send_window stays at 4096.
                    h2_reply(&mut tls, sid, &[(":status", "200")], b"drained");
                }
                0x0 if sid == shrink_sid => {
                    stream_window -= data.len() as i64;
                    assert!(
                        stream_window >= 0,
                        "client violated shrunk stream send window: remaining={stream_window}"
                    );
                    received.extend_from_slice(&data);
                    if !shrunk && received.len() == 4096 {
                        // Remaining 35_904 bytes are pre-queued in `st.pending_data`. Shrink stream
                        // window to 4096 (remaining == 0) while opening conn window wide.
                        shrunk = true;
                        let mut setting = Vec::with_capacity(6);
                        setting.extend_from_slice(&4u16.to_be_bytes());
                        setting.extend_from_slice(&4096u32.to_be_bytes());
                        h2_write(&mut tls, 0x4, 0x0, 0, &setting);
                        stream_window -= 65_535 - 4096;
                        assert_eq!(stream_window, 0);
                        h2_write(&mut tls, 0x8, 0x0, 0, &(1024 * 1024u32).to_be_bytes());
                    } else if shrunk && !data.is_empty() && fl & 0x1 == 0 {
                        let inc = data.len() as u32;
                        h2_write(&mut tls, 0x8, 0x0, shrink_sid, &inc.to_be_bytes());
                        stream_window += i64::from(inc);
                    }
                    if fl & 0x1 != 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        assert!(shrunk);
        assert_eq!(received, expected);
        h2_reply(&mut tls, shrink_sid, &[(":status", "200")], b"window-ok");
        h2_finish(&mut tls);
    });

    let client = client_from_tls(&base_tls(&pki));
    let mut drain_req = HttpRequest::post(format!("https://localhost:{port}/drain"), drain_body);
    drain_req.timeout_ms = 5_000;
    assert_eq!(client.send(&drain_req).unwrap().body, b"drained");

    let mut req = HttpRequest::post(format!("https://localhost:{port}/shrink"), payload);
    req.timeout_ms = 5_000;
    let resp = client.send(&req).unwrap();
    assert_eq!((resp.status, resp.body.as_slice()), (200, &b"window-ok"[..]));
    client.clear_pool();
    server.join().unwrap();
}
