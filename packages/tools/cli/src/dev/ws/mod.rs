//! Bi-directional WebSocket hub for `nv dev` (`NV_HOT_PATCH` binary frames).
//!
//! Replaces the write-only `Vec<WebSocket>` in `dev.rs` so `nv dev` receives `ClientHello`,
//! `ReloadAck`, and clean disconnect events from `nativeview-skia-shell` and `hosts/web-shell` without
//! blocking broadcasts or accumulating dead sockets.

mod access;
mod shown;

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crossbeam_channel::{bounded, Sender, TrySendError};
use nativeview_engine::HotPatchMsg;
use tungstenite::Message;

use super::tty::DevLogSink;
use access::Access;
use shown::{Answer, Shown};

const PEER_OUTBOUND_CAP: usize = 64;

/// Per-`bundle_hash` Tier-2 reload template used by [`DevWsHub::broadcast_dylib_reload`] to send
/// each web tab the exact [`PlaceRemap`](nativeview_abi::PlaceRemap) matching the WASM bundle it
/// actually booted (`ClientHello.bundle_hash`) paired with that tab's running generation.
#[derive(Debug, Clone)]
pub(crate) struct WebDylibReload {
    pub generation: u64,
    pub dylib_path: String,
    pub build_ms: u64,
    pub remaps_by_hash: HashMap<String, Vec<u8>>,
}

impl WebDylibReload {
    fn encode_for_peer(&self, bundle_hash: &str, running_gen: u64) -> Option<Vec<u8>> {
        let (base_generation, place_remap) = if !bundle_hash.is_empty()
            && let Some(remap) = self.remaps_by_hash.get(bundle_hash)
        {
            (running_gen.max(1), remap.clone())
        } else {
            // Unknown/absent bundle hash -> fail safe (base_generation=0, empty remap).
            (0, Vec::new())
        };
        HotPatchMsg::DylibReload {
            generation: self.generation,
            base_generation,
            dylib_path: self.dylib_path.clone(),
            build_ms: self.build_ms,
            place_remap,
        }
        .to_bytes()
        .ok()
    }
}

enum HeldFrame {
    /// Delivered only when the peer turns out to be a native host (`is_web == false`).
    NativeOnly(Vec<u8>),
    /// Split Tier-2 reload carrying the pre-encoded native payload and per-`bundle_hash` web remaps.
    DylibReloadSplit { native: Vec<u8>, web: WebDylibReload },
}

struct PeerSlot {
    tx: Sender<Vec<u8>>,
    /// `None` until the host says what it is.
    is_web: Option<bool>,
    /// `true` when this peer identified as an external `"devtools"` observer client.
    is_devtools: bool,
    /// Content hash of the bundle running on this peer (from `ClientHello`).
    bundle_hash: String,
    /// Running build generation of this peer (`reloaded_generation.max(1)` from `ClientHello`).
    running_gen: u64,
    /// Frames held until `ClientHello` reveals whether this peer is native or web.
    held: Vec<HeldFrame>,
}

/// Everything the hosts have in common. What is sent to all of them and what a new one is told happens
/// under one lock, so each host gets all messages in their order.
#[derive(Default)]
struct Hosts {
    peers: HashMap<u64, PeerSlot>,
    shown: Shown,
}

#[derive(Clone, Default)]
struct SharedHosts(Arc<Mutex<Hosts>>);

impl SharedHosts {
    fn lock(&self) -> MutexGuard<'_, Hosts> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Hosts {
    /// Tells a host that says what it is what the others show, and delivers any frames held
    /// while awaiting `ClientHello` using its reported `bundle_hash` and `reloaded_generation`.
    fn welcome(&mut self, peer_id: u64, client_kind: &str, bundle_hash: &str, reloaded_generation: u64) {
        let Some(peer) = self.peers.get_mut(&peer_id) else { return };
        if client_kind == "devtools" {
            peer.is_devtools = true;
            peer.is_web = Some(false);
            peer.held.clear();
            return;
        }
        let is_web = client_kind == "web";
        peer.is_web = Some(is_web);
        peer.bundle_hash = bundle_hash.to_owned();
        peer.running_gen = reloaded_generation.max(1);
        for frame in core::mem::take(&mut peer.held) {
            match frame {
                HeldFrame::NativeOnly(bytes) if !is_web => {
                    let _ = peer.tx.try_send(bytes);
                }
                HeldFrame::NativeOnly(_) => {}
                HeldFrame::DylibReloadSplit { native, web } => {
                    if !is_web {
                        let _ = peer.tx.try_send(native);
                    } else if let Some(bytes) = web.encode_for_peer(&peer.bundle_hash, peer.running_gen) {
                        let _ = peer.tx.try_send(bytes);
                    }
                }
            }
        }
        if let Some(edits) = self.shown.for_new_host(is_web)
            && let Ok(bytes) = edits.to_bytes()
        {
            let _ = peer.tx.try_send(bytes);
        }
    }

    /// Sends `native_bytes` to native peers, per-`bundle_hash` `DylibReload` to web peers, and
    /// buffers both for peers that have not yet identified themselves via `ClientHello`.
    fn send_dylib_reload_split(&mut self, native_bytes: &[u8], web: WebDylibReload) -> usize {
        let mut delivered = 0;
        self.peers.retain(|_, peer| {
            if peer.is_devtools {
                return true;
            }
            match peer.is_web {
            Some(false) => {
                let sent = peer.tx.try_send(native_bytes.to_vec()).is_ok();
                delivered += usize::from(sent);
                sent
            }
            Some(true) => {
                let Some(bytes) = web.encode_for_peer(&peer.bundle_hash, peer.running_gen) else {
                    return true;
                };
                let sent = peer.tx.try_send(bytes).is_ok();
                delivered += usize::from(sent);
                sent
            }
            None => {
                peer.held.push(HeldFrame::DylibReloadSplit {
                    native: native_bytes.to_vec(),
                    web: web.clone(),
                });
                true
            }
        }
        });
        delivered
    }

    /// Sends `bytes` to every host, or with `skip_web` to all but the pages. One that does not read
    /// is dropped, so that `wait` fails fast rather than hanging.
    fn send(&mut self, bytes: &[u8], skip_web: bool) -> usize {
        let mut delivered = 0;
        self.peers.retain(|_, peer| {
            if peer.is_devtools {
                return true;
            }
            if skip_web && peer.is_web != Some(false) {
                if peer.is_web.is_none() {
                    peer.held.push(HeldFrame::NativeOnly(bytes.to_vec()));
                }
                return true;
            }
            let sent = peer.tx.try_send(bytes.to_vec()).is_ok();
            delivered += usize::from(sent);
            sent
        });
        delivered
    }
}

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
    /// The DevTools inside of a host ask for something.
    DebugRequest {
        peer_id: u64,
        req_id: u64,
        payload: Vec<u8>,
        /// The host runs on this computer.
        is_local: bool,
    },
    /// A host cannot show the saved edits of generation `refused` without a build.
    NeedsBuild {
        refused: u64,
        why: String,
    },
    Disconnected {
        peer_id: u64,
    },
}

/// Bi-directional WebSocket server hub for `nv dev`.
pub(crate) struct DevWsHub {
    local_addr: SocketAddr,
    hosts: SharedHosts,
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

        let hosts = SharedHosts::default();
        let hosts_accept = hosts.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_accept = Arc::clone(&stop);
        let access = Arc::new(Access::of(bind_addr));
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
                            let hosts = hosts_accept.clone();
                            let stop_ref = Arc::clone(&stop_accept);
                            let ev_tx = event_tx.clone();
                            let access = Arc::clone(&access);
                            let _ = std::thread::Builder::new()
                                .name(format!("nv-dev-ws-peer-{peer_id}"))
                                .spawn(move || {
                                    run_ws_peer(peer_id, stream, &access, &hosts, &stop_ref, &ev_tx);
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
            hosts,
            stop,
            dev_log,
        })
    }

    pub(crate) fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    fn encode(&self, msg: &HotPatchMsg) -> Option<Vec<u8>> {
        msg.to_bytes()
            .inspect_err(|err| {
                let line = format!("[dev] failed to encode HotPatchMsg: {err}");
                match &self.dev_log {
                    Some(log) => log.error(&line),
                    None => eprintln!("{line}"),
                }
            })
            .ok()
    }

    /// Broadcasts `native_msg` to native peers and (when `web_reload` is `Some`) a tailored
    /// `DylibReload` to each web peer using the `PlaceRemap` matching that peer's `bundle_hash`
    /// and running generation (failing safe with `base_generation = 0` when unknown).
    pub(crate) fn broadcast_dylib_reload(
        &self,
        native_msg: &HotPatchMsg,
        web_reload: Option<WebDylibReload>,
    ) -> usize {
        match web_reload {
            None => self.broadcast_filtered(native_msg, true),
            Some(web) => {
                let Some(native_bytes) = self.encode(native_msg) else { return 0 };
                let mut hosts = self.hosts.lock();
                hosts.shown.note(native_msg, false);
                hosts.send_dylib_reload_split(&native_bytes, web)
            }
        }
    }

    /// Broadcasts `msg` to connected peers, optionally skipping `web` peers (e.g. when a WASM
    /// rebuild failed), and returns how many got it.
    pub(crate) fn broadcast_filtered(&self, msg: &HotPatchMsg, skip_web: bool) -> usize {
        let Some(bytes) = self.encode(msg) else { return 0 };
        let mut hosts = self.hosts.lock();
        hosts.shown.note(msg, skip_web);
        hosts.send(&bytes, skip_web)
    }

    /// Shows edits that are not saved. A host that connects later does not get them.
    pub(crate) fn preview(&self, msg: &HotPatchMsg) {
        let Some(bytes) = self.encode(msg) else { return };
        let mut hosts = self.hosts.lock();
        hosts.shown.note_preview(msg);
        hosts.send(&bytes, false);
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
        let peers = &mut self.hosts.lock().peers;
        let Some(slot) = peers.get(&peer_id) else {
            return Err(format!("peer ws-{peer_id} is not connected"));
        };
        match slot.tx.try_send(bytes) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                peers.remove(&peer_id);
                Err(format!("peer ws-{peer_id} outbound queue is full"))
            }
            Err(TrySendError::Disconnected(_)) => {
                peers.remove(&peer_id);
                Err(format!("peer ws-{peer_id} disconnected"))
            }
        }
    }
}

impl Drop for DevWsHub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.hosts.lock().peers.clear();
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
    access: &Access,
    hosts: &SharedHosts,
    stop: &AtomicBool,
    event_tx: &Sender<WsHubEvent>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let is_local = access::is_local(&stream);
    #[expect(clippy::result_large_err, reason = "the type of the callback")]
    let accepted = tungstenite::accept_hdr(stream, |request: &_, response| access.answer(request, response));
    let Ok(mut ws) = accepted else {
        return;
    };
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(5)));

    let (out_tx, out_rx) = bounded::<Vec<u8>>(PEER_OUTBOUND_CAP);
    hosts.lock().peers.insert(
        peer_id,
        PeerSlot {
            tx: out_tx,
            is_web: None,
            is_devtools: false,
            bundle_hash: String::new(),
            running_gen: 1,
            held: Vec::new(),
        },
    );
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
                        cleanup_peer(peer_id, hosts, event_tx);
                        return;
                    }
                }
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    cleanup_peer(peer_id, hosts, event_tx);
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
                            hosts.lock().welcome(
                                peer_id,
                                &client_kind,
                                &bundle_hash,
                                reloaded_generation,
                            );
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
                            let answer = hosts.lock().shown.answer(generation, ok);
                            // The build that follows is what `nv dev wait` has to wait for.
                            let _ = event_tx.send(match answer {
                                Answer::Nothing => continue,
                                Answer::Build => WsHubEvent::NeedsBuild { refused: generation, why: detail },
                                Answer::Ack => {
                                    WsHubEvent::ReloadAck { peer_id, generation, ok, applied, applied_ms, detail }
                                }
                            });
                        }
                        HotPatchMsg::DebugResponse { req_id, payload } => {
                            let _ = event_tx.send(WsHubEvent::DebugResponse { req_id, payload });
                        }
                        HotPatchMsg::DebugRequest { req_id, payload } => {
                            let _ = event_tx.send(WsHubEvent::DebugRequest { peer_id, req_id, payload, is_local });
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
    cleanup_peer(peer_id, hosts, event_tx);
}

fn cleanup_peer(peer_id: u64, hosts: &SharedHosts, event_tx: &Sender<WsHubEvent>) {
    hosts.lock().peers.remove(&peer_id);
    let _ = event_tx.send(WsHubEvent::Disconnected { peer_id });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_dylib_reload_routes_per_bundle_hash_and_buffers_late_hello() {
        let mut hosts = Hosts::default();
        let (nat_tx, nat_rx) = bounded(8);
        let (open_tab_tx, open_tab_rx) = bounded(8);
        let (refreshed_tab_tx, refreshed_tab_rx) = bounded(8);
        let (unknown_tab_tx, unknown_tab_rx) = bounded(8);
        let (late_nat_tx, late_nat_rx) = bounded(8);
        let (late_web_tx, late_web_rx) = bounded(8);

        hosts.peers.insert(1, PeerSlot { tx: nat_tx, is_web: Some(false), is_devtools: false, bundle_hash: String::new(), running_gen: 2, held: Vec::new() });
        hosts.peers.insert(2, PeerSlot { tx: open_tab_tx, is_web: Some(true), is_devtools: false, bundle_hash: "hash-v1".into(), running_gen: 1, held: Vec::new() });
        hosts.peers.insert(3, PeerSlot { tx: refreshed_tab_tx, is_web: Some(true), is_devtools: false, bundle_hash: "hash-v2".into(), running_gen: 1, held: Vec::new() });
        hosts.peers.insert(4, PeerSlot { tx: unknown_tab_tx, is_web: Some(true), is_devtools: false, bundle_hash: "ancient".into(), running_gen: 1, held: Vec::new() });
        hosts.peers.insert(5, PeerSlot { tx: late_nat_tx, is_web: None, is_devtools: false, bundle_hash: String::new(), running_gen: 1, held: Vec::new() });
        hosts.peers.insert(6, PeerSlot { tx: late_web_tx, is_web: None, is_devtools: false, bundle_hash: String::new(), running_gen: 1, held: Vec::new() });

        let mut remaps_by_hash = HashMap::new();
        remaps_by_hash.insert("hash-v1".to_owned(), vec![1, 1]);
        remaps_by_hash.insert("hash-v2".to_owned(), vec![2, 2]);
        let web = WebDylibReload { generation: 3, dylib_path: "app.dylib".into(), build_ms: 12, remaps_by_hash };
        let native_bytes = HotPatchMsg::DylibReload {
            generation: 3,
            base_generation: 2,
            dylib_path: "app.dylib".into(),
            build_ms: 12,
            place_remap: vec![9, 9],
        }
        .to_bytes()
        .unwrap();

        let delivered = hosts.send_dylib_reload_split(&native_bytes, web);
        assert_eq!(delivered, 4);

        let decode = |rx: &crossbeam_channel::Receiver<Vec<u8>>| {
            let HotPatchMsg::DylibReload { generation, base_generation, place_remap, .. } =
                HotPatchMsg::from_bytes(&rx.try_recv().unwrap()).unwrap()
            else {
                panic!("expected DylibReload");
            };
            (generation, base_generation, place_remap)
        };
        assert_eq!(decode(&nat_rx), (3, 2, vec![9, 9]));
        assert_eq!(decode(&open_tab_rx), (3, 1, vec![1, 1]));
        assert_eq!(decode(&refreshed_tab_rx), (3, 1, vec![2, 2]));
        assert_eq!(decode(&unknown_tab_rx), (3, 0, Vec::new()));

        // Late ClientHello identifies native peer 5 and web peer 6 (reloaded into hash-v2 at gen 2).
        hosts.welcome(5, "native", "", 0);
        hosts.welcome(6, "web", "hash-v2", 2);
        assert_eq!(decode(&late_nat_rx), (3, 2, vec![9, 9]));
        assert_eq!(decode(&late_web_rx), (3, 2, vec![2, 2]));
    }
}
