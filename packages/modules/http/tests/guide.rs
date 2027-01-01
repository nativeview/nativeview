//! The code of the module guide (`docs/*.mdx`), run against a loopback server.
#![cfg(test)]
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nativeview_http::{DirectHttpEngine, HttpClient, HttpHybrid, HttpSsrfPolicy, SsrfPolicy};
use nativeview_test_support::loader_common::TempDirGuard;

static NOTES_ARRIVED: AtomicBool = AtomicBool::new(false);
const FILE_LEN: usize = 200_000;

mod quickstart {
    // #region quickstart
    use nativeview_http::{HttpClient, HttpError, HttpHeader, HttpRequest};

    pub fn load_profile(http: &HttpClient, url: &str) -> Result<String, HttpError> {
        let mut request = HttpRequest::get(url);
        request.headers.push(HttpHeader {
            name: "Accept".into(),
            value: "application/json".into(),
        });
        request.follow_redirects = true;
        request.timeout_ms = 5_000;

        let response = http.send(&request)?;
        Ok(String::from_utf8_lossy(&response.body).into_owned())
    }
    // #endregion quickstart
}

mod read_stream {
    // #region read-stream
    use nativeview_http::{HttpClient, HttpError, HttpRequest};

    pub fn read_log(
        http: &HttpClient,
        url: &str,
        mut show: impl FnMut(&[u8]),
    ) -> Result<(), HttpError> {
        let mut stream = http.open_response_stream(&HttpRequest::get(url))?;
        let mut buffer = [0; 16 * 1024];
        loop {
            match stream.read_chunk(&mut buffer)? {
                0 => return Ok(()),
                len => show(&buffer[..len]),
            }
        }
    }
    // #endregion read-stream
}

mod server_sent_events {
    // #region server-sent-events
    use nativeview_http::{HttpClient, HttpError, HttpRequest, SseStream};

    pub fn follow_build(
        http: &HttpClient,
        url: &str,
        mut show: impl FnMut(&str),
    ) -> Result<(), HttpError> {
        let mut events = SseStream::new(http.open_response_stream(&HttpRequest::get(url))?);
        while let Some(event) = events.next_event()? {
            show(&event.data);
        }
        Ok(())
    }
    // #endregion server-sent-events
}

mod push_body {
    // #region push-body
    use std::sync::mpsc;

    use nativeview_abi::NvModStatus;
    use nativeview_http::{DirectHttpEngine, HttpBodySource, HttpHybrid, HttpRequest};

    pub fn send_notes(
        http: &mut DirectHttpEngine,
        url: &str,
        notes: &[&str],
    ) -> Result<(), NvModStatus> {
        let request = HttpRequest::post(url, Vec::new()).with_body_source(HttpBodySource::Stream);
        let stream = http.open_stream(0, request, 64 * 1024)?;
        for (index, note) in notes.iter().enumerate() {
            let is_last = index + 1 == notes.len();
            let (sent, wait) = mpsc::channel();
            http.write_stream_chunk(0, stream, note.as_bytes(), is_last, move |result| {
                let _ = sent.send(result);
            });
            // Returns once there is room for more, so a slow connection slows the loop down.
            wait.recv().unwrap_or(Err(NvModStatus::Cancelled))?;
        }
        Ok(())
    }
    // #endregion push-body
}

mod upload_file {
    // #region upload-file
    use nativeview_http::{HttpBodySource, HttpClient, HttpError, HttpRequest};

    pub fn upload_recording(http: &HttpClient, url: &str, path: &str) -> Result<u16, HttpError> {
        let recording = HttpBodySource::File {
            path: path.into(),
            offset: 0,
            length: None,
        };
        let request = HttpRequest::post(url, Vec::new()).with_body_source(recording);
        Ok(http.send(&request)?.status)
    }
    // #endregion upload-file
}

mod download {
    // #region download
    use nativeview_abi::NvModStatus;
    use nativeview_http::{
        DirectHttpEngine, DownloadRequest, HttpConflictPolicy, HttpHybrid, HttpMethod,
        HttpTransferMode, ResumeTransferRequest, TransferInfo,
    };

    pub fn start(
        http: &mut DirectHttpEngine,
        url: &str,
        path: &str,
    ) -> Result<String, NvModStatus> {
        http.start_download(
            0,
            DownloadRequest {
                transfer_id: None,
                url: url.into(),
                method: HttpMethod::Get,
                headers: Vec::new(),
                dest_path: path.into(),
                conflict_policy: HttpConflictPolicy::FailIfExists,
                expected_sha256: None,
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 0,
            },
        )
    }

    pub fn progress(http: &mut DirectHttpEngine, id: &str) -> Option<TransferInfo> {
        let transfers = http.list_transfers(0).ok()?;
        transfers.into_iter().find(|t| t.transfer_id == id)
    }

    /// `on_token` receives what `resume` needs; keep it for as long as the pause lasts.
    pub fn pause(
        http: &mut DirectHttpEngine,
        id: &str,
        on_token: impl FnOnce(Option<Vec<u8>>) + Send + 'static,
    ) {
        http.pause_transfer(0, id, move |result| on_token(result.ok().flatten()));
    }

    pub fn resume(
        http: &mut DirectHttpEngine,
        id: &str,
        resume_token: Vec<u8>,
    ) -> Result<String, NvModStatus> {
        http.resume_transfer(
            0,
            ResumeTransferRequest {
                transfer_id: Some(id.into()),
                resume_token,
                dest_path: None,
                conflict_policy: HttpConflictPolicy::FailIfExists,
                expected_sha256: None,
                headers: Vec::new(),
                mode: HttpTransferMode::Foreground,
                constraints: None,
                timeout_ms: 0,
            },
        )
    }
    // #endregion download
}

mod session {
    // #region session
    use nativeview_abi::NvModStatus;
    use nativeview_http::{
        DirectHttpEngine, HttpCacheConfig, HttpCachePolicy, HttpCookieConfig, HttpCookieMode,
        HttpHeader, HttpHybrid, HttpSessionConfig, default_session_config,
    };

    pub fn account_session() -> HttpSessionConfig {
        HttpSessionConfig {
            cookies: HttpCookieConfig {
                mode: HttpCookieMode::Ephemeral,
                storage_path: None,
            },
            cache: HttpCacheConfig {
                policy: HttpCachePolicy::UseProtocol,
                memory_capacity_bytes: 4 * 1024 * 1024,
                disk_capacity_bytes: 0,
                disk_path: None,
            },
            default_headers: vec![HttpHeader {
                name: "Accept-Language".into(),
                value: "en".into(),
            }],
            ..default_session_config()
        }
    }

    pub fn sign_out(http: &mut DirectHttpEngine, session: u64) -> Result<(), NvModStatus> {
        // Cancels what is running and forgets the session's cookies and cache.
        http.close_session(session)
    }
    // #endregion session
}

fn head(stream: &mut BufReader<TcpStream>) -> String {
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if stream.read_line(&mut head).unwrap_or(0) == 0 {
            break;
        }
    }
    head
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines()
        .filter_map(|line| line.split_once(": "))
        .find_map(|(n, v)| n.eq_ignore_ascii_case(name).then_some(v))
}

fn file() -> Vec<u8> {
    (0..FILE_LEN).map(|i| (i % 251) as u8).collect()
}

fn handle(stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream;
    let head = head(&mut reader);
    let mut reply = |status: &str, headers: &str, body: &[u8]| {
        write!(
            out,
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
            body.len()
        )?;
        out.write_all(body)
    };
    match head.split(' ').nth(1).unwrap_or_default() {
        "/profile" => reply(
            "200 OK",
            "",
            header(&head, "accept").unwrap_or("").as_bytes(),
        ),
        "/log" => reply("200 OK", "", &file()),
        "/events" => reply(
            "200 OK",
            "",
            b"data: queued\n\n: keep-alive\n\ndata: passed\n\n",
        ),
        "/recordings" => {
            let mut body = vec![0; header(&head, "content-length").unwrap().parse().unwrap()];
            reader.read_exact(&mut body)?;
            reply(
                if body == file() {
                    "201 Created"
                } else {
                    "400 Bad"
                },
                "",
                b"",
            )
        }
        "/notes" => {
            let mut body = String::new();
            while !body.ends_with("0\r\n\r\n") && reader.read_line(&mut body)? > 0 {}
            let notes: String = body.lines().skip(1).step_by(2).collect();
            assert_eq!(notes, "one two three");
            NOTES_ARRIVED.store(true, Ordering::Release);
            reply("204 No Content", "", b"")
        }
        "/map" => match header(&head, "range").and_then(|r| r.strip_prefix("bytes=")) {
            Some(range) => {
                let start: usize = range.trim_end_matches('-').parse().unwrap();
                let range = format!(
                    "Content-Range: bytes {start}-{}/{FILE_LEN}\r\n",
                    FILE_LEN - 1
                );
                reply(
                    "206 Partial Content",
                    &format!("ETag: \"1\"\r\n{range}"),
                    &file()[start..],
                )
            }
            None => {
                write!(
                    out,
                    "HTTP/1.1 200 OK\r\nETag: \"1\"\r\nContent-Length: {FILE_LEN}\r\n\r\n"
                )?;
                out.write_all(&file()[..FILE_LEN / 2])?;
                // Until the client pauses.
                reader.read(&mut [0]).map(drop)
            }
        },
        "/login" => reply("200 OK", "Set-Cookie: sid=1; Path=/\r\n", b""),
        _ => {
            let seen = |name| header(&head, name).unwrap_or("-").to_owned();
            let seen = format!("{} {}", seen("cookie"), seen("accept-language"));
            reply("200 OK", "", seen.as_bytes())
        }
    }
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || handle(stream));
        }
    });
    base
}

fn client() -> HttpClient {
    HttpClient::with_ssrf_policy(SsrfPolicy::AllowLoopback)
}

fn wait_until(mut done: impl FnMut() -> bool) {
    for _ in 0..2_000 {
        if done() {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out");
}

#[test]
fn requests_and_streams() {
    let (http, base) = (client(), serve());
    let profile = quickstart::load_profile(&http, &format!("{base}/profile")).unwrap();
    assert_eq!(profile, "application/json");

    let mut log: Vec<u8> = Vec::new();
    read_stream::read_log(&http, &format!("{base}/log"), |part| log.extend(part)).unwrap();
    assert_eq!(log, file());

    let mut states = Vec::new();
    server_sent_events::follow_build(&http, &format!("{base}/events"), |s| {
        states.push(s.to_owned())
    })
    .unwrap();
    assert_eq!(states, ["queued", "passed"]);

    let dir = TempDirGuard::new("http-guide-upload");
    let path = dir.path().join("recording");
    std::fs::write(&path, file()).unwrap();
    let url = format!("{base}/recordings");
    assert_eq!(
        upload_file::upload_recording(&http, &url, path.to_str().unwrap()),
        Ok(201)
    );
}

#[test]
fn a_pushed_body_arrives_in_order() {
    let mut http = DirectHttpEngine::with_client(client());
    let url = format!("{}/notes", serve());
    push_body::send_notes(&mut http, &url, &["one ", "two ", "three"]).unwrap();
    wait_until(|| NOTES_ARRIVED.load(Ordering::Acquire));
}

#[test]
fn a_download_pauses_and_resumes() {
    use nativeview_http::HttpTransferState::{Completed, Paused};

    let base = serve();
    let dir = TempDirGuard::new("http-guide-download");
    let path = dir.path().join("map.bin");
    let mut http = DirectHttpEngine::with_client(client());
    let id = download::start(&mut http, &format!("{base}/map"), path.to_str().unwrap()).unwrap();
    wait_until(|| download::progress(&mut http, &id).is_some_and(|t| t.bytes_transferred > 0));

    let (tx, rx) = mpsc::channel();
    download::pause(&mut http, &id, move |token| tx.send(token).unwrap());
    let token = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    assert_eq!(download::progress(&mut http, &id).unwrap().state, Paused);
    assert!(!path.exists());

    assert_eq!(
        download::resume(&mut http, &id, token).as_deref(),
        Ok(id.as_str())
    );
    wait_until(|| download::progress(&mut http, &id).is_some_and(|t| t.state == Completed));
    assert_eq!(std::fs::read(&path).unwrap(), file());
}

#[test]
fn a_session_keeps_its_cookies() {
    let base = serve();
    let mut http = DirectHttpEngine::with_client(client());
    let mut config = session::account_session();
    config.ssrf_policy = HttpSsrfPolicy::AllowLoopback;
    let session = http.create_session(config).unwrap();
    let (tx, rx) = mpsc::channel();
    let get = |http: &mut DirectHttpEngine, path: &str| {
        let tx = tx.clone();
        let req = nativeview_http::HttpRequest::get(format!("{base}{path}"));
        http.send_with_session(1, session, req, move |r| tx.send(r).unwrap());
        rx.recv_timeout(Duration::from_secs(10)).unwrap()
    };
    get(&mut http, "/login").unwrap();
    assert_eq!(get(&mut http, "/me").unwrap().body, b"sid=1 en");
    session::sign_out(&mut http, session).unwrap();
    assert!(get(&mut http, "/me").is_err());
}
