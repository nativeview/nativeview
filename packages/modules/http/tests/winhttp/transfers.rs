//! Downloads and uploads: files, pausing, cancelling, and resuming.

use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_http::{
    HttpBodySource, HttpConflictPolicy, HttpHybrid, HttpMethod, HttpTransferMode,
    HttpTransferState, UploadRequest,
};
use nativeview_test_support::loader_common::TempDirGuard;

use crate::support::{EventSinkGuard, download_request, resume_request, serve};
use crate::{App, LONG, read_body, respond, wait_for_close};

const SIZE: usize = 300_000;

fn content() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

/// Sends half of the file and stalls; continues it for a matching range request.
fn stalling_server() -> (String, Receiver<String>) {
    let (tx, seen) = channel();
    let base = serve(move |head, stream| {
        tx.send(head.to_ascii_lowercase()).unwrap();
        let content = content();
        let lower = head.to_ascii_lowercase();
        if let Some(rest) = lower.split("\r\nrange: bytes=").nth(1) {
            let start: usize = rest.split('-').next().unwrap().parse().unwrap();
            let head = format!(
                "HTTP/1.1 206 X\r\nContent-Length: {}\r\nETag: \"v1\"\r\nContent-Range: bytes {start}-{}/{SIZE}\r\n\r\n",
                SIZE - start,
                SIZE - 1,
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&content[start..]).unwrap();
        } else {
            let head = format!("HTTP/1.1 200 X\r\nContent-Length: {SIZE}\r\nETag: \"v1\"\r\n\r\n");
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&content[..SIZE / 2]).unwrap();
            wait_for_close(stream);
        }
    });
    (base, seen)
}

fn pause(app: &mut App, id: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
    let (tx, rx) = channel();
    app.engine
        .pause_transfer(0, id, move |result| tx.send(result).unwrap());
    rx.recv_timeout(LONG).unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_paused_download_continues_where_it_stopped() {
    let sink = EventSinkGuard::install();
    let (base, seen) = stalling_server();
    let tmp = TempDirGuard::new("winhttp-resume");
    let dest = tmp.path().join("file.bin");
    let mut app = App::new();
    app.engine
        .start_download(app.session, download_request("dl", base, &dest))
        .unwrap();
    // Progress is throttled, so the last bytes before the stall may go unreported.
    let begun = |p: &nativeview_http::TransferProgress| p.bytes_transferred >= SIZE as u64 / 4;
    assert!(
        sink.capture
            .wait_for(LONG, |c| c.progress.lock().unwrap().iter().any(begun))
    );
    let token = pause(&mut app, "dl").unwrap().unwrap();
    assert!(!seen.recv().unwrap().contains("\r\nrange:"));

    // A resume that is refused changes nothing.
    let mut refused = resume_request("dl", token.clone());
    refused.expected_sha256 = Some(vec![0; 5]);
    assert_eq!(
        app.engine.resume_transfer(app.session, refused),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        app.engine.list_transfers(app.session).unwrap()[0].state,
        HttpTransferState::Paused
    );

    app.engine
        .resume_transfer(app.session, resume_request("dl", token))
        .unwrap();
    assert!(
        sink.capture
            .wait_state("dl", HttpTransferState::Completed, LONG)
            .is_some()
    );
    let resumed = seen.recv().unwrap();
    assert!(resumed.contains("\r\nif-range: \"v1\"\r\n"), "{resumed}");
    assert!(!resumed.contains("range: bytes=0-"), "{resumed}");
    assert_eq!(std::fs::read(&dest).unwrap(), content());
    assert_eq!(files(tmp.path()), ["file.bin"]);
}

#[test]
fn a_download_paused_before_its_first_byte_can_be_completed() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, stream| {
        std::thread::sleep(Duration::from_millis(400));
        let head = format!("HTTP/1.1 200 X\r\nContent-Length: {SIZE}\r\n\r\n");
        // The client may be gone by now.
        let _ = stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(&content()));
    });
    let tmp = TempDirGuard::new("winhttp-early");
    let dest = tmp.path().join("file.bin");
    let mut app = App::new();
    app.engine
        .start_download(app.session, download_request("dl", base, &dest))
        .unwrap();
    assert!(
        sink.capture
            .wait_state("dl", HttpTransferState::Running, LONG)
            .is_some()
    );
    let token = pause(&mut app, "dl").unwrap().unwrap();
    assert!(
        sink.capture.progress.lock().unwrap().is_empty(),
        "nothing had arrived"
    );
    app.engine
        .resume_transfer(app.session, resume_request("dl", token))
        .unwrap();
    assert!(
        sink.capture
            .wait_state("dl", HttpTransferState::Completed, LONG)
            .is_some()
    );
    assert_eq!(std::fs::read(&dest).unwrap(), content());
}

#[test]
fn whatever_races_a_cancel_the_transfer_ends_cancelled_once() {
    let sink = EventSinkGuard::install();
    let (base, _seen) = stalling_server();
    let tmp = TempDirGuard::new("winhttp-race");
    let mut app = App::new();
    for round in 0..12u64 {
        let id = format!("dl-{round}");
        let dest = tmp.path().join(&id);
        app.engine
            .start_download(app.session, download_request(&id, base.clone(), &dest))
            .unwrap();
        std::thread::sleep(Duration::from_millis(round * 7));
        let (tx, paused) = channel();
        app.engine
            .pause_transfer(0, &id, move |result| tx.send(result).unwrap());
        app.engine.cancel_transfer(&id).unwrap();
        paused.recv_timeout(LONG).unwrap().unwrap();
        assert!(
            sink.capture
                .wait_state(&id, HttpTransferState::Cancelled, LONG)
                .is_some()
        );
        std::thread::sleep(Duration::from_millis(20));
        let states = sink.capture.states.lock().unwrap();
        let states: Vec<_> = states
            .iter()
            .filter(|e| e.transfer_id == id)
            .map(|e| e.state)
            .collect();
        assert_eq!(
            states.last(),
            Some(&HttpTransferState::Cancelled),
            "{states:?}"
        );
        let ends = states
            .iter()
            .filter(|s| **s == HttpTransferState::Cancelled);
        assert_eq!(ends.count(), 1, "{states:?}");
    }
    assert!(files(tmp.path()).is_empty(), "{:?}", files(tmp.path()));
}

#[test]
fn an_existing_file_is_replaced_only_on_request() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, stream| respond(stream, 200, "", b"new"));
    let tmp = TempDirGuard::new("winhttp-conflict");
    let dest = tmp.path().join("file");
    let mut app = App::new();
    let mut req = download_request("first", base.clone(), &dest);
    req.conflict_policy = HttpConflictPolicy::FailIfExists;
    app.engine.start_download(app.session, req.clone()).unwrap();
    assert!(
        sink.capture
            .wait_state("first", HttpTransferState::Completed, LONG)
            .is_some()
    );
    std::fs::write(&dest, "mine").unwrap();
    assert_eq!(
        app.engine.start_download(app.session, req),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(std::fs::read(&dest).unwrap(), b"mine");
    app.engine
        .start_download(app.session, download_request("second", base, &dest))
        .unwrap();
    assert!(
        sink.capture
            .wait_state("second", HttpTransferState::Completed, LONG)
            .is_some()
    );
    assert_eq!(std::fs::read(&dest).unwrap(), b"new");
    assert_eq!(files(tmp.path()), ["file"]);
}

#[test]
fn uploads_stream_from_disk_and_cannot_be_paused() {
    let sink = EventSinkGuard::install();
    let (tx, seen) = channel();
    let (release, hold) = channel::<()>();
    let hold = std::sync::Mutex::new(hold);
    let base = serve(move |head, stream| {
        tx.send(read_body(head, stream)).unwrap();
        let _ = hold.lock().unwrap().recv_timeout(LONG);
        respond(stream, 201, "", b"");
    });
    let tmp = TempDirGuard::new("winhttp-upload");
    let path = tmp.path().join("up");
    std::fs::write(&path, content()).unwrap();
    let mut app = App::new();
    let req = UploadRequest {
        transfer_id: Some("up".into()),
        url: base,
        method: HttpMethod::Put,
        headers: Vec::new(),
        body: HttpBodySource::File {
            path: path.to_string_lossy().into_owned(),
            offset: 0,
            length: None,
        },
        mode: HttpTransferMode::Foreground,
        constraints: None,
        timeout_ms: 0,
    };
    app.engine.start_upload(app.session, req).unwrap();
    assert_eq!(seen.recv_timeout(LONG).unwrap(), content());
    assert_eq!(pause(&mut app, "up"), Err(NvModStatus::Unsupported));
    release.send(()).unwrap();
    let done = sink
        .capture
        .wait_state("up", HttpTransferState::Completed, LONG)
        .unwrap();
    assert_eq!(done.status_code, Some(201));
}

#[test]
fn closing_a_session_ends_its_transfers() {
    let sink = EventSinkGuard::install();
    let (base, _seen) = stalling_server();
    let tmp = TempDirGuard::new("winhttp-close");
    let mut app = App::new();
    app.engine
        .start_download(
            app.session,
            download_request("dl", base, &tmp.path().join("f")),
        )
        .unwrap();
    assert!(
        sink.capture
            .wait_for(LONG, |c| !c.progress.lock().unwrap().is_empty())
    );
    app.engine.close_session(app.session).unwrap();
    assert!(
        sink.capture
            .wait_state("dl", HttpTransferState::Cancelled, LONG)
            .is_some()
    );
    assert!(files(tmp.path()).is_empty());
}
