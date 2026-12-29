//! Multiplexer state and inbound RPC / Push dispatch task backing [`super::WireTransport`].

use std::collections::HashMap;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex, Weak};

use bytes::Bytes;
use nativeview_rpc::{RawReply, TransportError};
use nativeview_wire::{NvWireClient, ReconnectingWireClient, RpcLaneEvent, RpcLaneSender};
use nativeview_wire_core::{NvWireChannel, NvWireKind};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use super::WireTransportConfig;
use crate::codec::{RpcReplyView, WireCodecError};
use crate::push_mailbox::PushMailbox;

pub(super) struct PendingCall {
    pub(super) epoch: u64,
    pub(super) tx: oneshot::Sender<Result<RawReply, TransportError>>,
}

pub(super) struct PushListenerSlot {
    pub(super) token: u64,
    pub(super) mailbox: Arc<PushMailbox>,
}

/// Aborts a background Tokio task immediately when dropped (prevents leaking 30s sleep timers on
/// non-Tokio callers once an RPC resolves or is cancelled).
pub(super) struct AbortOnDrop(pub(super) AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct MuxState {
    pub(super) connected_epoch: u64,
    pub(super) closed: bool,
    pub(super) next_call_id: u32,
    pub(super) next_listener_token: u64,
    pub(super) pending: HashMap<u32, PendingCall>,
    pub(super) push_listener: Option<PushListenerSlot>,
}

impl MuxState {
    pub(super) fn new() -> Self {
        Self {
            connected_epoch: 0,
            closed: false,
            next_call_id: 1,
            next_listener_token: 1,
            pending: HashMap::new(),
            push_listener: None,
        }
    }

    pub(super) fn alloc_call_id(&mut self) -> u32 {
        loop {
            let id = self.next_call_id;
            self.next_call_id = self.next_call_id.wrapping_add(1).max(1);
            if !self.pending.contains_key(&id) {
                return id;
            }
        }
    }
}

pub(super) enum OwnedClient {
    None,
    Standalone(NvWireClient),
    Reconnecting(ReconnectingWireClient),
}

pub(crate) struct WireTransportInner {
    pub(super) sender: RpcLaneSender,
    pub(super) runtime: tokio::runtime::Handle,
    pub(super) state: Mutex<MuxState>,
    pub(super) config: WireTransportConfig,
    pub(super) next_wire_seq: AtomicU32,
    pub(super) dispatch_abort: AbortHandle,
    pub(super) owned: Mutex<OwnedClient>,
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
        let mut owned = self.owned.lock().unwrap_or_else(|e| e.into_inner());
        match core::mem::replace(&mut *owned, OwnedClient::None) {
            OwnedClient::None => {}
            OwnedClient::Standalone(client) => client.close(),
            OwnedClient::Reconnecting(mut client) => client.shutdown(),
        }
    }
}

pub(super) async fn run_client_dispatch(
    mut events: mpsc::Receiver<RpcLaneEvent>,
    weak_inner: Weak<WireTransportInner>,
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
