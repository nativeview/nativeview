//! Streams: credits, pushed bodies, cancellation, and ends that are none.

use std::io::Write;
use std::sync::mpsc::channel;
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_http::{HttpBodySource, HttpHybrid, HttpMethod, HttpRequest};

use crate::support::{EventSinkGuard, serve};
use crate::{App, CANCELS_IO, LONG, read_body, respond, wait_for_close, wine_lacks};

fn finished(sink: &EventSinkGuard, stream: u64) -> bool {
    let chunks = sink.capture.chunks.lock().unwrap();
    chunks.iter().any(|(id, _, eof)| *id == stream && *eof)
}

#[test]
fn a_stream_delivers_exactly_what_was_granted() {
    let sink = EventSinkGuard::install();
    let body: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
    let sent = body.clone();
    let base = serve(move |_, stream| respond(stream, 200, "", &sent));
    let mut app = App::new();
    let id = app
        .engine
        .open_stream(app.session, HttpRequest::get(base), 0)
        .unwrap();
    assert!(
        sink.capture
            .wait_for(LONG, |c| !c.heads.lock().unwrap().is_empty())
    );
    std::thread::sleep(Duration::from_millis(200));
    let mut granted = 0;
    for credits in [1u32, 10, 70_000, 200_000] {
        assert_eq!(
            sink.capture.body_of(id).len(),
            granted,
            "nothing without credits"
        );
        app.engine.grant_read_credits(id, credits).unwrap();
        granted = (granted + credits as usize).min(body.len());
        assert!(
            sink.capture
                .wait_for(LONG, |c| c.body_of(id).len() >= granted)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(sink.capture.wait_closed(id, LONG), Some(NvModStatus::Ok));
    assert_eq!(sink.capture.body_of(id), body);
    assert!(finished(&sink, id));
}

#[test]
fn an_open_stream_may_stay_silent_but_a_missing_head_is_bounded() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, stream| {
        if head.starts_with("GET /events") {
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nfirst").unwrap();
            std::thread::sleep(Duration::from_millis(1200));
            stream.write_all(b"second").unwrap();
        } else {
            wait_for_close(stream);
        }
    });
    let mut app = App::new();
    let events = app
        .engine
        .open_stream(
            app.session,
            HttpRequest::get(format!("{base}/events")),
            1000,
        )
        .unwrap();
    let mut req = HttpRequest::get(format!("{base}/none"));
    req.read_timeout_ms = 300;
    // Under Wine its thread would wait for as long as the server.
    let missing =
        (!wine_lacks(CANCELS_IO)).then(|| app.engine.open_stream(app.session, req, 1000).unwrap());
    if let Some(missing) = missing {
        assert_eq!(
            sink.capture.wait_closed(missing, LONG),
            Some(NvModStatus::IoError)
        );
    }
    assert_eq!(
        sink.capture.wait_closed(events, LONG),
        Some(NvModStatus::Ok)
    );
    assert_eq!(sink.capture.body_of(events), b"firstsecond");
}

#[test]
fn a_failed_stream_does_not_look_finished() {
    let sink = EventSinkGuard::install();
    let base = serve(|_, stream| {
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial")
            .unwrap();
    });
    let mut app = App::new();
    let id = app
        .engine
        .open_stream(app.session, HttpRequest::get(base), 1000)
        .unwrap();
    assert_eq!(
        sink.capture.wait_closed(id, LONG),
        Some(NvModStatus::IoError)
    );
    assert!(!finished(&sink, id));
}

#[test]
fn cancelling_and_closing_release_the_server() {
    let sink = EventSinkGuard::install();
    let (tx, closed) = channel();
    let base = serve(move |_, stream| {
        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
        tx.send(wait_for_close(stream)).unwrap();
    });
    let mut app = App::new();
    let open = |app: &mut App| {
        let id = app
            .engine
            .open_stream(app.session, HttpRequest::get(&base), 10)
            .unwrap();
        assert!(sink.capture.wait_for(LONG, |c| {
            c.heads.lock().unwrap().iter().any(|(h, _)| *h == id)
        }));
        id
    };
    let cancelled = open(&mut app);
    app.engine.cancel_stream(cancelled).unwrap();
    let with_session = open(&mut app);
    app.engine.close_session(app.session).unwrap();
    for id in [cancelled, with_session] {
        assert_eq!(
            sink.capture.wait_closed(id, LONG),
            Some(NvModStatus::Cancelled)
        );
        assert!(!finished(&sink, id));
        if !wine_lacks(CANCELS_IO) {
            assert_eq!(closed.recv_timeout(LONG), Ok(true));
        }
    }
}

#[test]
fn pushed_chunks_arrive_in_order() {
    let sink = EventSinkGuard::install();
    let base = serve(|head, stream| {
        let body = read_body(head, stream);
        respond(stream, 200, "", &body);
    });
    let mut app = App::new();
    let mut req = HttpRequest::get(base).with_body_source(HttpBodySource::Stream);
    req.method = HttpMethod::Post;
    let id = app.engine.open_stream(app.session, req, 1 << 20).unwrap();
    let mut expected = Vec::new();
    let (tx, written) = channel();
    for i in 0..40u8 {
        let chunk = vec![i; 1 + usize::from(i) * 1000];
        expected.extend_from_slice(&chunk);
        let tx = tx.clone();
        app.engine
            .write_stream_chunk(0, id, &chunk, i == 39, move |result| {
                tx.send((i, result)).unwrap()
            });
    }
    for i in 0..40 {
        assert_eq!(written.recv_timeout(LONG).unwrap(), (i, Ok(())));
    }
    assert_eq!(sink.capture.wait_closed(id, LONG), Some(NvModStatus::Ok));
    assert_eq!(sink.capture.body_of(id), expected);
}

#[test]
fn a_blocked_upload_can_be_cancelled() {
    if wine_lacks(CANCELS_IO) {
        return;
    }
    let sink = EventSinkGuard::install();
    let (tx, arrived) = channel();
    let (release, hold) = channel::<()>();
    let hold = std::sync::Mutex::new(hold);
    let base = serve(move |_, _stream| {
        tx.send(()).unwrap();
        // Never reads the body, so the sender's buffers fill up.
        let _ = hold.lock().unwrap().recv_timeout(LONG);
    });
    let mut app = App::new();
    let bytes = HttpBodySource::Bytes(vec![1; 64 << 20]);
    let mut req = HttpRequest::get(base).with_body_source(bytes);
    req.method = HttpMethod::Post;
    let id = app.engine.open_stream(app.session, req, 0).unwrap();
    arrived.recv_timeout(LONG).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    app.engine.cancel_stream(id).unwrap();
    assert_eq!(
        sink.capture.wait_closed(id, Duration::from_secs(5)),
        Some(NvModStatus::Cancelled)
    );
    release.send(()).unwrap();
}
