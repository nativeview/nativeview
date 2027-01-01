//! `HttpEngine::Platform` sessions over WinHTTP against loopback servers.
//!
//! Wine implements WinHTTP itself, so a pass there says nothing about Windows.
#![cfg(test)]
#![cfg(all(windows, feature = "native", feature = "https"))]
#![allow(clippy::unwrap_used, clippy::panic, clippy::disallowed_methods)]

mod requests;
mod streams;
#[path = "../support/mod.rs"]
mod support;
mod tls;
mod transfers;
mod tunnels;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use nativeview_abi::NvModStatus;
use nativeview_http::{
    AuthChallenge, AuthChallengeDecision, DirectHttpEngine, HttpAuthDecisionKind, HttpEngine,
    HttpHeader, HttpHybrid, HttpRequest, HttpResponse, HttpSessionConfig, HttpSsrfPolicy,
    default_session_config,
};

use support::EventSinkGuard;

const LONG: Duration = Duration::from_secs(20);

fn platform() -> HttpSessionConfig {
    HttpSessionConfig {
        engine: HttpEngine::Platform,
        ssrf_policy: HttpSsrfPolicy::AllowAll,
        ..default_session_config()
    }
}

/// An engine with one session on the platform's stack.
struct App {
    engine: DirectHttpEngine,
    session: u64,
    next_request: u64,
}

type Pending = Receiver<Result<HttpResponse, NvModStatus>>;

impl App {
    fn new() -> Self {
        Self::with(platform())
    }

    fn with(config: HttpSessionConfig) -> Self {
        let mut engine = DirectHttpEngine::new();
        let session = engine.create_session(config).unwrap();
        Self {
            engine,
            session,
            next_request: 1,
        }
    }

    fn start(&mut self, req: HttpRequest) -> (u64, Pending) {
        let (tx, rx) = channel();
        let id = self.next_request;
        self.next_request += 1;
        self.engine
            .send_with_session(id, self.session, req, move |result| {
                let _ = tx.send(result);
            });
        (id, rx)
    }

    fn send(&mut self, req: HttpRequest) -> Result<HttpResponse, NvModStatus> {
        self.start(req).1.recv_timeout(LONG).unwrap()
    }

    /// Sends `req` and answers every challenge with `decide`; returns the challenges as well.
    fn answer(
        &mut self,
        sink: &EventSinkGuard,
        req: HttpRequest,
        decide: impl Fn(&AuthChallenge) -> AuthChallengeDecision,
    ) -> (Result<HttpResponse, NvModStatus>, Vec<AuthChallenge>) {
        sink.capture.challenges.lock().unwrap().clear();
        let (_, pending) = self.start(req);
        let mut answered = 0;
        let result = loop {
            let next = sink
                .capture
                .challenges
                .lock()
                .unwrap()
                .get(answered)
                .cloned();
            if let Some(challenge) = next {
                answered += 1;
                let decision = decide(&challenge);
                self.engine
                    .respond_auth_challenge(challenge.challenge_id, decision)
                    .unwrap();
            }
            match pending.recv_timeout(Duration::from_millis(10)) {
                Ok(result) => break result,
                Err(RecvTimeoutError::Timeout) => {}
                Err(err) => panic!("{err}"),
            }
        };
        (result, sink.capture.challenges.lock().unwrap().clone())
    }

    fn get(&mut self, url: impl Into<String>) -> Result<HttpResponse, NvModStatus> {
        self.send(HttpRequest::get(url))
    }
}

fn login(user: &str, password: &str) -> AuthChallengeDecision {
    AuthChallengeDecision {
        decision: HttpAuthDecisionKind::UseCredential,
        username: Some(user.into()),
        password: Some(password.into()),
        client_identity: None,
    }
}

fn header(name: &str, value: &str) -> HttpHeader {
    HttpHeader {
        name: name.into(),
        value: value.into(),
    }
}

fn respond(stream: &mut impl Write, status: u16, headers: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{headers}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body).unwrap();
    stream.flush().unwrap();
}

/// Reads the body announced by `head`, removing chunk framing.
fn read_body(head: &str, stream: &mut impl Read) -> Vec<u8> {
    let lower = head.to_ascii_lowercase();
    if lower.contains("transfer-encoding: chunked") {
        let mut body = Vec::new();
        loop {
            let size = usize::from_str_radix(read_line(stream).trim(), 16).unwrap();
            let mut chunk = vec![0; size + 2];
            stream.read_exact(&mut chunk).unwrap();
            if size == 0 {
                return body;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    }
    let len = lower
        .split("\r\ncontent-length: ")
        .nth(1)
        .map_or(0, |rest| {
            rest.split("\r\n").next().unwrap().parse().unwrap()
        });
    let mut body = vec![0; len];
    stream.read_exact(&mut body).unwrap();
    body
}

fn read_line(stream: &mut impl Read) -> String {
    let mut line = Vec::new();
    let mut byte = [0];
    while !line.ends_with(b"\r\n") {
        stream.read_exact(&mut byte).unwrap();
        line.push(byte[0]);
    }
    String::from_utf8(line).unwrap()
}

/// Answers every request with its own head and body.
fn echo(head: &str, stream: &mut TcpStream) {
    let mut seen = head.as_bytes().to_vec();
    seen.extend(read_body(head, stream));
    respond(stream, 200, "", &seen);
}

/// Whether to leave a test out because Wine's own WinHTTP lacks what it needs.
fn wine_lacks(what: &str) -> bool {
    unsafe extern "system" {
        fn GetModuleHandleA(name: *const u8) -> *mut core::ffi::c_void;
        fn GetProcAddress(
            module: *mut core::ffi::c_void,
            name: *const u8,
        ) -> *const core::ffi::c_void;
    }
    // SAFETY: Both names are NUL-terminated, and `ntdll` is loaded in every process.
    let wine = unsafe {
        !GetProcAddress(
            GetModuleHandleA(c"ntdll.dll".as_ptr().cast()),
            c"wine_get_version".as_ptr().cast(),
        )
        .is_null()
    };
    if wine {
        eprintln!("not checked under Wine: {what}");
    }
    wine
}

const CANCELS_IO: &str = "closing a request ends its blocked socket call";

/// Waits until the peer hangs up.
fn wait_for_close(stream: &mut TcpStream) -> bool {
    stream.set_read_timeout(Some(LONG)).unwrap();
    let mut byte = [0];
    !matches!(stream.read(&mut byte), Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock)
}
