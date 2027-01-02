//! Loopback-only, bounded-frame TCP JSON-lines server and client for
//! `nv test --driver socket:<host:port>`.

use nativeview_abi::ColorScheme;
use std::any::Any;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::HostDriver;
use crate::suite::{
    DriverConfig, SuiteSummary, TestCaseOutcome, TestStatus, format_viewport,
    matches_filter, parse_viewport,
};

use super::{DriverRequest, DriverResponse, DriverSession, ScriptedCase};

/// Maximum size in bytes of a single newline-delimited JSON protocol frame (4 MiB).
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

const DEFAULT_SERVER_IO_TIMEOUT: Duration = Duration::from_secs(30);

/// Registered Rust test case served over [`DriverServer`].
pub type BoxedDriverTest = Box<dyn Fn(DriverConfig) -> Result<(), String> + Send + Sync>;

/// Loopback-only TCP server exposing a live [`DriverSession`] and/or registered Rust UI test cases
/// to `nv test --driver socket:<host:port>`.
pub struct DriverServer {
    listener: TcpListener,
    config: DriverConfig,
    io_timeout: Duration,
    cases: Vec<(String, BoxedDriverTest)>,
}

impl DriverServer {
    /// Binds a new loopback-only TCP server (pass `"127.0.0.1:0"` or `"[::1]:0"` for an ephemeral
    /// port). Any non-loopback address is rejected before binding.
    pub fn bind(addr: impl ToSocketAddrs, config: DriverConfig) -> Result<Self, String> {
        let addrs = resolve_loopback_addrs(addr, "test-driver server")?;
        let listener = TcpListener::bind(addrs.as_slice())
            .map_err(|e| format!("failed to bind test-driver socket: {e}"))?;
        Ok(Self {
            listener,
            config,
            io_timeout: DEFAULT_SERVER_IO_TIMEOUT,
            cases: Vec::new(),
        })
    }

    /// Overrides the per-connection socket read and write timeout used by [`Self::serve_one`].
    #[must_use]
    pub fn with_io_timeout(mut self, timeout: Duration) -> Self {
        self.io_timeout = timeout.max(Duration::from_millis(1));
        self
    }

    /// Registers a named UI test case that receives the active [`DriverConfig`].
    pub fn register<F>(&mut self, name: impl Into<String>, test_fn: F)
    where
        F: Fn(DriverConfig) -> Result<(), String> + Send + Sync + 'static,
    {
        self.cases.push((name.into(), Box::new(test_fn)));
    }

    /// Returns the bound local socket address.
    pub fn local_addr(&self) -> Result<SocketAddr, String> {
        self.listener
            .local_addr()
            .map_err(|e| format!("failed to read test-driver socket addr: {e}"))
    }

    /// Accepts and serves one client connection using registered cases (and an optional persistent
    /// `DriverSession` for direct `Step` / `RunCase` requests).
    pub fn serve_one<H: HostDriver>(
        &self,
        mut session: Option<&mut DriverSession<H>>,
    ) -> Result<(), String> {
        let (stream, _) = self
            .listener
            .accept()
            .map_err(|e| format!("test-driver accept failed: {e}"))?;
        stream
            .set_read_timeout(Some(self.io_timeout))
            .map_err(|e| format!("test-driver set_read_timeout failed: {e}"))?;
        stream
            .set_write_timeout(Some(self.io_timeout))
            .map_err(|e| format!("test-driver set_write_timeout failed: {e}"))?;
        let reader_stream = stream
            .try_clone()
            .map_err(|e| format!("test-driver stream clone failed: {e}"))?;
        let mut reader = BufReader::new(reader_stream);
        let mut writer = stream;
        let mut buf = Vec::new();

        loop {
            match read_bounded_line(&mut reader, &mut buf, MAX_FRAME_BYTES)? {
                FrameRead::Eof => break,
                FrameRead::Oversized => {
                    let _ = write_json_line(
                        &mut writer,
                        &DriverResponse::Error {
                            message: format!(
                                "driver request frame exceeded {MAX_FRAME_BYTES} byte limit"
                            ),
                        },
                    );
                    let _ = writer.shutdown(Shutdown::Write);
                    // Briefly drain buffered unread request bytes so TCP does not emit an RST
                    // that wipes out the queued Error response before the client reads it.
                    let _ = reader
                        .get_ref()
                        .set_read_timeout(Some(Duration::from_millis(50)));
                    let mut discard = [0u8; 4096];
                    let mut drained = 0usize;
                    while drained < 256 * 1024 {
                        match reader.read(&mut discard) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => drained += n,
                        }
                    }
                    break;
                }
                FrameRead::InvalidUtf8 => {
                    write_json_line(
                        &mut writer,
                        &DriverResponse::Error {
                            message: "driver request frame is not valid UTF-8".to_owned(),
                        },
                    )?;
                    continue;
                }
                FrameRead::Line(line) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let req: DriverRequest = match serde_json::from_str(trimmed) {
                        Ok(r) => r,
                        Err(err) => {
                            write_json_line(
                                &mut writer,
                                &DriverResponse::Error {
                                    message: format!("invalid driver request JSON: {err}"),
                                },
                            )?;
                            continue;
                        }
                    };
                    let should_close = matches!(req, DriverRequest::Close);
                    let resp = self.handle_request(req, session.as_deref_mut());
                    write_json_line(&mut writer, &resp)?;
                    if should_close {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn handle_request<H: HostDriver>(
        &self,
        req: DriverRequest,
        session: Option<&mut DriverSession<H>>,
    ) -> DriverResponse {
        match req {
            DriverRequest::Ping => DriverResponse::Pong {
                viewport: format_viewport(self.config.viewport),
                polarity: self.config.polarity,
            },
            DriverRequest::List => DriverResponse::List {
                tests: self.cases.iter().map(|(name, _)| name.clone()).collect(),
            },
            DriverRequest::RunSuite {
                filter,
                viewport,
                polarity,
            } => {
                let mut cfg = self.config;
                if let Some(raw_vp) = viewport {
                    match parse_viewport(&raw_vp) {
                        Ok(vp) => cfg.viewport = vp,
                        Err(message) => return DriverResponse::Error { message },
                    }
                }
                if let Some(pol) = polarity {
                    cfg.polarity = pol;
                }
                let start = Instant::now();
                let mut outcomes = Vec::new();
                for (name, func) in &self.cases {
                    if !matches_filter(name, filter.as_deref()) {
                        continue;
                    }
                    let case_start = Instant::now();
                    let run_res = catch_unwind(AssertUnwindSafe(|| func(cfg)));
                    let duration_ms =
                        u64::try_from(case_start.elapsed().as_millis()).unwrap_or(u64::MAX);
                    match run_res {
                        Ok(Ok(())) => outcomes.push(TestCaseOutcome {
                            name: name.clone(),
                            status: TestStatus::Passed,
                            duration_ms,
                            message: None,
                        }),
                        Ok(Err(msg)) => outcomes.push(TestCaseOutcome {
                            name: name.clone(),
                            status: TestStatus::Failed,
                            duration_ms,
                            message: Some(msg),
                        }),
                        Err(payload) => outcomes.push(TestCaseOutcome {
                            name: name.clone(),
                            status: TestStatus::Failed,
                            duration_ms,
                            message: Some(format_panic_payload(payload)),
                        }),
                    }
                }
                let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                DriverResponse::Suite {
                    summary: SuiteSummary::from_outcomes(
                        "socket",
                        cfg.viewport,
                        cfg.polarity,
                        elapsed,
                        outcomes,
                    ),
                }
            }
            DriverRequest::Step { step } => match session {
                Some(sess) => DriverResponse::StepResult {
                    result: sess.execute(&step),
                },
                None => DriverResponse::Error {
                    message: "no interactive session attached to this test-driver server".to_owned(),
                },
            },
            DriverRequest::RunCase { case } => match session {
                Some(sess) => DriverResponse::CaseResult {
                    outcome: sess.run_case(&case),
                },
                None => DriverResponse::Error {
                    message: "no interactive session attached to this test-driver server".to_owned(),
                },
            },
            DriverRequest::Close => DriverResponse::Closed,
        }
    }
}

/// Client speaking the [`DriverRequest`] / [`DriverResponse`] JSON-lines protocol over loopback TCP.
pub struct DriverClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    read_buf: Vec<u8>,
}

impl DriverClient {
    /// Connects to a running loopback [`DriverServer`] with bounded connect, read, and write
    /// timeouts. Rejects any non-loopback address and tries every resolved loopback address so
    /// dual-stack `localhost` works whether the server listens on IPv4 or IPv6.
    pub fn connect(addr: &str, timeout: Duration) -> Result<Self, String> {
        let addrs = resolve_loopback_addrs(addr, "test-driver client")?;
        let mut last_err = None;
        let mut connected = None;
        for target in addrs {
            match TcpStream::connect_timeout(&target, timeout) {
                Ok(stream) => {
                    connected = Some(stream);
                    break;
                }
                Err(err) => {
                    last_err = Some(err);
                }
            }
        }
        let stream = connected.ok_or_else(|| match last_err {
            Some(err) => format!("failed to connect to test-driver at '{addr}': {err}"),
            None => format!("failed to connect to test-driver at '{addr}'"),
        })?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|e| format!("failed to configure test-driver read timeout: {e}"))?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(|e| format!("failed to configure test-driver write timeout: {e}"))?;
        let reader_stream = stream
            .try_clone()
            .map_err(|e| format!("failed to clone test-driver stream: {e}"))?;
        Ok(Self {
            reader: BufReader::new(reader_stream),
            writer: stream,
            read_buf: Vec::new(),
        })
    }

    /// Sends one [`DriverRequest`] and reads the bounded [`DriverResponse`] frame.
    pub fn call(&mut self, request: &DriverRequest) -> Result<DriverResponse, String> {
        write_json_line(&mut self.writer, request)?;
        match read_bounded_line(&mut self.reader, &mut self.read_buf, MAX_FRAME_BYTES)? {
            FrameRead::Eof => Err("test-driver server closed connection unexpectedly".to_owned()),
            FrameRead::Oversized => Err(format!(
                "test-driver response exceeded {MAX_FRAME_BYTES} byte limit"
            )),
            FrameRead::InvalidUtf8 => Err("test-driver response is not valid UTF-8".to_owned()),
            FrameRead::Line(line) => serde_json::from_str(line.trim())
                .map_err(|e| format!("invalid test-driver response JSON: {e}")),
        }
    }

    /// Lists test cases exposed by the remote server.
    pub fn list(&mut self) -> Result<Vec<String>, String> {
        match self.call(&DriverRequest::List)? {
            DriverResponse::List { tests } => Ok(tests),
            DriverResponse::Error { message } => Err(message),
            other => Err(format!("unexpected test-driver response to list: {other:?}")),
        }
    }

    /// Executes the server's registered test suite with optional filter, viewport, and polarity.
    pub fn run_suite(
        &mut self,
        filter: Option<String>,
        viewport: Option<String>,
        polarity: Option<ColorScheme>,
    ) -> Result<SuiteSummary, String> {
        match self.call(&DriverRequest::RunSuite {
            filter,
            viewport,
            polarity,
        })? {
            DriverResponse::Suite { summary } => Ok(summary),
            DriverResponse::Error { message } => Err(message),
            other => Err(format!(
                "unexpected test-driver response to run_suite: {other:?}"
            )),
        }
    }

    /// Executes one scripted test case against the server's live session.
    pub fn run_case(&mut self, case: ScriptedCase) -> Result<TestCaseOutcome, String> {
        match self.call(&DriverRequest::RunCase { case })? {
            DriverResponse::CaseResult { outcome } => Ok(outcome),
            DriverResponse::Error { message } => Err(message),
            other => Err(format!(
                "unexpected test-driver response to run_case: {other:?}"
            )),
        }
    }

    /// Gracefully closes the session.
    pub fn close(&mut self) {
        let _ = self.call(&DriverRequest::Close);
    }
}

enum FrameRead {
    Eof,
    Line(String),
    Oversized,
    InvalidUtf8,
}

fn resolve_loopback_addrs(addr: impl ToSocketAddrs, role: &str) -> Result<Vec<SocketAddr>, String> {
    let resolved: Vec<SocketAddr> = addr
        .to_socket_addrs()
        .map_err(|e| format!("invalid {role} socket address: {e}"))?
        .collect();
    if resolved.is_empty() {
        return Err(format!("could not resolve {role} socket address"));
    }
    for sa in &resolved {
        if !sa.ip().is_loopback() {
            return Err(format!(
                "{role} only allows loopback addresses; refused {sa}"
            ));
        }
    }
    Ok(resolved)
}

fn read_bounded_line(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> Result<FrameRead, String> {
    buf.clear();
    let limit = (max_bytes.saturating_add(1)) as u64;
    let read = reader
        .by_ref()
        .take(limit)
        .read_until(b'\n', buf)
        .map_err(|e| format!("test-driver read failed: {e}"))?;
    if read == 0 {
        return Ok(FrameRead::Eof);
    }
    if buf.len() > max_bytes {
        return Ok(FrameRead::Oversized);
    }
    match std::str::from_utf8(buf) {
        Ok(text) => Ok(FrameRead::Line(text.to_owned())),
        Err(_) => Ok(FrameRead::InvalidUtf8),
    }
}

fn format_panic_payload(payload: Box<dyn Any + Send>) -> String {
    match payload.downcast::<String>() {
        Ok(msg) => format!("test panicked: {msg}"),
        Err(payload) => match payload.downcast::<&'static str>() {
            Ok(msg) => format!("test panicked: {msg}"),
            Err(_) => "test panicked".to_owned(),
        },
    }
}

fn write_json_line<T: Serialize>(writer: &mut impl Write, payload: &T) -> Result<(), String> {
    let encoded = serde_json::to_string(payload)
        .map_err(|e| format!("failed to encode driver message: {e}"))?;
    writer
        .write_all(encoded.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush())
        .map_err(|e| format!("failed to write driver message: {e}"))
}
