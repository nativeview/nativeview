//! Direct WebSocket [`DevToolsTransport`] speaking the existing `NV_HOT_PATCH` / `NV_DEVTOOLS`
//! binary wire protocol (`HotPatchMsg::DebugRequest` / `HotPatchMsg::DebugResponse`).

use std::cell::RefCell;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::time::{Duration, Instant};

use nativeview_abi::HotPatchMsg;
use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse, DevToolsTransport};

use super::super::{ConnectionStatus, RemoteConnectionInfo};
use super::codec::{
    MAX_WS_FRAME_BYTES, OP_BINARY, OP_CLOSE, OP_PONG, ParsedWsUrl, WsFragmentBuf, WsFrame,
    client_handshake, read_ws_frame, write_ws_frame,
};

/// Synchronous WebSocket transport connecting Detached DevTools directly to any running `nv debug`
/// WebSocket server over binary [`HotPatchMsg`] frames.
pub struct WsDevToolsTransport {
    url: String,
    stream: Option<TcpStream>,
    frags: WsFragmentBuf,
    timeout: Duration,
    next_req_id: u64,
    last_rtt_us: Option<u64>,
    last_error: Option<String>,
    pending_dev_statuses: Vec<String>,
}

impl WsDevToolsTransport {
    /// Connects to `ws_url` (`ws://host:port[/path]`), completes the RFC 6455 handshake, and sends
    /// `HotPatchMsg::ClientHello { client_kind: "devtools", .. }`.
    pub fn connect(ws_url: impl Into<String>, timeout: Duration) -> Result<Self, String> {
        let url = ws_url.into();
        let mut transport = Self {
            url: url.clone(),
            stream: None,
            frags: WsFragmentBuf::default(),
            timeout: timeout.clamp(Duration::from_millis(100), Duration::from_secs(30)),
            next_req_id: 1,
            last_rtt_us: None,
            last_error: None,
            pending_dev_statuses: Vec::new(),
        };
        transport.reconnect(Some(&url))?;
        Ok(transport)
    }

    /// Reconnects to `new_url` (or the current URL if `None`) with bounded `connect_timeout`.
    pub fn reconnect(&mut self, new_url: Option<&str>) -> Result<(), String> {
        if let Some(u) = new_url {
            self.url = u.trim().to_owned();
        }
        self.disconnect();
        let parsed = ParsedWsUrl::parse(&self.url)?;
        let addr_str = parsed.socket_addr_str();
        let addrs: Vec<_> = addr_str
            .to_socket_addrs()
            .map_err(|e| format!("failed to resolve `{addr_str}`: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("no socket addresses resolved for `{addr_str}`"));
        }

        let deadline = Instant::now() + self.timeout;
        let mut stream_opt: Option<TcpStream> = None;
        let mut last_err: Option<String> = None;
        for sock_addr in addrs {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                last_err = Some(format!("timed out connecting to `{}`", self.url));
                break;
            }
            match TcpStream::connect_timeout(&sock_addr, remaining) {
                Ok(s) => {
                    stream_opt = Some(s);
                    break;
                }
                Err(e) => last_err = Some(format!("failed to connect to `{sock_addr}`: {e}")),
            }
        }
        let mut stream = stream_opt.ok_or_else(|| {
            let msg = last_err.unwrap_or_else(|| format!("failed to connect to `{}`", self.url));
            self.last_error = Some(msg.clone());
            msg
        })?;

        let _ = stream.set_nodelay(true);
        let handshake_rem = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(50));
        let _ = stream.set_read_timeout(Some(handshake_rem));
        let _ = stream.set_write_timeout(Some(handshake_rem));

        if let Err(err) = client_handshake(&mut stream, &parsed) {
            self.last_error = Some(err.clone());
            return Err(err);
        }

        let hello = HotPatchMsg::ClientHello {
            client_kind: "devtools".to_owned(),
            bundle_hash: String::new(),
            reloaded_generation: 0,
        };
        let hello_bytes = hello
            .to_bytes()
            .map_err(|e| format!("failed to encode ClientHello: {e}"))?;
        if let Err(e) = write_ws_frame(&mut stream, OP_BINARY, &hello_bytes, true) {
            let msg = format!("failed to send ClientHello: {e}");
            self.last_error = Some(msg.clone());
            return Err(msg);
        }

        let _ = stream.set_read_timeout(Some(self.timeout));
        let _ = stream.set_write_timeout(Some(self.timeout));
        self.stream = Some(stream);
        self.frags.clear();
        self.last_error = None;
        Ok(())
    }

    /// Cleanly closes any open socket and clears stale latency/fragment state.
    pub fn disconnect(&mut self) {
        self.frags.clear();
        self.pending_dev_statuses.clear();
        self.last_rtt_us = None;
        if let Some(mut s) = self.stream.take() {
            let _ = write_ws_frame(&mut s, OP_CLOSE, &[], true);
        }
    }

    /// Drains any queued `HotPatchMsg::DevStatus` messages received from `nv dev`, peeking non-blocking
    /// before switching to a bounded blocking read so partial TCP segments can never desync the stream.
    pub fn drain_dev_statuses(&mut self) -> Vec<String> {
        for _ in 0..32 {
            let Some(stream) = self.stream.as_mut() else {
                break;
            };
            if stream.set_nonblocking(true).is_err() {
                break;
            }
            let mut probe = [0u8; 1];
            let peek = stream.peek(&mut probe);
            let _ = stream.set_nonblocking(false);
            match peek {
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    let _ = stream.set_read_timeout(Some(self.timeout));
                    break;
                }
                Ok(0) => {
                    let _ = self.fail_stream("WebSocket server closed connection".to_owned());
                    break;
                }
                Err(e) => {
                    let _ = self.fail_stream(format!("WebSocket peek failed: {e}"));
                    break;
                }
                Ok(_) => {
                    // A frame has begun. Its rest may take as long as an answer: giving up in the middle
                    // would lose the connection.
                    let _ = stream.set_read_timeout(Some(self.timeout));
                    let frame = read_ws_frame(stream, MAX_WS_FRAME_BYTES, false, &mut self.frags);
                    match frame {
                        Ok(WsFrame::Binary(bytes)) => {
                            if let Ok(HotPatchMsg::DevStatus { message, .. }) =
                                HotPatchMsg::from_bytes(&bytes)
                            {
                                self.pending_dev_statuses.push(message);
                            }
                        }
                        Ok(WsFrame::Ping(ping)) => {
                            let _ = write_ws_frame(stream, OP_PONG, &ping, true);
                        }
                        Ok(WsFrame::Pong(_)) | Ok(WsFrame::Text(_)) => {}
                        Ok(WsFrame::Close) => {
                            let _ =
                                self.fail_stream("WebSocket server closed connection".to_owned());
                            break;
                        }
                        Err(e) => {
                            let _ = self.fail_stream(format!("WebSocket drain failed: {e}"));
                            break;
                        }
                    }
                }
            }
        }
        std::mem::take(&mut self.pending_dev_statuses)
    }

    /// Drops a broken or timed-out TCP stream immediately so partial frames can never desync
    /// subsequent RPCs.
    fn fail_stream(&mut self, msg: String) -> String {
        self.stream = None;
        self.frags.clear();
        self.last_rtt_us = None;
        self.last_error = Some(msg.clone());
        msg
    }

    /// Returns the currently configured WebSocket endpoint URL.
    #[inline]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Returns the most recent measured round-trip latency in microseconds.
    #[inline]
    pub fn last_rtt_us(&self) -> Option<u64> {
        self.last_rtt_us
    }

    /// Returns a UI-ready [`RemoteConnectionInfo`] snapshot.
    pub fn connection_info(&self) -> RemoteConnectionInfo {
        let status = if self.stream.is_some() {
            ConnectionStatus::Connected
        } else {
            ConnectionStatus::Disconnected(
                self.last_error
                    .clone()
                    .unwrap_or_else(|| "disconnected".to_owned()),
            )
        };
        RemoteConnectionInfo {
            url: self.url.clone(),
            status,
            last_rtt_us: self.last_rtt_us,
            target_label: "ws".to_owned(),
        }
    }

    fn send_and_wait(&mut self, req_id: u64, raw_req: Vec<u8>) -> Result<Vec<u8>, String> {
        let wire = HotPatchMsg::DebugRequest {
            req_id,
            payload: raw_req,
        }
        .to_bytes()
        .map_err(|e| format!("encode HotPatchMsg::DebugRequest failed: {e}"))?;

        let started = Instant::now();
        let deadline = started + self.timeout;
        if self.stream.is_none() {
            return Err("WebSocket target is not connected".to_owned());
        }

        let write_res = match self.stream.as_mut() {
            Some(stream) => {
                let _ = stream.set_write_timeout(Some(self.timeout));
                write_ws_frame(stream, OP_BINARY, &wire, true)
            }
            None => return Err("WebSocket target is not connected".to_owned()),
        };
        if let Err(e) = write_res {
            return Err(self.fail_stream(format!("WebSocket write failed: {e}")));
        }

        loop {
            let now = Instant::now();
            if now >= deadline {
                let msg = format!(
                    "timed out waiting for DebugResponse #{req_id} from `{}`",
                    self.url
                );
                return Err(self.fail_stream(msg));
            }
            let remaining = deadline.saturating_duration_since(now);
            let frame_res = match self.stream.as_mut() {
                Some(stream) => {
                    let _ = stream.set_read_timeout(Some(remaining));
                    read_ws_frame(stream, MAX_WS_FRAME_BYTES, false, &mut self.frags)
                }
                None => return Err("WebSocket target is not connected".to_owned()),
            };

            match frame_res {
                Ok(WsFrame::Binary(bytes)) => match HotPatchMsg::from_bytes(&bytes) {
                    Ok(HotPatchMsg::DebugResponse {
                        req_id: resp_id,
                        payload,
                    }) if resp_id == req_id => {
                        self.last_rtt_us = Some(started.elapsed().as_micros() as u64);
                        return Ok(payload);
                    }
                    Ok(HotPatchMsg::DevStatus { message, .. }) => {
                        self.pending_dev_statuses.push(message);
                    }
                    _ => {}
                },
                Ok(WsFrame::Ping(ping)) => {
                    let pong_res = match self.stream.as_mut() {
                        Some(stream) => write_ws_frame(stream, OP_PONG, &ping, true),
                        None => return Err("WebSocket target is not connected".to_owned()),
                    };
                    if let Err(e) = pong_res {
                        return Err(self.fail_stream(format!("WebSocket pong failed: {e}")));
                    }
                }
                Ok(WsFrame::Pong(_)) | Ok(WsFrame::Text(_)) => {}
                Ok(WsFrame::Close) => {
                    return Err(self.fail_stream("WebSocket server closed connection".to_owned()));
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                    let msg = format!(
                        "timed out waiting for DebugResponse #{req_id} from `{}`",
                        self.url
                    );
                    return Err(self.fail_stream(msg));
                }
                Err(e) => {
                    return Err(self.fail_stream(format!("WebSocket read failed: {e}")));
                }
            }
        }
    }
}

impl DevToolsTransport for WsDevToolsTransport {
    fn send(&mut self, request: &DevToolsRequest) -> DevToolsResponse {
        let raw_req = match request.to_bytes() {
            Ok(b) => b,
            Err(e) => {
                return DevToolsResponse::Error {
                    code: 400,
                    message: format!("encode request failed: {e}"),
                };
            }
        };
        let req_id = self.next_req_id;
        self.next_req_id = self.next_req_id.wrapping_add(1).max(1);

        match self.send_and_wait(req_id, raw_req) {
            Ok(raw_resp) => {
                self.last_error = None;
                if raw_resp.is_empty() {
                    DevToolsResponse::Error {
                        code: 501,
                        message: "remote host does not have the `devtools` feature enabled"
                            .to_owned(),
                    }
                } else {
                    DevToolsResponse::from_bytes(&raw_resp).unwrap_or_else(|e| {
                        DevToolsResponse::Error {
                            code: 500,
                            message: format!("decode response failed: {e}"),
                        }
                    })
                }
            }
            Err(msg) => DevToolsResponse::Error {
                code: 503,
                message: msg,
            },
        }
    }
}

impl Drop for WsDevToolsTransport {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Shared handle to a [`WsDevToolsTransport`] that implements [`DevToolsTransport`] and also
/// produces a live reconnect callback for [`crate::DevToolsCallbacks::on_reconnect`].
#[derive(Clone)]
pub struct SharedWsTransport {
    inner: Rc<RefCell<WsDevToolsTransport>>,
}

impl SharedWsTransport {
    /// Connects to `ws_url` and returns a shared handle.
    pub fn connect(ws_url: impl Into<String>, timeout: Duration) -> Result<Self, String> {
        Ok(Self {
            inner: Rc::new(RefCell::new(WsDevToolsTransport::connect(ws_url, timeout)?)),
        })
    }

    /// Returns current [`RemoteConnectionInfo`] from the underlying WebSocket transport without
    /// panicking if the transport is mid-RPC.
    pub fn connection_info(&self) -> RemoteConnectionInfo {
        match self.inner.try_borrow() {
            Ok(guard) => guard.connection_info(),
            Err(_) => RemoteConnectionInfo {
                url: String::new(),
                status: ConnectionStatus::Connecting,
                last_rtt_us: None,
                target_label: "ws".to_owned(),
            },
        }
    }

    /// Reconnects to `url` and returns the updated [`RemoteConnectionInfo`].
    pub fn reconnect(&self, url: &str) -> Result<RemoteConnectionInfo, String> {
        let mut guard = self
            .inner
            .try_borrow_mut()
            .map_err(|_| "WebSocket transport busy".to_owned())?;
        guard.reconnect(Some(url))?;
        Ok(guard.connection_info())
    }

    /// Builds a [`super::ReconnectFn`] callback wired to this transport.
    pub fn reconnect_callback(&self) -> super::super::ReconnectFn {
        let cloned = self.clone();
        Rc::new(move |url: &str| cloned.reconnect(url))
    }

    /// Drains queued `HotPatchMsg::DevStatus` messages without panicking if an RPC is in flight.
    pub fn drain_dev_statuses(&self) -> Vec<String> {
        match self.inner.try_borrow_mut() {
            Ok(mut guard) => guard.drain_dev_statuses(),
            Err(_) => Vec::new(),
        }
    }

    /// Builds a poller callback forwarding `HotPatchMsg::DevStatus` frames into DevTools state.
    pub fn dev_status_poller(&self) -> Rc<dyn Fn() -> Vec<String>> {
        let cloned = self.clone();
        Rc::new(move || cloned.drain_dev_statuses())
    }

    /// Converts this handle into a boxed [`crate::SharedTransport`].
    pub fn into_shared_transport(self) -> crate::SharedTransport {
        self.inner
    }
}
