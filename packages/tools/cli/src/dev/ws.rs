//! Bi-directional WebSocket hub for `nv dev` (`NV_HOT_PATCH` v2 binary frames).
//!
//! Replaces the write-only `Vec<WebSocket>` in `dev.rs` so `nv dev` receives `ClientHello`,
//! `ReloadAck`, and clean disconnect events from `nativeview-skia-shell` and `hosts/web-shell` without
//! blocking broadcasts or accumulating dead sockets.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{bounded, Sender, TrySendError};
use nativeview_engine::HotPatchMsg;
use tungstenite::Message;

use super::tty::DevLogSink;

const PEER_OUTBOUND_CAP: usize = 64;

struct PeerSlot {
    tx: Sender<Vec<u8>>,
    is_web: bool,
}

type PeerMap = Arc<Mutex<HashMap<u64, PeerSlot>>>;

/// Events delivered from the WebSocket hub to the `nv dev` coordinator.
#[derive(Debug, Clone)]
pub(crate) enum WsHubEvent {
    Connected {
        peer_id: u64,
    },
    Hello {
        peer_id: u64,
        client_kind: String,
        bundle_hash: String,
        reloaded_generation: u64,
    },
    ReloadAck {
        peer_id: u64,
        generation: u64,
        ok: bool,
        applied: bool,
        applied_ms: u64,
        detail: String,
    },
    DebugResponse {
        req_id: u64,
        payload: Vec<u8>,
    },
    Disconnected {
        peer_id: u64,
    },
}

/// Bi-directional WebSocket server hub for `nv dev`.
pub(crate) struct DevWsHub {
    local_addr: SocketAddr,
    peers: PeerMap,
    stop: Arc<AtomicBool>,
    dev_log: Option<Arc<DevLogSink>>,
}

impl DevWsHub {
    /// Binds `bind_addr` (`port = 0` chooses an ephemeral port) and spawns a zero-poll blocking accept loop.
    #[cfg(test)]
    pub(crate) fn bind(bind_addr: &str, event_tx: Sender<WsHubEvent>) -> Result<Self, String> {
        Self::bind_with_log(bind_addr, event_tx, None)
    }

    /// Binds `bind_addr` with an optional [`DevLogSink`] so broadcast errors route to the active
    /// daemon log sink instead of leaking onto an interactive TUI terminal.
    pub(crate) fn bind_with_log(
        bind_addr: &str,
        event_tx: Sender<WsHubEvent>,
        dev_log: Option<Arc<DevLogSink>>,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind(bind_addr)
            .map_err(|e| format!("failed to bind hot-reload WS {bind_addr}: {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("failed to read hot-reload WS local_addr: {e}"))?;

        let peers: PeerMap = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let peers_accept = Arc::clone(&peers);
        let stop_accept = Arc::clone(&stop);
        let next_peer_id = Arc::new(AtomicU64::new(1));

        let _ = std::thread::Builder::new()
            .name("nv-dev-ws-accept".to_owned())
            .spawn(move || {
                while !stop_accept.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if stop_accept.load(Ordering::Acquire) {
                                break;
                            }
                            let peer_id = next_peer_id.fetch_add(1, Ordering::Relaxed);
                            let peers_ref = Arc::clone(&peers_accept);
                            let stop_ref = Arc::clone(&stop_accept);
                            let ev_tx = event_tx.clone();
                            let _ = std::thread::Builder::new()
                                .name(format!("nv-dev-ws-peer-{peer_id}"))
                                .spawn(move || {
                                    run_ws_peer(peer_id, stream, peers_ref, stop_ref, ev_tx);
                                });
                        }
                        Err(_) => {
                            if stop_accept.load(Ordering::Acquire) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                }
            });

        Ok(Self {
            local_addr,
            peers,
            stop,
            dev_log,
        })
    }

    pub(crate) fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Broadcasts `msg` to connected peers, optionally skipping `web` peers (e.g. when a WASM
    /// rebuild failed). Wedged/full peers are evicted so `wait` fails fast rather than hanging.
    pub(crate) fn broadcast_filtered(&self, msg: &HotPatchMsg, skip_web: bool) -> usize {
        let bytes = match msg.to_bytes() {
            Ok(b) => b,
            Err(err) => {
                let line = format!("[dev] failed to encode HotPatchMsg: {err}");
                if let Some(ref log) = self.dev_log {
                    log.error(&line);
                } else {
                    eprintln!("{line}");
                }
                return 0;
            }
        };
        let mut guard = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        let mut delivered = 0usize;
        guard.retain(|_, slot| {
            if skip_web && slot.is_web {
                return true;
            }
            match slot.tx.try_send(bytes.clone()) {
                Ok(()) => {
                    delivered += 1;
                    true
                }
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
            }
        });
        delivered
    }

    /// Broadcasts one encoded `HotPatchMsg` to all connected peers, returning how many received it.
    pub(crate) fn broadcast(&self, msg: &HotPatchMsg) -> usize {
        self.broadcast_filtered(msg, false)
    }

    /// Sends one encoded `HotPatchMsg` directly to a single connected peer `peer_id`.
    pub(crate) fn send_to_peer(&self, peer_id: u64, msg: &HotPatchMsg) -> Result<(), String> {
        let bytes = msg
            .to_bytes()
            .map_err(|e| format!("failed to encode HotPatchMsg: {e}"))?;
        let mut guard = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(slot) = guard.get(&peer_id) else {
            return Err(format!("peer ws-{peer_id} is not connected"));
        };
        match slot.tx.try_send(bytes) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                guard.remove(&peer_id);
                Err(format!("peer ws-{peer_id} outbound queue is full"))
            }
            Err(TrySendError::Disconnected(_)) => {
                guard.remove(&peer_id);
                Err(format!("peer ws-{peer_id} disconnected"))
            }
        }
    }
}

impl Drop for DevWsHub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let wake_addr = if self.local_addr.ip().is_unspecified() {
            SocketAddr::new(
                if self.local_addr.is_ipv6() {
                    std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
                } else {
                    std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
                },
                self.local_addr.port(),
            )
        } else {
            self.local_addr
        };
        let _ = TcpStream::connect_timeout(&wake_addr, Duration::from_millis(50));
    }
}

fn run_ws_peer(
    peer_id: u64,
    stream: TcpStream,
    peers: PeerMap,
    stop: Arc<AtomicBool>,
    event_tx: Sender<WsHubEvent>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let Ok(mut ws) = tungstenite::accept(stream) else {
        return;
    };
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(5)));

    let (out_tx, out_rx) = bounded::<Vec<u8>>(PEER_OUTBOUND_CAP);
    peers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(peer_id, PeerSlot { tx: out_tx, is_web: false });
    let _ = event_tx.send(WsHubEvent::Connected { peer_id });

    // Send initial connection banner to preserve existing client HUD UX.
    let status = HotPatchMsg::DevStatus {
        message: "Hot reload: connected".into(),
        latency_ms: 0,
    };
    if let Ok(bytes) = status.to_bytes() {
        let _ = ws.send(Message::Binary(bytes.into()));
    }

    while !stop.load(Ordering::Acquire) {
        loop {
            match out_rx.try_recv() {
                Ok(payload) => {
                    if ws.send(Message::Binary(payload.into())).is_err() {
                        cleanup_peer(peer_id, &peers, &event_tx);
                        return;
                    }
                }
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    cleanup_peer(peer_id, &peers, &event_tx);
                    return;
                }
            }
        }
        match ws.read() {
            Ok(Message::Binary(bytes)) => {
                if let Ok(msg) = HotPatchMsg::from_bytes(&bytes) {
                    match msg {
                        HotPatchMsg::ClientHello {
                            client_kind,
                            bundle_hash,
                            reloaded_generation,
                        } => {
                            if client_kind == "web"
                                && let Some(slot) = peers.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&peer_id)
                            {
                                slot.is_web = true;
                            }
                            let _ = event_tx.send(WsHubEvent::Hello {
                                peer_id,
                                client_kind,
                                bundle_hash,
                                reloaded_generation,
                            });
                        }
                        HotPatchMsg::ReloadAck {
                            generation,
                            ok,
                            applied,
                            applied_ms,
                            detail,
                        } => {
                            let _ = event_tx.send(WsHubEvent::ReloadAck {
                                peer_id,
                                generation,
                                ok,
                                applied,
                                applied_ms,
                                detail,
                            });
                        }
                        HotPatchMsg::DebugResponse { req_id, payload } => {
                            let _ = event_tx.send(WsHubEvent::DebugResponse { req_id, payload });
                        }
                        _ => {}
                    }
                }
            }
            Ok(Message::Ping(p)) => {
                if ws.send(Message::Pong(p)).is_err() {
                    break;
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(ref err))
                if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(_) => break,
        }
    }

    let _ = ws.close(None);
    cleanup_peer(peer_id, &peers, &event_tx);
}

fn cleanup_peer(peer_id: u64, peers: &PeerMap, event_tx: &Sender<WsHubEvent>) {
    peers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&peer_id);
    let _ = event_tx.send(WsHubEvent::Disconnected { peer_id });
}
