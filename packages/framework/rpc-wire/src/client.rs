//! Multiplexed [`WireTransport`] implementing [`nativeview_rpc::Transport`] over `nativeview-wire`.
//!
//! Attachable to an existing [`nativeview_wire::ReconnectingWireClient`] (sharing one connection alongside
//! `NV02` UI frames on dedicated stream 1) or standalone via [`WireTransport::connect`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use nativeview_rpc::{
    validate_bearer_token, BoxFuture, RawCall, RawReply, Transport, TransportError,
};
use nativeview_wire::{
    NvWireClient, NvWireClientConfig, ReconnectConfig, ReconnectingWireClient, RpcLane,
    RpcLaneEvent, RpcLaneSender,
};
use nativeview_wire_core::{
    NvWireChannel, NvWireKind, NvWireUri, DEFAULT_MAX_WIRE_FRAME_BYTES,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::push_mailbox::PushMailbox;
use crate::codec::{
    encode_rpc_call_into, encode_rpc_cancel, frame_rpc_payload_into, RpcReplyView, WireCodecError,
    MAX_RPC_CALL_HEADERS, MAX_RPC_HEADER_NAME_BYTES, MAX_RPC_HEADER_VALUE_BYTES,
};
use crate::WireRpcError;

/// Default per-call RPC timeout (`30s`).
pub const DEFAULT_WIRE_RPC_TIMEOUT: Duration = Duration::from_secs(30);

/// Configuration for [`WireTransport`].
#[derive(Debug, Clone)]
pub struct WireTransportConfig {
    /// Per-call timeout before aborting the wait and sending `RpcOp::Cancel`.
    pub default_timeout: Duration,
    /// Maximum decoded reply payload size accepted from the server.
    pub max_reply_body_bytes: usize,
    /// Default `(name, value)` metadata headers sent on every `RpcOp::Call`.
    pub default_headers: Vec<(String, Vec<u8>)>,
}

impl Default for WireTransportConfig {
    fn default() -> Self {
        Self {
            default_timeout: DEFAULT_WIRE_RPC_TIMEOUT,
            max_reply_body_bytes: DEFAULT_MAX_WIRE_FRAME_BYTES,
            default_headers: Vec::new(),
        }
    }
}

impl WireTransportConfig {
    /// Overrides the per-call RPC timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.default_timeout = timeout;
        self
    }

    /// Overrides the maximum accepted reply payload size in bytes.
    pub fn with_max_reply_body_bytes(mut self, max_bytes: usize) -> Self {
        self.max_reply_body_bytes = max_bytes;
        self
    }

    /// Appends or replaces a default metadata header sent on every `RpcOp::Call`.
    pub fn with_header(
        mut self,
        name: impl Into<String>,
        value: impl Into<Vec<u8>>,
    ) -> Result<Self, WireRpcError> {
        let name = name.into();
        let value = value.into();
        if name.is_empty() || name.len() > MAX_RPC_HEADER_NAME_BYTES {
            return Err(WireRpcError::InvalidConfig("invalid RPC header name length"));
        }
        if value.len() > MAX_RPC_HEADER_VALUE_BYTES {
            return Err(WireRpcError::InvalidConfig(
                "invalid RPC header value length",
            ));
        }
        if let Some(existing) = self
            .default_headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(&name))
        {
            existing.1 = value;
            return Ok(self);
        }
        if self.default_headers.len() >= MAX_RPC_CALL_HEADERS {
            return Err(WireRpcError::InvalidConfig("too many default RPC headers"));
        }
        self.default_headers.push((name, value));
        Ok(self)
    }

    /// Sets a per-call `authorization: Bearer <token>` override header on every call.
    pub fn with_bearer_token(self, token: &str) -> Result<Self, WireRpcError> {
        validate_bearer_token(token)
            .map_err(|_| WireRpcError::InvalidConfig("invalid bearer token characters"))?;
        self.with_header("authorization", format!("Bearer {token}").into_bytes())
    }
}

struct PendingCall {
    epoch: u64,
    tx: oneshot::Sender<Result<RawReply, TransportError>>,
}

struct PushListenerSlot {
    token: u64,
    mailbox: Arc<PushMailbox>,
}

/// Aborts a background Tokio task immediately when dropped (prevents leaking 30s sleep timers on
/// non-Tokio callers once an RPC resolves or is cancelled).
struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct MuxState {
    connected_epoch: u64,
    closed: bool,
    next_call_id: u32,
    next_listener_token: u64,
    pending: HashMap<u32, PendingCall>,
    push_listener: Option<PushListenerSlot>,
}

impl MuxState {
    fn new() -> Self {
        Self {
            connected_epoch: 0,
            closed: false,
            next_call_id: 1,
            next_listener_token: 1,
            pending: HashMap::new(),
            push_listener: None,
        }
    }

    fn alloc_call_id(&mut self) -> u32 {
        loop {
            let id = self.next_call_id;
            self.next_call_id = self.next_call_id.wrapping_add(1).max(1);
            if !self.pending.contains_key(&id) {
                return id;
            }
        }
    }
}

enum OwnedClient {
    None,
    Standalone(NvWireClient),
    Reconnecting(ReconnectingWireClient),
}

pub(crate) struct WireTransportInner {
    sender: RpcLaneSender,
    runtime: tokio::runtime::Handle,
    state: Mutex<MuxState>,
    config: WireTransportConfig,
    next_wire_seq: AtomicU32,
    dispatch_abort: AbortHandle,
    _owned: Mutex<OwnedClient>,
}

impl Drop for WireTransportInner {
    fn drop(&mut self) {
        self.dispatch_abort.abort();
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.closed = true;
        guard.connected_epoch = 0;
        for (_, call) in guard.pending.drain() {
            let _ = call.tx.send(Err(TransportError::network(
                "wire transport dropped",
            )));
        }
        if let Some(slot) = guard.push_listener.take() {
            slot.mailbox.close();
        }
        drop(guard);
        let mut owned = self._owned.lock().unwrap_or_else(|e| e.into_inner());
        match core::mem::replace(&mut *owned, OwnedClient::None) {
            OwnedClient::None => {}
            OwnedClient::Standalone(client) => client.close(),
            OwnedClient::Reconnecting(mut client) => client.shutdown(),
        }
    }
}

/// Cloneable multiplexed binary RPC [`Transport`] over `nativeview-wire`.
#[derive(Clone)]
pub struct WireTransport {
    inner: Arc<WireTransportInner>,
}

impl WireTransport {
    /// Attaches to an existing [`ReconnectingWireClient`] so RPC calls and `PushOp::Invalidate`
    /// traffic share the same QUIC/WebTransport/WSS connection alongside `NV02` UI frames.
    pub fn attach(
        wire: &ReconnectingWireClient,
        config: WireTransportConfig,
    ) -> Result<Self, WireRpcError> {
        let lane = wire
            .take_rpc_lane()
            .ok_or(WireRpcError::LaneAlreadyTaken("ReconnectingWireClient RPC lane"))?;
        Ok(Self::from_lane(lane, config, OwnedClient::None))
    }

    /// Attaches to a standalone [`NvWireClient`] (caller keeps ownership of `wire`).
    pub fn from_wire_client(
        wire: &NvWireClient,
        config: WireTransportConfig,
    ) -> Result<Self, WireRpcError> {
        let lane = wire
            .take_rpc_lane()
            .ok_or(WireRpcError::LaneAlreadyTaken("NvWireClient RPC lane"))?;
        Ok(Self::from_lane(lane, config, OwnedClient::None))
    }

    /// Wraps and owns a connected standalone [`NvWireClient`].
    pub fn from_owned_wire_client(
        wire: NvWireClient,
        config: WireTransportConfig,
    ) -> Result<Self, WireRpcError> {
        let lane = wire
            .take_rpc_lane()
            .ok_or(WireRpcError::LaneAlreadyTaken("NvWireClient RPC lane"))?;
        Ok(Self::from_lane(lane, config, OwnedClient::Standalone(wire)))
    }

    /// Standalone constructor: connects a dedicated [`ReconnectingWireClient`] and attaches to it.
    pub fn connect(
        uri: NvWireUri,
        wire_cfg: NvWireClientConfig,
        reconnect_cfg: ReconnectConfig,
        rpc_cfg: WireTransportConfig,
    ) -> Result<Self, WireRpcError> {
        let client = ReconnectingWireClient::connect_sync(uri, wire_cfg, reconnect_cfg, None)?;
        let lane = client
            .take_rpc_lane()
            .ok_or(WireRpcError::LaneAlreadyTaken("ReconnectingWireClient RPC lane"))?;
        Ok(Self::from_lane(
            lane,
            rpc_cfg,
            OwnedClient::Reconnecting(client),
        ))
    }

    fn from_lane(lane: RpcLane, config: WireTransportConfig, owned: OwnedClient) -> Self {
        let mut init_state = MuxState::new();
        init_state.connected_epoch = lane.initial_epoch;
        let state = Mutex::new(init_state);
        let max_reply_bytes = config.max_reply_body_bytes;
        let runtime = lane.runtime.clone();
        let inner = Arc::new_cyclic(|weak| {
            let weak_inner = weak.clone();
            let dispatch_abort = runtime
                .spawn(run_client_dispatch(lane.events, weak_inner, max_reply_bytes))
                .abort_handle();
            WireTransportInner {
                sender: lane.sender,
                runtime: lane.runtime,
                state,
                config,
                next_wire_seq: AtomicU32::new(1),
                dispatch_abort,
                _owned: Mutex::new(owned),
            }
        });
        Self { inner }
    }

    /// Returns the active connection epoch (`0` while disconnected).
    #[inline]
    pub fn connected_epoch(&self) -> u64 {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected_epoch
    }

    /// Returns `true` when the underlying wire lane currently has an active connection epoch.
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.connected_epoch() > 0
    }

    /// Returns the Tokio runtime handle driving this transport's dispatch task.
    #[inline]
    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.inner.runtime
    }

    pub(crate) fn install_push_listener(
        &self,
    ) -> Result<(u64, Arc<PushMailbox>, RpcLaneSender), WireRpcError> {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.push_listener.is_some() {
            return Err(WireRpcError::LaneAlreadyTaken(
                "WireTransport invalidation bridge",
            ));
        }
        let token = st.next_listener_token;
        st.next_listener_token = st.next_listener_token.wrapping_add(1).max(1);
        let mailbox = Arc::new(PushMailbox::new());
        if st.connected_epoch > 0 {
            mailbox.push_connected(st.connected_epoch);
        }
        if st.closed {
            mailbox.close();
        } else {
            st.push_listener = Some(PushListenerSlot {
                token,
                mailbox: Arc::clone(&mailbox),
            });
        }
        Ok((token, mailbox, self.inner.sender.clone()))
    }

    pub(crate) fn clear_push_listener(&self, token: u64) {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.push_listener.as_ref().is_some_and(|s| s.token == token)
            && let Some(slot) = st.push_listener.take()
        {
            slot.mailbox.close();
        }
    }

    pub(crate) fn alloc_wire_seq(&self) -> u32 {
        self.inner.next_wire_seq.fetch_add(1, Ordering::Relaxed)
    }
}

struct CallCancelGuard {
    inner: Arc<WireTransportInner>,
    call_id: u32,
    epoch: u64,
    armed: bool,
}

impl Drop for CallCancelGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let removed = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending
            .remove(&self.call_id)
            .is_some();
        if !removed {
            return;
        }
        let cancel_payload = encode_rpc_cancel(self.call_id);
        let seq = self.inner.next_wire_seq.fetch_add(1, Ordering::Relaxed);
        let mut framed = Vec::with_capacity(cancel_payload.len() + 24);
        if frame_rpc_payload_into(seq, &cancel_payload, &mut framed).is_ok() {
            let _ = self
                .inner
                .sender
                .try_send(self.epoch, Bytes::from(framed));
        }
    }
}

impl Transport for WireTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let (epoch, call_id) = {
                let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                if st.closed || st.connected_epoch == 0 {
                    return Err(TransportError::network("wire transport disconnected"));
                }
                (st.connected_epoch, st.alloc_call_id())
            };

            // Encode & frame BEFORE inserting into `pending` or arming `CallCancelGuard` so local
            // encode/framing failures never emit a spurious `RpcOp::Cancel`.
            let hdr_refs: Vec<(&str, &[u8])> = inner
                .config
                .default_headers
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_slice()))
                .collect();
            let mut payload = Vec::with_capacity(20 + req.body.len());
            encode_rpc_call_into(call_id, req.proc_id, &hdr_refs, &req.body, &mut payload)
                .map_err(|e| TransportError::config(e.to_string()))?;
            let seq = inner.next_wire_seq.fetch_add(1, Ordering::Relaxed);
            let mut framed = Vec::with_capacity(payload.len() + 24);
            frame_rpc_payload_into(seq, &payload, &mut framed)
                .map_err(|e| TransportError::config(e.to_string()))?;

            let rx = {
                let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                if st.closed || st.connected_epoch != epoch {
                    return Err(TransportError::network("wire transport disconnected"));
                }
                let (tx, rx) = oneshot::channel();
                st.pending.insert(call_id, PendingCall { epoch, tx });
                rx
            };

            let mut guard = CallCancelGuard {
                inner: Arc::clone(&inner),
                call_id,
                epoch,
                armed: true,
            };

            if let Err(err) = inner.sender.send(epoch, Bytes::from(framed)).await {
                guard.armed = false;
                inner
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pending
                    .remove(&call_id);
                return Err(TransportError::network(err.to_string()));
            }

            let timeout = inner.config.default_timeout;
            let awaited = if tokio::runtime::Handle::try_current().is_ok() {
                tokio::time::timeout(timeout, rx).await
            } else {
                let timer = inner.runtime.spawn(async move {
                    tokio::time::sleep(timeout).await;
                });
                let _timer_abort = AbortOnDrop(timer.abort_handle());
                let res = tokio::select! {
                    biased;
                    r = rx => Ok(r),
                    _ = timer => Err(()),
                };
                match res {
                    Ok(r) => Ok(r),
                    Err(()) => {
                        return Err(TransportError::timeout("wire RPC call timed out"));
                    }
                }
            };

            match awaited {
                Ok(Ok(Ok(reply))) => {
                    guard.armed = false;
                    Ok(reply)
                }
                Ok(Ok(Err(err))) => {
                    guard.armed = false;
                    Err(err)
                }
                Ok(Err(_closed)) => {
                    guard.armed = false;
                    Err(TransportError::network("wire RPC lane closed"))
                }
                Err(_elapsed) => {
                    // Leave `guard.armed = true` so dropping it sends `RpcOp::Cancel`.
                    Err(TransportError::timeout("wire RPC call timed out"))
                }
            }
        })
    }
}

async fn run_client_dispatch(
    mut events: mpsc::Receiver<RpcLaneEvent>,
    weak_inner: std::sync::Weak<WireTransportInner>,
    max_reply_body_bytes: usize,
) {
    while let Some(ev) = events.recv().await {
        let Some(inner) = weak_inner.upgrade() else {
            break;
        };
        match ev {
            RpcLaneEvent::Connected { epoch } => {
                let mailbox = {
                    let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.connected_epoch == epoch {
                        None
                    } else {
                        st.connected_epoch = epoch;
                        st.push_listener.as_ref().map(|l| Arc::clone(&l.mailbox))
                    }
                };
                if let Some(mb) = mailbox {
                    mb.push_connected(epoch);
                }
            }
            RpcLaneEvent::Disconnected { epoch } => {
                let (failed, mailbox) = {
                    let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.connected_epoch == epoch {
                        st.connected_epoch = 0;
                    }
                    let mut failed = Vec::new();
                    let stale_ids: Vec<u32> = st
                        .pending
                        .iter()
                        .filter_map(|(&id, call)| (call.epoch <= epoch).then_some(id))
                        .collect();
                    for id in stale_ids {
                        if let Some(call) = st.pending.remove(&id) {
                            failed.push(call.tx);
                        }
                    }
                    let mailbox = st.push_listener.as_ref().map(|l| Arc::clone(&l.mailbox));
                    (failed, mailbox)
                };
                for tx in failed {
                    let _ = tx.send(Err(TransportError::network(
                        "wire connection disconnected",
                    )));
                }
                if let Some(mb) = mailbox {
                    mb.push_disconnected(epoch);
                }
            }
            RpcLaneEvent::Frame(frame) => {
                if frame.channel == NvWireChannel::Rpc || frame.kind == NvWireKind::Rpc {
                    let payload = Bytes::from(frame.payload);
                    match RpcReplyView::decode(&payload, max_reply_body_bytes) {
                        Ok(view) => {
                            let tx = inner
                                .state
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .pending
                                .remove(&view.call_id)
                                .map(|p| p.tx);
                            if let Some(tx) = tx {
                                let mut invalidated_tags = Vec::with_capacity(view.tag_count());
                                view.copy_tags_into(&mut invalidated_tags);
                                let body = payload.slice(view.body_offset..);
                                let reply = RawReply {
                                    http_status: view.http_status,
                                    kind: view.kind,
                                    invalidated_tags,
                                    invalidate_all: view.invalidate_all,
                                    body,
                                };
                                let _ = tx.send(Ok(reply));
                            }
                        }
                        Err(err) => {
                            if let Some(call_id) = RpcReplyView::peek_call_id(&payload) {
                                let tx = inner
                                    .state
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .pending
                                    .remove(&call_id)
                                    .map(|p| p.tx);
                                if let Some(tx) = tx {
                                    let transport_err = match err {
                                        WireCodecError::BodyTooLarge { .. } => {
                                            TransportError::response_too_large(err.to_string())
                                        }
                                        other => TransportError::new(other.to_string()),
                                    };
                                    let _ = tx.send(Err(transport_err));
                                }
                            }
                        }
                    }
                } else if frame.channel == NvWireChannel::Push || frame.kind == NvWireKind::Push {
                    let mailbox = inner
                        .state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push_listener
                        .as_ref()
                        .map(|l| Arc::clone(&l.mailbox));
                    if let Some(mb) = mailbox {
                        mb.push_frame(frame);
                    }
                }
            }
        }
    }

    if let Some(inner) = weak_inner.upgrade() {
        let failed: Vec<oneshot::Sender<Result<RawReply, TransportError>>> = {
            let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.closed = true;
            st.connected_epoch = 0;
            if let Some(slot) = st.push_listener.take() {
                slot.mailbox.close();
            }
            st.pending.drain().map(|(_, p)| p.tx).collect()
        };
        for tx in failed {
            let _ = tx.send(Err(TransportError::network("wire transport closed")));
        }
    }
}
