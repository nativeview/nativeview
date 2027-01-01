//! Background transfers that outlive the engine, the process, or the connection.
#![cfg(test)]

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::io::Write;
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_http::{
    BackgroundTransferOptions, DirectHttpEngine, DownloadRequest, HttpBodySource, HttpClient,
    HttpConflictPolicy, HttpHeader, HttpHybrid, HttpMethod, HttpNetworkConstraints,
    HttpSessionConfig, HttpSsrfPolicy, HttpTransferMode, HttpTransferState, ResumeTransferRequest,
    SsrfPolicy, TransferInfo, UploadRequest, default_session_config,
};
use nativeview_test_support::loader_common::TempDirGuard;

mod support;
use support::{EventSinkGuard, serve};

const WAIT: Duration = Duration::from_secs(10);
const SIZE: usize = 40_000;

fn payload() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// Sends `payload`, slowly unless a range is asked for, and counts the range requests.
fn slow_then_fast(ranges: Arc<AtomicUsize>) -> impl Fn(&str, &mut TcpStream) + Send + Sync {
    move |head, s| {
        let data = payload();
        let start = head
            .lines()
            .find_map(|l| {
                l.to_ascii_lowercase()
                    .strip_prefix("range: bytes=")
                    .map(str::to_owned)
            })
            .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
        let Some(start) = start else {
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: {SIZE}\r\nConnection: close\r\n\r\n"
            );
            for chunk in data.chunks(200) {
                if s.write_all(chunk).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(25));
            }
            return;
        };
        ranges.fetch_add(1, Ordering::SeqCst);
        let _ = write!(
            s,
            "HTTP/1.1 206 Partial Content\r\nETag: \"v1\"\r\nContent-Range: bytes {start}-{}/{SIZE}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            SIZE - 1,
            SIZE - start
        );
        let _ = s.write_all(&data[start..]);
    }
}

fn background() -> HttpTransferMode {
    HttpTransferMode::Background(BackgroundTransferOptions {
        discretionary: false,
        earliest_begin_unix_ms: None,
        requires_unmetered: false,
        requires_charging: false,
        notification_title: None,
    })
}

fn download(url: &str, dest: &Path) -> DownloadRequest {
    DownloadRequest {
        transfer_id: None,
        url: url.into(),
        method: HttpMethod::Get,
        headers: Vec::new(),
        dest_path: dest.to_string_lossy().into_owned(),
        conflict_policy: HttpConflictPolicy::FailIfExists,
        expected_sha256: None,
        mode: background(),
        constraints: None,
        timeout_ms: 0,
    }
}

fn upload(url: &str, method: HttpMethod) -> UploadRequest {
    UploadRequest {
        transfer_id: None,
        url: url.into(),
        method,
        headers: Vec::new(),
        body: HttpBodySource::Bytes(b"body".to_vec()),
        mode: background(),
        constraints: None,
        timeout_ms: 0,
    }
}

fn config() -> HttpSessionConfig {
    let mut config = default_session_config();
    config.ssrf_policy = HttpSsrfPolicy::AllowLoopback;
    config.background_session_id = Some("com.example/sync".into());
    config
}

/// Starts the application anew.
fn launch(state: &Path) -> (DirectHttpEngine, u64) {
    let mut engine =
        DirectHttpEngine::with_client(HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback))
            .with_state_dir(state);
    let session = engine.create_session(config()).unwrap();
    (engine, session)
}

fn received(sink: &EventSinkGuard, id: &str, bytes: u64) {
    assert!(sink.capture.wait_for(WAIT, |c| {
        let progress = c.progress.lock().unwrap();
        progress
            .iter()
            .any(|p| p.transfer_id == id && p.bytes_transferred >= bytes)
    }));
}

fn only(engine: &mut DirectHttpEngine, session: u64) -> TransferInfo {
    let mut all = engine.list_transfers(session).unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[test]
fn a_download_continues_after_the_engine_is_gone_and_is_listed_until_acknowledged() {
    let sink = EventSinkGuard::install();
    let ranges = Arc::new(AtomicUsize::new(0));
    let url = serve(slow_then_fast(Arc::clone(&ranges)));
    let tmp = TempDirGuard::new("http-v2-journal");
    let (state, out) = (tmp.path().join("state"), tmp.path().join("out"));
    let dest = out.join("file.bin");

    let (mut engine, session) = launch(&state);
    let id = engine
        .start_download(session, download(&url, &dest))
        .unwrap();
    received(&sink, &id, 1);
    drop(engine);
    assert_eq!(files_in(&out), 1, "the partial file stays");
    let ended = |c: &support::EventCapture| {
        let states = c.states.lock().unwrap();
        states
            .iter()
            .any(|e| e.state == HttpTransferState::Cancelled)
    };
    assert!(!ended(&sink.capture));

    let (mut engine, session) = launch(&state);
    assert_eq!(only(&mut engine, session).transfer_id, id);
    assert!(
        sink.capture
            .wait_state(&id, HttpTransferState::Completed, WAIT)
            .is_some()
    );
    assert_eq!(std::fs::read(&dest).unwrap(), payload());
    assert_eq!(ranges.load(Ordering::SeqCst), 1);
    assert_eq!(files_in(&out), 1);
    // A new transfer does not take over the restored id.
    let other = engine
        .start_download(session, download(&url, &out.join("other.bin")))
        .unwrap();
    assert_ne!(other, id);
    engine.cancel_transfer(&other).unwrap();
    assert!(
        sink.capture
            .wait_state(&other, HttpTransferState::Cancelled, WAIT)
            .is_some()
    );
    drop(engine);

    // The app missed the completion: it is still reported, until acknowledged.
    let (mut engine, session) = launch(&state);
    let info = only(&mut engine, session);
    assert_eq!(
        (info.state, info.status_code),
        (HttpTransferState::Completed, Some(206))
    );
    engine.ack_background_session("com.example/sync").unwrap();
    assert_eq!(
        engine.ack_background_session("unknown"),
        Err(NvModStatus::NotFound)
    );
    drop(engine);
    let (mut engine, session) = launch(&state);
    assert!(engine.list_transfers(session).unwrap().is_empty());
}

/// Body of the process killed by the next test.
#[test]
#[ignore = "started by a_download_survives_sigkill"]
fn killed_process() {
    let Ok(dir) = std::env::var("NV_JOURNAL_TEST_DIR") else {
        return;
    };
    let url = std::env::var("NV_JOURNAL_TEST_URL").unwrap();
    let (mut engine, session) = launch(&Path::new(&dir).join("state"));
    let dest = Path::new(&dir).join("file.bin");
    engine
        .start_download(session, download(&url, &dest))
        .unwrap();
    thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_download_survives_sigkill() {
    let sink = EventSinkGuard::install();
    let ranges = Arc::new(AtomicUsize::new(0));
    let url = serve(slow_then_fast(Arc::clone(&ranges)));
    let tmp = TempDirGuard::new("http-v2-sigkill");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["killed_process", "--exact", "--ignored"])
        .env("NV_JOURNAL_TEST_DIR", tmp.path())
        .env("NV_JOURNAL_TEST_URL", &url)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Past the first checkpoint, but before the slow response ends after 5 seconds.
    thread::sleep(Duration::from_millis(3_200));
    child.kill().unwrap();
    child.wait().unwrap();
    let dest = tmp.path().join("file.bin");
    assert!(!dest.exists());

    let (mut engine, session) = launch(&tmp.path().join("state"));
    let info = only(&mut engine, session);
    assert!(info.bytes_transferred > 0, "{info:?}");
    assert!(
        sink.capture
            .wait_state(&info.transfer_id, HttpTransferState::Completed, WAIT)
            .is_some()
    );
    assert_eq!(std::fs::read(&dest).unwrap(), payload());
    assert_eq!(ranges.load(Ordering::SeqCst), 1);
}

#[test]
fn a_lost_connection_is_waited_out() {
    let sink = EventSinkGuard::install();
    let ranges = Arc::new(AtomicUsize::new(0));
    let full = slow_then_fast(Arc::clone(&ranges));
    let url = serve(move |head, s| {
        if head.to_ascii_lowercase().contains("range:") {
            return full(head, s);
        }
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: {SIZE}\r\nConnection: close\r\n\r\n"
        );
        let _ = s.write_all(&payload()[..1000]);
    });
    let tmp = TempDirGuard::new("http-v2-offline");
    let dest = tmp.path().join("file.bin");
    let (mut engine, session) = launch(&tmp.path().join("state"));
    let id = engine
        .start_download(session, download(&url, &dest))
        .unwrap();
    assert!(
        sink.capture
            .wait_state(&id, HttpTransferState::Completed, WAIT)
            .is_some()
    );
    assert!(
        sink.capture
            .wait_state(&id, HttpTransferState::WaitingForConnectivity, WAIT)
            .is_some()
    );
    assert_eq!(std::fs::read(&dest).unwrap(), payload());
}

#[test]
fn interrupted_uploads_are_repeated_only_when_that_is_safe() {
    let sink = EventSinkGuard::install();
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&requests);
    let url = serve(move |_, s| {
        if seen.fetch_add(1, Ordering::SeqCst) < 2 {
            thread::sleep(Duration::from_secs(4));
        }
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    let tmp = TempDirGuard::new("http-v2-uploads");
    let (mut engine, session) = launch(tmp.path());
    let put = engine
        .start_upload(session, upload(&url, HttpMethod::Put))
        .unwrap();
    let post = engine
        .start_upload(session, upload(&url, HttpMethod::Post))
        .unwrap();
    received(&sink, &put, 4);
    received(&sink, &post, 4);
    drop(engine);

    let (mut engine, session) = launch(tmp.path());
    assert!(
        sink.capture
            .wait_state(&put, HttpTransferState::Completed, WAIT)
            .is_some()
    );
    let all = engine.list_transfers(session).unwrap();
    let post = all.iter().find(|t| t.transfer_id == post).unwrap();
    assert_eq!(post.state, HttpTransferState::Failed);
    assert!(post.error_message.as_deref().unwrap().contains("twice"));
    assert_eq!(requests.load(Ordering::SeqCst), 3);
}

fn journal_entries(state: &Path) -> impl Iterator<Item = std::fs::DirEntry> {
    std::fs::read_dir(state)
        .unwrap()
        .flat_map(|journal| std::fs::read_dir(journal.unwrap().path()).unwrap())
        .map(Result::unwrap)
}

fn contains_secret(file: &std::fs::DirEntry) -> bool {
    let secret = b"secret-token";
    let content = std::fs::read(file.path()).unwrap();
    content.windows(secret.len()).any(|part| part == secret)
}

fn assert_sanitized_journal(state: &Path, expected_records: usize) {
    let mut records = 0;
    for file in journal_entries(state) {
        // An open session locks this empty file. Windows denies even a read at EOF.
        if file.file_name() == "lock" {
            assert_eq!(
                file.metadata().unwrap().len(),
                0,
                "lock must contain no data"
            );
            continue;
        }
        assert!(!contains_secret(&file), "credentials in {:?}", file.path());
        if file.path().extension().is_some_and(|x| x == "transfer") {
            records += 1;
            let metadata = file.metadata().unwrap();
            assert!(metadata.len() > 0, "empty record at {:?}", file.path());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
            }
        }
    }
    assert_eq!(records, expected_records);
}

#[test]
fn a_paused_download_stays_paused_across_runs() {
    let sink = EventSinkGuard::install();
    let url = serve(slow_then_fast(Arc::default()));
    let tmp = TempDirGuard::new("http-v2-paused");
    let (state, out) = (tmp.path().join("state"), tmp.path().join("out"));
    let (mut engine, session) = launch(&state);
    let pause = |engine: &mut DirectHttpEngine, id: &str| {
        let (tx, rx) = std::sync::mpsc::channel();
        engine.pause_transfer(1, id, move |res| tx.send(res).unwrap());
        rx.recv_timeout(WAIT).unwrap().unwrap().unwrap()
    };
    let secret = HttpHeader {
        name: "Authorization".into(),
        value: "Bearer secret-token".into(),
    };
    let mut later = download(&url, &out.join("later.bin"));
    if let HttpTransferMode::Background(options) = &mut later.mode {
        options.earliest_begin_unix_ms = Some(i64::MAX);
    }
    let scheduled = engine.start_download(session, later).unwrap();
    let id = engine
        .start_download(
            session,
            DownloadRequest {
                headers: vec![secret],
                ..download(&url, &out.join("file.bin"))
            },
        )
        .unwrap();
    received(&sink, &id, 1);
    // A checkpoint may be replacing a temporary file. Only a published record can resume.
    assert!(
        journal_entries(&state).any(|file| {
            file.path().extension().is_some_and(|x| x == "transfer") && contains_secret(&file)
        }),
        "a running transfer may have to continue"
    );
    let token = pause(&mut engine, &id);
    assert_sanitized_journal(&state, 2);
    pause(&mut engine, &scheduled);
    drop(engine);

    let (mut engine, session) = launch(&state);
    let states: Vec<_> = engine
        .list_transfers(session)
        .unwrap()
        .into_iter()
        .map(|t| t.state)
        .collect();
    assert_eq!(states, [HttpTransferState::Paused; 2]);
    assert_eq!(pause(&mut engine, &id), token);
    engine
        .resume_transfer(
            session,
            ResumeTransferRequest {
                transfer_id: Some(id.clone()),
                resume_token: token,
                dest_path: None,
                conflict_policy: HttpConflictPolicy::Overwrite,
                expected_sha256: None,
                headers: Vec::new(),
                mode: background(),
                constraints: None,
                timeout_ms: 0,
            },
        )
        .unwrap();
    assert!(
        sink.capture
            .wait_state(&id, HttpTransferState::Completed, WAIT)
            .is_some()
    );
    engine.cancel_transfer(&scheduled).unwrap();
    engine.ack_background_session("com.example/sync").unwrap();
    drop(engine);
    let (mut engine, session) = launch(&state);
    assert!(engine.list_transfers(session).unwrap().is_empty());
}

#[test]
fn journals_are_private_exclusive_and_refuse_what_they_cannot_keep() {
    let tmp = TempDirGuard::new("http-v2-journal-rules");
    let (mut engine, session) = launch(tmp.path());
    assert_eq!(
        engine.create_session(config()),
        Err(NvModStatus::InvalidArg)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::fs::read_dir(tmp.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    }

    let dest = tmp.path().join("x");
    let with = |change: &dyn Fn(&mut BackgroundTransferOptions)| {
        let mut req = download("http://127.0.0.1:9/", &dest);
        if let HttpTransferMode::Background(options) = &mut req.mode {
            change(options);
        }
        req
    };
    let mut metered = download("http://127.0.0.1:9/", &dest);
    metered.constraints = Some(HttpNetworkConstraints {
        allows_cellular: false,
        allows_expensive: true,
        allows_constrained: true,
        waits_for_connectivity: false,
    });
    for req in [
        with(&|o| o.requires_unmetered = true),
        with(&|o| o.requires_charging = true),
        metered,
    ] {
        assert_eq!(
            engine.start_download(session, req),
            Err(NvModStatus::Unsupported)
        );
    }
    // The default session has no identifier under which a later run could find the transfer.
    assert_eq!(
        engine.start_download(0, with(&|_| {})),
        Err(NvModStatus::Unsupported)
    );

    engine.close_session(session).unwrap();
    assert!(engine.create_session(config()).is_ok());
}

#[test]
fn a_closed_session_releases_its_journal_and_keeps_only_finished_results() {
    let sink = EventSinkGuard::install();
    let url = serve(slow_then_fast(Arc::default()));
    let quick = serve(|_, s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
    });
    let tmp = TempDirGuard::new("http-v2-journal-close");
    let (state, out) = (tmp.path().join("state"), tmp.path().join("out"));
    let (mut engine, session) = launch(&state);
    let mut secret = download(&quick, &out.join("done"));
    secret.headers.push(HttpHeader {
        name: "Authorization".into(),
        value: "Bearer secret-token".into(),
    });
    let done = engine.start_download(session, secret).unwrap();
    assert!(
        sink.capture
            .wait_state(&done, HttpTransferState::Completed, WAIT)
            .is_some()
    );
    let running = engine
        .start_download(session, download(&url, &out.join("running")))
        .unwrap();
    received(&sink, &running, 1);
    engine.close_session(session).unwrap();

    let session = engine.create_session(config()).unwrap();
    let listed = only(&mut engine, session);
    assert_eq!(
        (listed.transfer_id, listed.state),
        (done, HttpTransferState::Completed)
    );
    assert!(
        sink.capture
            .wait_state(&running, HttpTransferState::Cancelled, WAIT)
            .is_some()
    );
    assert_sanitized_journal(&state, 1);
    engine.ack_background_session("com.example/sync").unwrap();
    assert_sanitized_journal(&state, 0);
}

#[test]
fn a_repeatable_background_upload_outlasts_a_lost_connection() {
    let sink = EventSinkGuard::install();
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);
    let url = serve(move |head, s| {
        // The first connection of each kind breaks before an answer.
        let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
        if !first && head.starts_with("PUT") {
            let mut body = [0u8; 4];
            let _ = std::io::Read::read_exact(s, &mut body);
            assert_eq!(&body, b"data");
            let _ = s.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        }
    });
    let tmp = TempDirGuard::new("http-v2-upload-outage");
    let (mut engine, session) = launch(tmp.path());
    let start = |engine: &mut DirectHttpEngine, method| {
        let mut req = upload(&url, method);
        req.body = HttpBodySource::Bytes(b"data".to_vec());
        engine.start_upload(session, req).unwrap()
    };
    let put = start(&mut engine, HttpMethod::Put);
    assert!(
        sink.capture
            .wait_state(&put, HttpTransferState::WaitingForConnectivity, WAIT)
            .is_some()
    );
    assert!(
        sink.capture
            .wait_state(&put, HttpTransferState::Completed, WAIT)
            .is_some()
    );
    // A POST may have been applied before the connection broke, so it is not repeated.
    attempts.store(0, Ordering::SeqCst);
    let post = start(&mut engine, HttpMethod::Post);
    assert!(
        sink.capture
            .wait_state(&post, HttpTransferState::Failed, WAIT)
            .is_some()
    );
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}
