//! Dev-machine [`ByteTransport`] (`PairByteTransport`) and RAII 8-module [`DirectHostRegistry`]
//! bridge (`PairHostRegistration`) forwarding host capability calls from `nve pair` apps to the
//! connected remote device over lossless `NveWireKind::Rpc` / `Push` frames.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{HostServiceId, NveModStatus, OwnedHostOps, SurfaceToken};
use nve_app_scene::generated::wire::WireAppSceneClient;
use nve_app_scene::{box_app_scene_host_ops, NveModAppSceneHostOps};
use nve_clipboard::generated::wire::WireClipboardClient;
use nve_clipboard::{box_clipboard_host_ops, NveModClipboardHostOps};
use nve_desktop_menu::generated::wire::WireDesktopMenuClient;
use nve_desktop_menu::{box_desktop_menu_host_ops, NveModDesktopMenuHostOps};
use nve_filesystem::generated::wire::WireFilesystemClient;
use nve_filesystem::{box_filesystem_host_ops, NveModFilesystemHostOps};
use nve_haptics::generated::wire::WireHapticsClient;
use nve_haptics::{box_haptics_host_ops, NveModHapticsHostOps};
use nve_linking::generated::wire::WireLinkingClient;
use nve_linking::{box_linking_host_ops, NveModLinkingHostOps};
use nve_runtime::DirectEventHub;
use nve_secure_store::generated::wire::WireSecureStoreClient;
use nve_secure_store::{box_secure_store_host_ops, NveModSecureStoreHostOps};
use nve_system_env::generated::wire::WireSystemEnvClient;
use nve_system_env::{box_system_env_host_ops, NveModSystemEnvHostOps};
use nve_wire::{
    decode_host_rpc_msg, encode_host_rpc_frame, HostRpcMsg, NveWireKind, NveWirePeerEvent,
    NveWireServer, MAX_HOST_RPC_PAYLOAD_BYTES,
};

const DEFAULT_SYNC_CALL_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTBOUND_QUEUE: usize = 1024;

enum EventHubTarget {
    Global,
    Custom(Arc<DirectEventHub>),
}

impl EventHubTarget {
    fn emit(&self, service_id: HostServiceId, event_id: u32, flags: u32, payload: &[u8]) {
        match self {
            Self::Global => {
                let _ = DirectEventHub::global().emit(
                    SurfaceToken::NULL,
                    service_id,
                    event_id,
                    flags,
                    payload,
                );
            }
            Self::Custom(hub) => {
                let _ = hub.emit(SurfaceToken::NULL, service_id, event_id, flags, payload);
            }
        }
    }
}

struct SyncWaiter {
    result: Mutex<Option<Result<Vec<u8>, TransportError>>>,
    cv: Condvar,
}

impl SyncWaiter {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            result: Mutex::new(None),
            cv: Condvar::new(),
        })
    }

    fn complete(&self, res: Result<Vec<u8>, TransportError>) {
        let mut guard = self.result.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(res);
            self.cv.notify_all();
        }
    }

    fn wait_timeout(&self, timeout: Duration) -> Result<Vec<u8>, TransportError> {
        let deadline = Instant::now() + timeout;
        let mut guard = self.result.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(res) = guard.take() {
                return res;
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TransportError::Io("remote host RPC timed out".to_owned()));
            }
            let (next, wait_res) = self
                .cv
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
            if let Some(res) = guard.take() {
                return res;
            }
            if wait_res.timed_out() {
                return Err(TransportError::Io("remote host RPC timed out".to_owned()));
            }
        }
    }
}

enum PendingKind {
    Sync(Arc<SyncWaiter>),
    Async(TransportDoneFn),
}

struct PendingCall {
    peer_session_id: u32,
    kind: PendingKind,
}

impl PendingCall {
    fn complete(self, res: Result<Vec<u8>, TransportError>) {
        match self.kind {
            PendingKind::Sync(waiter) => waiter.complete(res),
            PendingKind::Async(cb) => match res {
                Ok(bytes) => cb(Ok(&bytes)),
                Err(err) => cb(Err(err)),
            },
        }
    }
}

struct PairTransportInner {
    event_hub: EventHubTarget,
    next_call_id: AtomicU64,
    closed: AtomicBool,
    sync_timeout: Duration,
    peers: Mutex<VecDeque<u32>>,
    pending: Mutex<HashMap<u64, PendingCall>>,
    outbound: Mutex<VecDeque<(u32, Bytes)>>,
    outbound_notify: tokio::sync::Notify,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    outbound_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl PairTransportInner {
    fn next_call_id(&self) -> u64 {
        loop {
            let id = self.next_call_id.fetch_add(1, Ordering::Relaxed);
            if id != 0 {
                return id;
            }
        }
    }

    fn active_peer(&self) -> Option<u32> {
        self.peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .back()
            .copied()
    }

    /// Enqueues an outbound RPC frame onto the single-consumer bounded FIFO queue so `CallCancel`
    /// can never overtake an earlier `CallReq` under backpressure.
    fn send_to_peer(&self, peer_id: u32, msg: &HostRpcMsg) -> Result<(), TransportError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(TransportError::Cancelled);
        }
        let encoded = encode_host_rpc_frame(msg, 0)
            .map_err(|e| TransportError::Invalid(format!("host RPC frame encode failed: {e}")))?;
        let peer_live = self
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&peer_id);
        if !peer_live {
            return Err(TransportError::Cancelled);
        }
        {
            let mut q = self.outbound.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() >= MAX_OUTBOUND_QUEUE {
                return Err(TransportError::Io(
                    "remote host RPC outbound queue full".to_owned(),
                ));
            }
            q.push_back((peer_id, Bytes::from(encoded)));
        }
        self.outbound_notify.notify_one();
        Ok(())
    }

    fn drop_outbound_for_peer(&self, peer_session_id: u32) {
        self.outbound
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(pid, _)| *pid != peer_session_id);
    }

    fn fail_calls_for_peer(&self, peer_session_id: u32) {
        let drained: Vec<PendingCall> = {
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<u64> = map
                .iter()
                .filter_map(|(&id, p)| (p.peer_session_id == peer_session_id).then_some(id))
                .collect();
            ids.into_iter().filter_map(|id| map.remove(&id)).collect()
        };
        for call in drained {
            call.complete(Err(TransportError::Cancelled));
        }
    }

    fn fail_all_calls(&self) {
        let drained: Vec<PendingCall> = {
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            map.drain().map(|(_, call)| call).collect()
        };
        for call in drained {
            call.complete(Err(TransportError::Cancelled));
        }
    }

    fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
        self.outbound
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.outbound_notify.notify_waiters();
        if let Some(handle) = self.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            handle.abort();
        }
        if let Some(handle) = self
            .outbound_task
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            handle.abort();
        }
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.fail_all_calls();
    }
}

/// Lossless [`ByteTransport`] forwarding capability calls from a dev-machine `nve pair` server
/// to the connected remote device over `NveWireKind::Rpc` and delivering inbound `EventPush`
/// frames into [`DirectEventHub`].
#[derive(Clone)]
pub struct PairByteTransport {
    inner: Arc<PairTransportInner>,
}

impl PairByteTransport {
    /// Installs the `Rpc | Push` peer-event driver on `server`, forwarding inbound `EventPush`
    /// frames into [`DirectEventHub::global`]. Returns `None` if `server.take_peer_events()` was
    /// already claimed.
    pub fn attach(server: &NveWireServer) -> Option<Self> {
        Self::attach_inner(server, EventHubTarget::Global, DEFAULT_SYNC_CALL_TIMEOUT)
    }

    /// Same as [`Self::attach`], routing inbound `EventPush` frames into an explicit
    /// [`DirectEventHub`] (ideal for isolated same-process loopback E2E tests).
    pub fn attach_with_event_hub(
        server: &NveWireServer,
        event_hub: Arc<DirectEventHub>,
        sync_timeout: Duration,
    ) -> Option<Self> {
        Self::attach_inner(server, EventHubTarget::Custom(event_hub), sync_timeout)
    }

    fn attach_inner(
        server: &NveWireServer,
        event_hub: EventHubTarget,
        sync_timeout: Duration,
    ) -> Option<Self> {
        let mut peer_rx = server.take_peer_events()?;
        let rpc_handle = server.rpc_handle();
        let inner = Arc::new(PairTransportInner {
            event_hub,
            next_call_id: AtomicU64::new(1),
            closed: AtomicBool::new(false),
            sync_timeout,
            peers: Mutex::new(VecDeque::new()),
            pending: Mutex::new(HashMap::new()),
            outbound: Mutex::new(VecDeque::with_capacity(32)),
            outbound_notify: tokio::sync::Notify::new(),
            task: Mutex::new(None),
            outbound_task: Mutex::new(None),
        });

        let out_state = Arc::clone(&inner);
        let out_rpc = rpc_handle.clone();
        let out_handle = rpc_handle.runtime().spawn(async move {
            loop {
                let next = {
                    let mut q = out_state.outbound.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(item) = q.pop_front() {
                        Some(item)
                    } else if out_state.closed.load(Ordering::Acquire) {
                        return;
                    } else {
                        None
                    }
                };
                match next {
                    Some((peer_id, bytes)) => {
                        let _ = out_rpc.send_to_peer(peer_id, bytes).await;
                    }
                    None => out_state.outbound_notify.notified().await,
                }
            }
        });
        *inner
            .outbound_task
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(out_handle);

        let state = Arc::clone(&inner);
        let handle = rpc_handle.runtime().spawn(async move {
            while let Some(ev) = peer_rx.recv().await {
                if state.closed.load(Ordering::Acquire) {
                    break;
                }
                match ev {
                    NveWirePeerEvent::PeerConnected { session_id, .. } => {
                        let mut peers = state.peers.lock().unwrap_or_else(|e| e.into_inner());
                        if !peers.contains(&session_id) {
                            peers.push_back(session_id);
                        }
                    }
                    NveWirePeerEvent::PeerDisconnected { session_id } => {
                        {
                            let mut peers = state.peers.lock().unwrap_or_else(|e| e.into_inner());
                            peers.retain(|&id| id != session_id);
                        }
                        state.drop_outbound_for_peer(session_id);
                        state.fail_calls_for_peer(session_id);
                    }
                    NveWirePeerEvent::Frame { session_id, frame } => {
                        let Ok(msg) =
                            decode_host_rpc_msg(&frame.payload, MAX_HOST_RPC_PAYLOAD_BYTES)
                        else {
                            continue;
                        };
                        match (frame.kind, msg) {
                            (
                                NveWireKind::Rpc,
                                HostRpcMsg::CallResp {
                                    call_id,
                                    status,
                                    payload,
                                },
                            ) => {
                                let pending = {
                                    let mut map =
                                        state.pending.lock().unwrap_or_else(|e| e.into_inner());
                                    if map
                                        .get(&call_id)
                                        .is_some_and(|c| c.peer_session_id == session_id)
                                    {
                                        map.remove(&call_id)
                                    } else {
                                        None
                                    }
                                };
                                if let Some(call) = pending {
                                    let st = NveModStatus::from_i32(status);
                                    let outcome = if st.is_ok() {
                                        Ok(payload)
                                    } else {
                                        Err(TransportError::from(st))
                                    };
                                    call.complete(outcome);
                                }
                            }
                            (
                                NveWireKind::Push,
                                HostRpcMsg::EventPush {
                                    service_id,
                                    event_id,
                                    flags,
                                    payload,
                                },
                            ) => {
                                state.event_hub.emit(
                                    HostServiceId(service_id),
                                    event_id,
                                    flags,
                                    &payload,
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
            state.fail_all_calls();
        });
        *inner.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
        Some(Self { inner })
    }

    /// Returns whether at least one remote device peer is currently attached to the RPC lane.
    pub fn has_connected_peer(&self) -> bool {
        self.inner.active_peer().is_some()
    }

    /// Stops the peer-event driver and cancels all in-flight remote capability calls.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}

impl ByteTransport for PairByteTransport {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(TransportError::Cancelled);
        }
        let Some(peer_id) = self.inner.active_peer() else {
            return Err(TransportError::Io("no paired device connected".to_owned()));
        };
        let call_id = self.inner.next_call_id();
        let waiter = SyncWaiter::new();
        self.inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                call_id,
                PendingCall {
                    peer_session_id: peer_id,
                    kind: PendingKind::Sync(Arc::clone(&waiter)),
                },
            );
        let msg = HostRpcMsg::CallReq {
            call_id,
            service_id,
            method_id,
            req: req.to_vec(),
        };
        if let Err(err) = self.inner.send_to_peer(peer_id, &msg) {
            self.inner
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&call_id);
            return Err(err);
        }
        match waiter.wait_timeout(self.inner.sync_timeout) {
            Ok(bytes) => {
                on_reply(&bytes);
                Ok(())
            }
            Err(err) => {
                let was_pending = self
                    .inner
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&call_id)
                    .is_some();
                if was_pending {
                    let _ = self
                        .inner
                        .send_to_peer(peer_id, &HostRpcMsg::CallCancel { call_id });
                }
                Err(err)
            }
        }
    }

    fn call_async(&self, service_id: u32, method_id: u32, req: &[u8], on_done: TransportDoneFn) {
        let _ = self.call_async_cancellable(service_id, method_id, req, on_done);
    }

    fn call_async_cancellable(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) -> Option<u64> {
        if self.inner.closed.load(Ordering::Acquire) {
            on_done(Err(TransportError::Cancelled));
            return None;
        }
        let Some(peer_id) = self.inner.active_peer() else {
            on_done(Err(TransportError::Io(
                "no paired device connected".to_owned(),
            )));
            return None;
        };
        let call_id = self.inner.next_call_id();
        self.inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                call_id,
                PendingCall {
                    peer_session_id: peer_id,
                    kind: PendingKind::Async(on_done),
                },
            );
        let msg = HostRpcMsg::CallReq {
            call_id,
            service_id,
            method_id,
            req: req.to_vec(),
        };
        if let Err(err) = self.inner.send_to_peer(peer_id, &msg) {
            let removed = self
                .inner
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&call_id);
            if let Some(call) = removed {
                call.complete(Err(err));
            }
            return None;
        }
        Some(call_id)
    }

    fn cancel_async(&self, call_id: u64) {
        let removed = self
            .inner
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&call_id);
        if let Some(call) = removed {
            let peer_id = call.peer_session_id;
            let _ = self
                .inner
                .send_to_peer(peer_id, &HostRpcMsg::CallCancel { call_id });
            call.complete(Err(TransportError::Cancelled));
        }
    }
}

/// RAII owner of all 8 OS capability `OwnedHostOps` tables backed by a [`PairByteTransport`]
/// (single-surface v1 tunneling including `desktop-menu` `0x0017` and `app-scene` `0x001A`).
///
/// Calling [`Self::register_global`] installs them into [`nve_abi::DirectHostRegistry::global`]
/// for the lifetime of the pairing session; dropping [`PairHostRegistration`] shuts down the
/// transport and unregisters all 8 ops tables cleanly.
pub struct PairHostRegistration {
    transport: PairByteTransport,
    app_scene: OwnedHostOps<NveModAppSceneHostOps>,
    clipboard: OwnedHostOps<NveModClipboardHostOps>,
    desktop_menu: OwnedHostOps<NveModDesktopMenuHostOps>,
    filesystem: OwnedHostOps<NveModFilesystemHostOps>,
    secure_store: OwnedHostOps<NveModSecureStoreHostOps>,
    linking: OwnedHostOps<NveModLinkingHostOps>,
    system_env: OwnedHostOps<NveModSystemEnvHostOps>,
    haptics: OwnedHostOps<NveModHapticsHostOps>,
}

impl PairHostRegistration {
    /// Boxes all 8 generated `Wire<Mod>Client<PairByteTransport>` tables without modifying
    /// `DirectHostRegistry::global` (call [`Self::register_global`] for production `nve pair`).
    pub fn new(transport: PairByteTransport) -> Self {
        Self {
            app_scene: box_app_scene_host_ops(Arc::new(WireAppSceneClient::new(transport.clone()))),
            clipboard: box_clipboard_host_ops(Arc::new(WireClipboardClient::new(
                transport.clone(),
            ))),
            desktop_menu: box_desktop_menu_host_ops(Arc::new(WireDesktopMenuClient::new(
                transport.clone(),
            ))),
            filesystem: box_filesystem_host_ops(Arc::new(WireFilesystemClient::new(
                transport.clone(),
            ))),
            secure_store: box_secure_store_host_ops(Arc::new(WireSecureStoreClient::new(
                transport.clone(),
            ))),
            linking: box_linking_host_ops(Arc::new(WireLinkingClient::new(transport.clone()))),
            system_env: box_system_env_host_ops(Arc::new(WireSystemEnvClient::new(
                transport.clone(),
            ))),
            haptics: box_haptics_host_ops(Arc::new(WireHapticsClient::new(transport.clone()))),
            transport,
        }
    }

    /// Registers all 8 wire-backed host ops tables into [`nve_abi::DirectHostRegistry::global`].
    pub fn register_global(&self) {
        let _ = self.app_scene.register_global();
        let _ = self.clipboard.register_global();
        let _ = self.desktop_menu.register_global();
        let _ = self.filesystem.register_global();
        let _ = self.secure_store.register_global();
        let _ = self.linking.register_global();
        let _ = self.system_env.register_global();
        let _ = self.haptics.register_global();
    }

    pub fn transport(&self) -> &PairByteTransport {
        &self.transport
    }

    pub fn app_scene_ops(&self) -> &OwnedHostOps<NveModAppSceneHostOps> {
        &self.app_scene
    }

    pub fn clipboard_ops(&self) -> &OwnedHostOps<NveModClipboardHostOps> {
        &self.clipboard
    }

    pub fn desktop_menu_ops(&self) -> &OwnedHostOps<NveModDesktopMenuHostOps> {
        &self.desktop_menu
    }

    pub fn filesystem_ops(&self) -> &OwnedHostOps<NveModFilesystemHostOps> {
        &self.filesystem
    }

    pub fn secure_store_ops(&self) -> &OwnedHostOps<NveModSecureStoreHostOps> {
        &self.secure_store
    }

    pub fn linking_ops(&self) -> &OwnedHostOps<NveModLinkingHostOps> {
        &self.linking
    }

    pub fn system_env_ops(&self) -> &OwnedHostOps<NveModSystemEnvHostOps> {
        &self.system_env
    }

    pub fn haptics_ops(&self) -> &OwnedHostOps<NveModHapticsHostOps> {
        &self.haptics
    }
}

impl Drop for PairHostRegistration {
    fn drop(&mut self) {
        self.transport.shutdown();
    }
}
