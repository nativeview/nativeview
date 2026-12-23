//! Integration tests for resumable disk downloads/uploads, `send_beacon`, and session/capability lifecycle.

use core::ffi::c_void;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nativeview_abi::codec::ByteReader;
use nativeview_abi::{
    HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken, set_rust_module_event_sink,
};
use nativeview_http::{
    DirectHttpEngine, DownloadRequest, HttpBodySource, HttpClient, HttpConflictPolicy, HttpHeader,
    HttpHybrid, HttpMethod, HttpRequest, HttpTransferMode, HttpTransferState, MAX_BEACON_BYTES,
    NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS, NV_MOD_HTTP_EVENT_TRANSFER_STATE, NV_MOD_HTTP_SERVICE_ID,
    ResumeToken, ResumeTransferRequest, SsrfPolicy, TransferProgress, TransferStateEvent,
    UploadRequest,
};
use nativeview_test_support::loader_common::TempDirGuard;
use sha2::{Digest, Sha256};

static TRANSFER_SINK_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct CapturedTransferEvents {
    progress: Mutex<Vec<TransferProgress>>,
    states: Mutex<Vec<TransferStateEvent>>,
    cv: Condvar,
    seq: Mutex<u64>,
}

impl CapturedTransferEvents {
    fn bump(&self) {
        let mut g = self.seq.lock().unwrap();
        *g += 1;
        self.cv.notify_all();
    }

    fn wait_state(
        &self,
        tid: &str,
        target: HttpTransferState,
        timeout: Duration,
    ) -> Option<TransferStateEvent> {
        let deadline = Instant::now() + timeout;
        let mut g = self.seq.lock().unwrap();
        loop {
            if let Some(ev) = self
                .states
                .lock()
                .unwrap()
                .iter()
                .find(|e| e.transfer_id == tid && e.state == target)
                .cloned()
            {
                return Some(ev);
            }
            let rem = deadline.checked_duration_since(Instant::now())?;
            let (next, _) = self
                .cv
                .wait_timeout(g, rem.min(Duration::from_millis(25)))
                .unwrap();
            g = next;
        }
    }
}

unsafe extern "C" fn capture_transfer_event(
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
    let cap = unsafe { &*ctx.cast::<CapturedTransferEvents>() };
    let bytes = if len == 0 || ptr.is_null() {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(ptr, len) }
    };
    let mut r = ByteReader::new(bytes);
    match event_id {
        NV_MOD_HTTP_EVENT_TRANSFER_PROGRESS => {
            if let Ok(p) = <TransferProgress as nativeview_abi::codec::NvDecode>::decode(&mut r) {
                cap.progress.lock().unwrap().push(p);
                cap.bump();
            }
        }
        NV_MOD_HTTP_EVENT_TRANSFER_STATE => {
            if let Ok(ev) = <TransferStateEvent as nativeview_abi::codec::NvDecode>::decode(&mut r)
            {
                cap.states.lock().unwrap().push(ev);
                cap.bump();
            }
        }
        _ => {}
    }
    NvModStatus::Ok.as_i32()
}

struct TransferSinkGuard(Arc<CapturedTransferEvents>);

impl TransferSinkGuard {
    fn install() -> Self {
        let cap = Arc::new(CapturedTransferEvents::default());
        set_rust_module_event_sink(NvDirectEventSink {
            sink_ctx: Arc::as_ptr(&cap) as *mut c_void,
            emit_fn: Some(capture_transfer_event),
        });
        Self(cap)
    }
}

impl Drop for TransferSinkGuard {
    fn drop(&mut self) {
        set_rust_module_event_sink(NvDirectEventSink::EMPTY);
    }
}

fn read_http_req_head(stream: &mut impl Read) -> Option<String> {
    let mut buf = Vec::new();
    let mut b = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        match stream.read(&mut b) {
            Ok(0) => return None,
            Ok(_) => buf.push(b[0]),
            Err(_) => return None,
        }
    }
    String::from_utf8(buf).ok()
}

#[test]
fn resumable_downloads_sha256_conflict_pause_resume_206_200_cancel_and_upload() {
    let _serial = TRANSFER_SINK_LOCK.lock().unwrap();
    let guard = TransferSinkGuard::install();
    let cap = Arc::clone(&guard.0);
    let tmp = TempDirGuard::new("http-v2-transfers");

    let payload: Vec<u8> = (0..180_000usize).map(|i| (i % 239) as u8).collect();
    let good_sha: Vec<u8> = Sha256::digest(&payload).to_vec();
    let mut bad_sha = good_sha.clone();
    bad_sha[0] ^= 0xFF;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_payload = payload.clone();
    let srv_payload_v2: Vec<u8> = (0..120_000usize).map(|i| ((i * 7) % 251) as u8).collect();
    let good_sha_v2: Vec<u8> = Sha256::digest(&srv_payload_v2).to_vec();
    let srv_v2 = srv_payload_v2.clone();

    let server = thread::spawn(move || {
        for _ in 0..8 {
            let Ok((mut s, _)) = listener.accept() else {
                break;
            };
            let Some(head) = read_http_req_head(&mut s) else {
                continue;
            };
            let first_line = head.lines().next().unwrap_or("");
            let path = first_line.split_whitespace().nth(1).unwrap_or("/");

            if path == "/quit" {
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
                break;
            }
            if path == "/upload" {
                let cl = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                let mut got = vec![0u8; cl];
                let _ = s.read_exact(&mut got);
                assert_eq!(got, srv_payload[..4096]);
                let _ = s.write_all(
                    b"HTTP/1.1 201 Created\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
                continue;
            }
            if path == "/slow-cancel" {
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 500000\r\nConnection: close\r\n\r\n",
                );
                let _ = s.write_all(&[1u8; 4096]);
                let _ = s.flush();
                thread::sleep(Duration::from_secs(2));
                continue;
            }
            if path == "/resumable" || path == "/resumable-changed" {
                let range_start = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if !k.eq_ignore_ascii_case("range") {
                        return None;
                    }
                    v.trim()
                        .strip_prefix("bytes=")?
                        .strip_suffix('-')?
                        .parse::<usize>()
                        .ok()
                });
                let if_range = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("if-range")
                        .then(|| v.trim().to_owned())
                });
                let active_etag = if path == "/resumable-changed" {
                    "\"v2\""
                } else {
                    "\"v1\""
                };
                let data = if path == "/resumable-changed" {
                    &srv_v2
                } else {
                    &srv_payload
                };

                if let Some(start) = range_start
                    && if_range.as_deref() == Some(active_etag)
                {
                    let slice = &data[start..];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nETag: {active_etag}\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len() - 1,
                        data.len(),
                        slice.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    let _ = s.write_all(slice);
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nETag: {active_etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = s.write_all(hdr.as_bytes());
                    if path == "/resumable" && range_start.is_none() {
                        for chunk in data.chunks(16 * 1024) {
                            if s.write_all(chunk).is_err() {
                                break;
                            }
                            let _ = s.flush();
                            thread::sleep(Duration::from_millis(25));
                        }
                    } else {
                        let _ = s.write_all(data);
                    }
                }
                continue;
            }
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                srv_payload.len()
            );
            let _ = s.write_all(hdr.as_bytes());
            let _ = s.write_all(&srv_payload);
        }
    });

    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));

    // A) Good SHA-256 download.
    let dest_ok = tmp.path().join("good.bin");
    let tid1 = engine
        .start_download(
            0,
            DownloadRequest {
                transfer_id: Some("dl-ok".into()),
                url: format!("http://{addr}/file"),
                method: HttpMethod::Get,
                headers: Vec::new(),
                dest_path: dest_ok.to_string_lossy().into_owned(),
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: Some(good_sha.clone()),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    let ev_ok = cap
        .wait_state(&tid1, HttpTransferState::Completed, Duration::from_secs(5))
        .expect("dl-ok completed");
    assert_eq!(ev_ok.status_code, Some(200));
    assert_eq!(std::fs::read(&dest_ok).unwrap(), payload);

    // B) FailIfExists rejects when destination already exists.
    let err_exists = engine.start_download(
        0,
        DownloadRequest {
            transfer_id: Some("dl-exists".into()),
            url: format!("http://{addr}/file"),
            method: HttpMethod::Get,
            headers: Vec::new(),
            dest_path: dest_ok.to_string_lossy().into_owned(),
            conflict_policy: HttpConflictPolicy::FailIfExists,
            expected_sha256: None,
            mode: HttpTransferMode::Foreground,
            constraints: None,
            timeout_ms: 10_000,
        },
    );
    assert_eq!(err_exists, Err(NvModStatus::InvalidArg));

    // C) Bad SHA-256 fails and cleans up temp file without creating destination.
    let dest_bad = tmp.path().join("bad.bin");
    let tid_bad = engine
        .start_download(
            0,
            DownloadRequest {
                transfer_id: Some("dl-badsha".into()),
                url: format!("http://{addr}/file"),
                method: HttpMethod::Get,
                headers: Vec::new(),
                dest_path: dest_bad.to_string_lossy().into_owned(),
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: Some(bad_sha),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    let ev_bad = cap
        .wait_state(&tid_bad, HttpTransferState::Failed, Duration::from_secs(5))
        .expect("dl-badsha failed");
    assert!(ev_bad.error_message.as_deref().unwrap().contains("SHA-256"));
    assert!(!dest_bad.exists());

    // D) Pause mid-download -> CBOR resume_token -> resume with 206 + matching If-Range.
    let dest_resumed = tmp.path().join("resumed.bin");
    let tid_p = engine
        .start_download(
            0,
            DownloadRequest {
                transfer_id: Some("dl-pause".into()),
                url: format!("http://{addr}/resumable"),
                method: HttpMethod::Get,
                headers: Vec::new(),
                dest_path: dest_resumed.to_string_lossy().into_owned(),
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: Some(good_sha.clone()),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    assert!(
        cap.wait_state(&tid_p, HttpTransferState::Running, Duration::from_secs(3))
            .is_some()
    );
    thread::sleep(Duration::from_millis(60));
    let (ptx, prx) = std::sync::mpsc::channel();
    engine.pause_transfer(10, &tid_p, move |res| {
        let _ = ptx.send(res);
    });
    let token_bytes = prx
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap()
        .expect("resume token produced");
    let decoded_tok = ResumeToken::decode_cbor(&token_bytes).unwrap();
    assert_eq!(decoded_tok.etag.as_deref(), Some("\"v1\""));
    assert!(decoded_tok.bytes_written > 0 && decoded_tok.bytes_written < payload.len() as u64);

    let tid_r = engine
        .resume_transfer(
            0,
            ResumeTransferRequest {
                transfer_id: Some("dl-resume-206".into()),
                resume_token: token_bytes.clone(),
                dest_path: None,
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: Some(good_sha),
                headers: Vec::new(),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    let ev_r = cap
        .wait_state(&tid_r, HttpTransferState::Completed, Duration::from_secs(5))
        .expect("resume 206 completed");
    assert_eq!(ev_r.status_code, Some(206));
    assert_eq!(std::fs::read(&dest_resumed).unwrap(), payload);

    // E) If-Range mismatch -> server replies 200 OK -> clean full restart from byte 0.
    let stale_temp = tmp.path().join("stale.part");
    std::fs::write(&stale_temp, &payload[..16_384]).unwrap();
    let dest_restart = tmp.path().join("restarted.bin");
    let mismatch_token = ResumeToken {
        url: format!("http://{addr}/resumable-changed"),
        etag: Some("\"v1\"".into()),
        last_modified: None,
        bytes_written: 16_384,
        temp_path: stale_temp.to_string_lossy().into_owned(),
        dest_path: dest_restart.to_string_lossy().into_owned(),
        total_bytes: Some(payload.len() as u64),
    }
    .encode_cbor()
    .unwrap();
    let tid_200 = engine
        .resume_transfer(
            0,
            ResumeTransferRequest {
                transfer_id: Some("dl-resume-200".into()),
                resume_token: mismatch_token,
                dest_path: None,
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: Some(good_sha_v2),
                headers: Vec::new(),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    let ev_200 = cap
        .wait_state(&tid_200, HttpTransferState::Completed, Duration::from_secs(5))
        .expect("resume 200 fallback completed");
    assert_eq!(ev_200.status_code, Some(200));
    assert_eq!(std::fs::read(&dest_restart).unwrap(), srv_payload_v2);

    // F) Cancel active download cleans up temp file.
    let dest_cancel = tmp.path().join("cancelled.bin");
    let tid_c = engine
        .start_download(
            0,
            DownloadRequest {
                transfer_id: Some("dl-cancel".into()),
                url: format!("http://{addr}/slow-cancel"),
                method: HttpMethod::Get,
                headers: Vec::new(),
                dest_path: dest_cancel.to_string_lossy().into_owned(),
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: None,
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    assert!(
        cap.wait_state(&tid_c, HttpTransferState::Running, Duration::from_secs(3))
            .is_some()
    );
    thread::sleep(Duration::from_millis(50));
    engine.cancel_transfer(&tid_c).unwrap();
    assert!(
        cap.wait_state(&tid_c, HttpTransferState::Cancelled, Duration::from_secs(3))
            .is_some()
    );
    assert!(!dest_cancel.exists());
    let expected_part = tmp.path().join("cancelled.bin.nvpart.dl-cancel");
    assert!(!expected_part.exists(), "cancelled transfer must delete temp file");

    // G) File upload via start_upload.
    let upload_src = tmp.path().join("upload.bin");
    std::fs::write(&upload_src, &payload[..4096]).unwrap();
    let tid_u = engine
        .start_upload(
            0,
            UploadRequest {
                transfer_id: Some("ul-1".into()),
                url: format!("http://{addr}/upload"),
                method: HttpMethod::Put,
                headers: Vec::new(),
                body: HttpBodySource::File {
                    path: upload_src.to_string_lossy().into_owned(),
                    offset: 0,
                    length: None,
                },
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 10_000,
            },
        )
        .unwrap();
    let ev_u = cap
        .wait_state(&tid_u, HttpTransferState::Completed, Duration::from_secs(5))
        .expect("upload completed");
    assert_eq!(ev_u.status_code, Some(201));

    // Verify list_transfers includes tracked entries.
    let listed = engine.list_transfers(0).unwrap();
    assert!(listed.iter().any(|t| t.transfer_id == "dl-ok"));
    assert!(listed.iter().any(|t| t.transfer_id == "ul-1"));

    let _ = HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback)
        .send(&HttpRequest::get(format!("http://{addr}/quit")));
    server.join().unwrap();
}

#[test]
fn beacon_capabilities_and_error_edge_cases() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();

    let server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let head = read_http_req_head(&mut s).unwrap();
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
        s.read_exact(&mut body).unwrap();
        let _ = s.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        let _ = tx.send((head, body));
    });

    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback));

    let caps = engine.capabilities().unwrap();
    assert!(caps.streaming_response);
    assert!(caps.streaming_request);
    assert!(caps.multipart_file_stream);
    assert!(caps.pause_resume);
    assert!(caps.http_cache);
    assert!(caps.cookie_jar);
    assert!(caps.transaction_metrics);
    assert!(caps.keepalive_beacon);
    assert!(caps.hardened_ssrf);

    // Default session 0 cannot be closed.
    assert_eq!(engine.close_session(0), Err(NvModStatus::InvalidArg));

    // Unknown transfer IDs fail cleanly with NotFound.
    let (ptx, prx) = std::sync::mpsc::channel();
    engine.pause_transfer(99, "does-not-exist", move |res| {
        let _ = ptx.send(res);
    });
    assert_eq!(
        prx.recv_timeout(Duration::from_secs(2)).unwrap(),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        engine.cancel_transfer("does-not-exist"),
        Err(NvModStatus::NotFound)
    );

    // Oversized beacon (> MAX_BEACON_BYTES) rejected immediately.
    let mut oversize_req = HttpRequest::post(
        format!("http://{addr}/beacon"),
        vec![b'x'; (MAX_BEACON_BYTES as usize) + 1],
    );
    oversize_req.headers.push(HttpHeader {
        name: "Content-Type".into(),
        value: "application/json".into(),
    });
    assert_eq!(
        engine.send_beacon(0, oversize_req),
        Err(NvModStatus::InvalidArg)
    );

    // Valid beacon delivered in background.
    let mut valid_req =
        HttpRequest::post(format!("http://{addr}/beacon"), br#"{"ev":"exit"}"#.to_vec());
    valid_req.headers.push(HttpHeader {
        name: "Content-Type".into(),
        value: "application/json".into(),
    });
    let queued = engine.send_beacon(0, valid_req).unwrap();
    assert!(queued);

    let (head, body) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(head.starts_with("POST /beacon HTTP/1.1"));
    assert!(head.to_ascii_lowercase().contains("content-type: application/json"));
    assert_eq!(body, br#"{"ev":"exit"}"#);
    server.join().unwrap();
}
