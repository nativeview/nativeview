//! What becomes of running requests when an HTTP/2 connection is retired, refuses them or breaks.

use std::io::Read;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nativeview_http::{
    DirectHttpEngine, HttpBodySource, HttpClient, HttpError, HttpHybrid, HttpMethod, HttpRequest,
};

use super::edge_cases::{DEADLINE_MS, h2_cfg};
use super::support::EventSinkGuard;
use super::{accept_h2, base_tls, build_pki, client_from_tls, h2_enc, h2_read, h2_reply, h2_write};

type Connection = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

const DATA: u8 = 0x0;
const HEADERS: u8 = 0x1;
const RST_STREAM: u8 = 0x3;
const SETTINGS: u8 = 0x4;
const GOAWAY: u8 = 0x7;
const WINDOW_UPDATE: u8 = 0x8;
/// `END_STREAM` on data and headers, `ACK` on settings.
const FLAG_END: u8 = 0x1;
const FLAG_END_HEADERS: u8 = 0x4;
const REFUSED_STREAM: u32 = 0x7;

struct Origin<T> {
    client: HttpClient,
    url: String,
    /// How many connections the client has opened.
    connections: Arc<AtomicUsize>,
    script: JoinHandle<T>,
}

/// Runs `script` as the server of an origin. Each call of its argument takes the next connection.
///
/// A script returns the connections it still holds. Closing one with unread frames resets it, and
/// the client could lose the answer it is about to read.
fn origin<T: Send + 'static>(
    script: impl FnOnce(&mut dyn FnMut() -> Connection) -> T + Send + 'static,
) -> Origin<T> {
    let pki = build_pki();
    let config = h2_cfg(&pki);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://localhost:{}/", listener.local_addr().unwrap().port());
    let connections = Arc::new(AtomicUsize::new(0));
    let accepted = Arc::clone(&connections);
    let script = thread::spawn(move || {
        script(&mut || {
            let connection = accept_h2(&listener, Arc::clone(&config)).unwrap();
            accepted.fetch_add(1, Ordering::SeqCst);
            connection
        })
    });
    Origin { client: client_from_tls(&base_tls(&pki)), url, connections, script }
}

fn request(url: &str, method: HttpMethod, body: HttpBodySource) -> HttpRequest {
    let mut request = HttpRequest::get(url);
    request.method = method;
    request.body_source = Some(body);
    request.timeout_ms = DEADLINE_MS;
    request
}

fn get(url: &str) -> HttpRequest {
    request(url, HttpMethod::Get, HttpBodySource::Empty)
}

/// Longer than the 65,535 bytes a client may send before the server asks for more.
fn long_body() -> Vec<u8> {
    (0..100_000u32).map(|i| (i % 251) as u8).collect()
}

/// Reads until the next request arrives and returns the number of its stream.
fn next_request(connection: &mut Connection) -> u32 {
    loop {
        let (kind, flags, stream, _) = h2_read(connection).expect("a request");
        match kind {
            HEADERS => return stream,
            SETTINGS if flags & FLAG_END == 0 => h2_write(connection, SETTINGS, FLAG_END, 0, &[]),
            _ => {}
        }
    }
}

/// Asks for the rest of a request body and reads it to its end.
fn read_body(connection: &mut Connection, stream: u32) -> Vec<u8> {
    for window in [0, stream] {
        h2_write(connection, WINDOW_UPDATE, 0, window, &(1u32 << 20).to_be_bytes());
    }
    let mut body = Vec::new();
    loop {
        let (kind, flags, id, payload) = h2_read(connection).expect("the rest of the body");
        match kind {
            DATA if id == stream => {
                body.extend_from_slice(&payload);
                if flags & FLAG_END != 0 {
                    return body;
                }
            }
            SETTINGS if flags & FLAG_END == 0 => h2_write(connection, SETTINGS, FLAG_END, 0, &[]),
            _ => {}
        }
    }
}

fn answer(connection: &mut Connection, stream: u32, body: &[u8]) {
    h2_reply(connection, stream, &[(":status", "200")], body);
}

/// Says that the server will not process any stream after `last_stream`.
fn go_away(connection: &mut Connection, last_stream: u32) {
    let payload = [last_stream.to_be_bytes(), [0; 4]].concat();
    h2_write(connection, GOAWAY, 0, 0, &payload);
}

#[test]
fn clearing_the_pool_lets_running_requests_finish() {
    let (running, is_running) = mpsc::channel();
    let (cleared, is_cleared) = mpsc::channel::<()>();
    let origin = origin(move |accept| {
        let mut first = accept();
        let download = next_request(&mut first);
        let head = h2_enc(&[(":status", "200")]);
        h2_write(&mut first, HEADERS, FLAG_END_HEADERS, download, &head);
        h2_write(&mut first, DATA, 0, download, b"before, ");
        let upload = next_request(&mut first);
        running.send(()).unwrap();
        is_cleared.recv().unwrap();

        let body = read_body(&mut first, upload);
        answer(&mut first, upload, b"stored");
        h2_write(&mut first, DATA, FLAG_END, download, b"after");
        // Nothing is left to do, so the client says goodbye and closes the connection.
        let mut last_frame = None;
        while let Some((kind, ..)) = h2_read(&mut first) {
            last_frame = Some(kind);
        }

        let mut second = accept();
        let stream = next_request(&mut second);
        answer(&mut second, stream, b"on a new connection");
        (body, last_frame, second)
    });

    let mut download = origin.client.open_response_stream(&get(&origin.url)).unwrap();
    let upload = {
        let (client, url) = (origin.client.clone(), origin.url.clone());
        thread::spawn(move || {
            client.send(&request(&url, HttpMethod::Post, HttpBodySource::Bytes(long_body())))
        })
    };
    is_running.recv().unwrap();
    origin.client.clear_pool();
    cleared.send(()).unwrap();

    assert_eq!(upload.join().unwrap().unwrap().body, b"stored");
    let mut text = String::new();
    download.read_to_string(&mut text).unwrap();
    assert_eq!(text, "before, after");
    assert_eq!(origin.client.send(&get(&origin.url)).unwrap().body, b"on a new connection");
    let (body, last_frame, _) = origin.script.join().unwrap();
    assert_eq!((body, last_frame), (long_body(), Some(GOAWAY)));
    assert_eq!(origin.connections.load(Ordering::SeqCst), 2);
}

#[test]
fn a_request_the_server_did_not_process_is_sent_again_whatever_its_method() {
    let directory = std::env::temp_dir().join(format!("nv-http-refused-{}", std::process::id()));
    std::fs::write(&directory, long_body()).unwrap();
    let file = HttpBodySource::File {
        path: directory.to_string_lossy().into_owned(),
        offset: 0,
        length: None,
    };
    // The short body has left when the refusal arrives. The long one is still being sent.
    let bodies = [
        (HttpBodySource::Empty, Vec::new()),
        (HttpBodySource::Bytes(b"short".to_vec()), b"short".to_vec()),
        (HttpBodySource::Bytes(long_body()), long_body()),
        (file, long_body()),
    ];
    for on_used_connection in [false, true] {
        for resets_stream in [false, true] {
            for (source, expected) in &bodies {
                let has_body = !expected.is_empty();
                let origin = origin(move |accept| {
                    let mut first = accept();
                    if on_used_connection {
                        let stream = next_request(&mut first);
                        answer(&mut first, stream, b"ready");
                    }
                    let stream = next_request(&mut first);
                    if resets_stream {
                        h2_write(&mut first, RST_STREAM, 0, stream, &REFUSED_STREAM.to_be_bytes());
                    } else {
                        go_away(&mut first, stream.saturating_sub(2));
                    }
                    let mut second = accept();
                    let stream = next_request(&mut second);
                    let body = if has_body { read_body(&mut second, stream) } else { Vec::new() };
                    answer(&mut second, stream, b"stored");
                    (body, first, second)
                });
                if on_used_connection {
                    assert_eq!(origin.client.send(&get(&origin.url)).unwrap().body, b"ready");
                }
                let case = format!(
                    "used connection: {on_used_connection}, reset: {resets_stream}, {} bytes",
                    expected.len()
                );
                let post = request(&origin.url, HttpMethod::Post, source.clone());
                let response = origin.client.send(&post);
                assert_eq!(response.expect(&case).body, b"stored", "{case}");
                assert_eq!(&origin.script.join().unwrap().0, expected, "{case}");
                assert_eq!(origin.connections.load(Ordering::SeqCst), 2, "{case}");
            }
        }
    }
    std::fs::remove_file(&directory).unwrap();
}

#[test]
fn a_server_that_refuses_every_connection_is_not_asked_forever() {
    let origin = origin(|accept| {
        let mut open = Vec::new();
        loop {
            let mut connection = accept();
            next_request(&mut connection);
            go_away(&mut connection, 0);
            open.push(connection);
        }
    });
    let error = origin.client.send(&get(&origin.url)).unwrap_err();
    assert!(matches!(&error, HttpError::Io(text) if text.contains("GOAWAY")), "{error:?}");
    assert_eq!(origin.connections.load(Ordering::SeqCst), 3);
}

#[test]
fn a_pushed_body_is_not_sent_again() {
    let events = EventSinkGuard::install();
    let origin = origin(|accept| {
        let mut first = accept();
        next_request(&mut first);
        while h2_read(&mut first).expect("the body").0 != DATA {}
        go_away(&mut first, 0);
        // The bytes are gone, so another connection would carry an empty body.
        accept()
    });
    let mut engine = DirectHttpEngine::with_client(origin.client.clone());
    let push = request(&origin.url, HttpMethod::Post, HttpBodySource::Stream);
    let stream = engine.open_stream(0, push, 4096).unwrap();
    engine.write_stream_chunk(1, stream, b"pushed", true, |_| {});
    let status = events.capture.wait_closed(stream, Duration::from_millis(DEADLINE_MS.into()));
    assert!(status.is_some_and(|status| !status.is_ok()), "{status:?}");
    assert_eq!(origin.connections.load(Ordering::SeqCst), 1);
}

#[test]
fn a_connection_that_broke_is_replaced_only_when_repeating_the_request_is_safe() {
    for (method, is_repeated) in [
        (HttpMethod::Get, true),
        (HttpMethod::Put, true),
        (HttpMethod::Post, false),
    ] {
        let origin = origin(move |accept| {
            let mut first = accept();
            let stream = next_request(&mut first);
            answer(&mut first, stream, b"ready");
            next_request(&mut first);
            // Without a goodbye the client cannot know whether the server acted on the request.
            first.sock.shutdown(Shutdown::Both).unwrap();
            is_repeated.then(|| {
                let mut second = accept();
                let stream = next_request(&mut second);
                answer(&mut second, stream, b"repeated");
                second
            })
        });
        assert_eq!(origin.client.send(&get(&origin.url)).unwrap().body, b"ready");
        let response = origin.client.send(&request(&origin.url, method, HttpBodySource::Empty));
        if is_repeated {
            assert_eq!(response.unwrap().body, b"repeated", "{method:?}");
        } else {
            assert!(matches!(response, Err(HttpError::Io(_))), "{method:?}: {response:?}");
        }
        origin.script.join().unwrap();
        assert_eq!(origin.connections.load(Ordering::SeqCst), 1 + usize::from(is_repeated));
    }
}
