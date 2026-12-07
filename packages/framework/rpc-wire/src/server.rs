//! `WireRpcServer`: attaches an [`nativeview_server::Server`] and [`TagInvalidationHub`] to a live
//! [`nativeview_wire::NvWireServer`], enforcing per-peer concurrency limits, `RpcOp::Cancel` +
//! disconnect task abortion, per-peer default Bearer auth with per-call override, and zero
//! self-echo invalidation broadcasts.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::{HeaderName, HeaderValue, AUTHORIZATION};
use http::HeaderMap;
use nativeview_rpc::{
    encode_protocol_error_json, CodecFormat, MaybeSend, MaybeSync, ReplyKind, RpcStatus,
};
use nativeview_server::{make_bearer_header, AuthResolver, Server};
use nativeview_wire::{NvWirePeerEvent, NvWireRpcHandle, NvWireServer};
use nativeview_wire_core::{NvWireChannel, NvWireKind};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::hub::{
    TagAuthorizer, TagInvalidationHub, TagInvalidationHubConfig,
    DEFAULT_MAX_SUBSCRIBED_TAGS_PER_PEER,
};
use crate::codec::{
    encode_rpc_reply_into, frame_rpc_payload_limited_into, PushMessageView, RpcMessageView,
};
use crate::WireRpcError;

/// Default maximum in-flight RPC handler tasks permitted concurrently per peer session.
pub const DEFAULT_MAX_CONCURRENT_CALLS_PER_PEER: usize = 64;

/// Configuration for [`WireRpcServer`].
#[derive(Clone)]
pub struct WireRpcServerConfig {
    /// Maximum concurrent in-flight RPC calls per peer (default `64`). Excess calls receive an
    /// immediate `429 TooManyRequests` protocol error reply.
    pub max_concurrent_calls_per_peer: usize,
    /// Maximum explicit `Tag64` subscriptions per peer (used when creating an internal hub).
    pub max_subscribed_tags_per_peer: usize,
    /// Optional override for maximum RPC call body bytes (`None` uses `server.config().max_body_bytes`).
    pub max_call_body_bytes: Option<usize>,
    /// Optional per-peer tag authorizer (used when creating an internal hub).
    pub tag_authorizer: Option<Arc<dyn TagAuthorizer>>,
}

impl Default for WireRpcServerConfig {
    fn default() -> Self {
        Self {
            max_concurrent_calls_per_peer: DEFAULT_MAX_CONCURRENT_CALLS_PER_PEER,
            max_subscribed_tags_per_peer: DEFAULT_MAX_SUBSCRIBED_TAGS_PER_PEER,
            max_call_body_bytes: None,
            tag_authorizer: None,
        }
    }
}

struct PeerRpcState {
    default_auth: Option<HeaderValue>,
    in_flight: Arc<Mutex<HashMap<u32, Option<AbortHandle>>>>,
}

/// Removes `call_id` from the peer's active call table when a handler finishes OR is aborted.
struct InFlightGuard {
    in_flight: Arc<Mutex<HashMap<u32, Option<AbortHandle>>>>,
    call_id: u32,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.call_id);
    }
}

/// Multiplexed `nativeview-wire` RPC + real-time tag invalidation server attached to an [`NvWireServer`].
pub struct WireRpcServer {
    hub: Arc<TagInvalidationHub>,
    peers: Arc<Mutex<HashMap<u32, PeerRpcState>>>,
    dispatch_abort: AbortHandle,
}

impl WireRpcServer {
    /// Attaches `server` to `wire` with a fresh internal [`TagInvalidationHub`].
    pub fn attach<S, U, A, C>(
        wire: &NvWireServer,
        server: Server<S, U, A, C>,
        config: WireRpcServerConfig,
    ) -> Result<Self, WireRpcError>
    where
        S: Clone + MaybeSend + MaybeSync + 'static,
        U: Clone + MaybeSend + MaybeSync + 'static,
        A: AuthResolver<S, U>,
        C: CodecFormat,
    {
        let hub = Arc::new(TagInvalidationHub::new(TagInvalidationHubConfig {
            max_subscribed_tags_per_peer: config.max_subscribed_tags_per_peer,
            authorizer: config.tag_authorizer.clone(),
            server_epoch: None,
        }));
        Self::attach_with_hub(wire, server, hub, config)
    }

    /// Attaches `server` and a caller-owned `hub` (e.g. shared with
    /// `ServerConfig::with_invalidation_hook(hub.invalidation_hook())` for HTTP/Form/Direct pushes)
    /// to `wire`.
    pub fn attach_with_hub<S, U, A, C>(
        wire: &NvWireServer,
        server: Server<S, U, A, C>,
        hub: Arc<TagInvalidationHub>,
        config: WireRpcServerConfig,
    ) -> Result<Self, WireRpcError>
    where
        S: Clone + MaybeSend + MaybeSync + 'static,
        U: Clone + MaybeSend + MaybeSync + 'static,
        A: AuthResolver<S, U>,
        C: CodecFormat,
    {
        let events = wire
            .take_peer_events()
            .ok_or(WireRpcError::LaneAlreadyTaken("NvWireServer peer events"))?;
        let rpc_handle = wire.rpc_handle();
        let _ = hub.attach_wire(rpc_handle.clone());
        let max_concurrent = config.max_concurrent_calls_per_peer.max(1);
        let max_body = config
            .max_call_body_bytes
            .unwrap_or(server.config().max_body_bytes);
        let peers = Arc::new(Mutex::new(HashMap::new()));
        let rt = rpc_handle.runtime().clone();

        let dispatch_hub = Arc::clone(&hub);
        let dispatch_peers = Arc::clone(&peers);
        let dispatch_abort = rt
            .spawn(run_dispatch_loop(
                events,
                rpc_handle,
                server,
                dispatch_hub,
                dispatch_peers,
                max_concurrent,
                max_body,
            ))
            .abort_handle();

        Ok(Self {
            hub,
            peers,
            dispatch_abort,
        })
    }

    /// Returns a reference to the attached [`TagInvalidationHub`].
    #[inline]
    pub fn hub(&self) -> &Arc<TagInvalidationHub> {
        &self.hub
    }

    /// Stops the dispatch loop and aborts all in-flight RPC handler tasks across all peers.
    pub fn shutdown(&self) {
        self.dispatch_abort.abort();
        let drained: Vec<PeerRpcState> = self
            .peers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, p)| p)
            .collect();
        for peer in drained {
            abort_all_in_flight(&peer.in_flight);
        }
    }
}

impl Drop for WireRpcServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn abort_all_in_flight(in_flight: &Mutex<HashMap<u32, Option<AbortHandle>>>) {
    let handles: Vec<AbortHandle> = in_flight
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .drain()
        .filter_map(|(_, h)| h)
        .collect();
    for h in handles {
        h.abort();
    }
}

async fn run_dispatch_loop<S, U, A, C>(
    mut events: mpsc::Receiver<NvWirePeerEvent>,
    rpc_handle: NvWireRpcHandle,
    server: Server<S, U, A, C>,
    hub: Arc<TagInvalidationHub>,
    peers: Arc<Mutex<HashMap<u32, PeerRpcState>>>,
    max_concurrent: usize,
    max_body_bytes: usize,
) where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
{
    let next_seq = Arc::new(AtomicU32::new(1));
    while let Some(event) = events.recv().await {
        match event {
            NvWirePeerEvent::PeerConnected {
                session_id,
                bearer_token,
                ..
            } => {
                let default_auth = make_bearer_header(&bearer_token).ok();
                hub.on_peer_connected(session_id, bearer_token);
                let replaced = peers.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    session_id,
                    PeerRpcState {
                        default_auth,
                        in_flight: Arc::new(Mutex::new(HashMap::new())),
                    },
                );
                if let Some(old) = replaced {
                    abort_all_in_flight(&old.in_flight);
                }
            }
            NvWirePeerEvent::PeerDisconnected { session_id } => {
                if let Some(old) = peers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&session_id)
                {
                    abort_all_in_flight(&old.in_flight);
                }
                hub.on_peer_disconnected(session_id);
            }
            NvWirePeerEvent::Frame { session_id, frame } => {
                let _ = hub.flush_peer(session_id);
                if frame.channel == NvWireChannel::Rpc || frame.kind == NvWireKind::Rpc {
                    handle_rpc_frame(
                        session_id,
                        frame.payload,
                        &rpc_handle,
                        &server,
                        &hub,
                        &peers,
                        &next_seq,
                        max_concurrent,
                        max_body_bytes,
                    );
                } else if frame.channel == NvWireChannel::Push || frame.kind == NvWireKind::Push {
                    handle_push_frame(session_id, &frame.payload, &hub);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_rpc_frame<S, U, A, C>(
    session_id: u32,
    payload: Vec<u8>,
    rpc_handle: &NvWireRpcHandle,
    server: &Server<S, U, A, C>,
    hub: &Arc<TagInvalidationHub>,
    peers: &Arc<Mutex<HashMap<u32, PeerRpcState>>>,
    next_seq: &Arc<AtomicU32>,
    max_concurrent: usize,
    max_body_bytes: usize,
) where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
{
    let payload_bytes = Bytes::from(payload);
    let Ok(msg) = RpcMessageView::decode(&payload_bytes, max_body_bytes) else {
        return;
    };
    match msg {
        RpcMessageView::Cancel { call_id } => {
            let in_flight = peers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&session_id)
                .map(|p| Arc::clone(&p.in_flight));
            if let Some(map) = in_flight
                && let Some(Some(abort)) = map.lock().unwrap_or_else(|e| e.into_inner()).remove(&call_id)
            {
                abort.abort();
            }
        }
        RpcMessageView::Reply(_) => {}
        RpcMessageView::Call(call) => {
            let (default_auth, in_flight) = {
                let guard = peers.lock().unwrap_or_else(|e| e.into_inner());
                let Some(peer) = guard.get(&session_id) else {
                    return;
                };
                (peer.default_auth.clone(), Arc::clone(&peer.in_flight))
            };

            let mut headers = HeaderMap::new();
            if let Some(auth) = default_auth {
                headers.insert(AUTHORIZATION, auth);
            }
            for (name, val) in call.headers() {
                let Ok(hdr_name) = HeaderName::from_bytes(name.as_bytes()) else {
                    send_protocol_error_reply(
                        rpc_handle,
                        next_seq,
                        session_id,
                        call.call_id,
                        RpcStatus::InvalidArgument,
                        "invalid RPC header name",
                    );
                    return;
                };
                let Ok(hdr_val) = HeaderValue::from_bytes(val) else {
                    send_protocol_error_reply(
                        rpc_handle,
                        next_seq,
                        session_id,
                        call.call_id,
                        RpcStatus::InvalidArgument,
                        "invalid RPC header value",
                    );
                    return;
                };
                headers.insert(hdr_name, hdr_val);
            }

            {
                let mut map = in_flight.lock().unwrap_or_else(|e| e.into_inner());
                if map.contains_key(&call.call_id) {
                    drop(map);
                    send_protocol_error_reply(
                        rpc_handle,
                        next_seq,
                        session_id,
                        call.call_id,
                        RpcStatus::InvalidArgument,
                        "duplicate active RPC call_id",
                    );
                    return;
                }
                if map.len() >= max_concurrent {
                    drop(map);
                    send_protocol_error_reply(
                        rpc_handle,
                        next_seq,
                        session_id,
                        call.call_id,
                        RpcStatus::TooManyRequests,
                        "per-peer concurrent RPC limit exceeded",
                    );
                    return;
                }
                map.insert(call.call_id, None);
            }

            let call_id = call.call_id;
            let proc_id = call.proc_id;
            let body = payload_bytes.slice(call.body_offset..);
            let task_server = server.clone();
            let task_hub = Arc::clone(hub);
            let task_handle = rpc_handle.clone();
            let task_seq = Arc::clone(next_seq);
            let task_in_flight = Arc::clone(&in_flight);

            let abort_handle = rpc_handle
                .runtime()
                .spawn(async move {
                    let _guard = InFlightGuard {
                        in_flight: task_in_flight,
                        call_id,
                    };
                    let (reply, invalidated) =
                        task_server.execute_raw_rpc(proc_id, headers, body).await;
                    // Publish committed action invalidations BEFORE awaiting `send_to_peer` so
                    // caller disconnect/cancel mid-write never drops invalidations for other peers.
                    if let Some(sink) = invalidated {
                        let _ = task_hub.publish(
                            sink.as_slice(),
                            sink.is_overflow_all(),
                            Some(session_id),
                        );
                    }
                    let max_wire = task_handle.max_frame_bytes();
                    let mut reply_payload =
                        Vec::with_capacity(12 + reply.invalidated_tags.len() * 8 + reply.body.len());
                    let framed_reply = encode_rpc_reply_into(
                        call_id,
                        reply.http_status,
                        reply.kind,
                        &reply.invalidated_tags,
                        reply.invalidate_all,
                        &reply.body,
                        &mut reply_payload,
                    )
                    .ok()
                    .and_then(|()| {
                        let seq = task_seq.fetch_add(1, Ordering::Relaxed);
                        let mut framed = Vec::with_capacity(reply_payload.len() + 24);
                        frame_rpc_payload_limited_into(seq, &reply_payload, max_wire, &mut framed)
                            .ok()
                            .map(|()| Bytes::from(framed))
                    });
                    if let Some(bytes) = framed_reply {
                        let _ = task_handle.send_to_peer(session_id, bytes).await;
                    } else if let Some(err_bytes) = build_protocol_error_reply_frame(
                        &task_seq,
                        call_id,
                        RpcStatus::PayloadTooLarge,
                        "RPC reply exceeds wire max_frame_bytes",
                        max_wire,
                    ) {
                        let _ = task_handle.send_to_peer(session_id, err_bytes).await;
                    }
                })
                .abort_handle();

            let mut map = in_flight.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(slot) = map.get_mut(&call_id) {
                *slot = Some(abort_handle);
            } else {
                // Cancelled or completed before we stored the abort handle.
                abort_handle.abort();
            }
        }
    }
}

fn handle_push_frame(session_id: u32, payload: &[u8], hub: &TagInvalidationHub) {
    let Ok(msg) = PushMessageView::decode(payload) else {
        return;
    };
    match msg {
        PushMessageView::Subscribe(tags) => {
            let _ = hub.subscribe(session_id, tags.tags());
        }
        PushMessageView::Unsubscribe(tags) => {
            let _ = hub.unsubscribe(session_id, tags.tags());
        }
        PushMessageView::Sync(sync) => {
            let _ = hub.sync_peer(
                session_id,
                sync.tags.tags(),
                sync.subscribe_all,
                sync.server_epoch,
                sync.last_seq,
            );
        }
        PushMessageView::Invalidate(_) => {}
    }
}

fn build_protocol_error_reply_frame(
    next_seq: &AtomicU32,
    call_id: u32,
    status: RpcStatus,
    message: &str,
    max_wire_bytes: usize,
) -> Option<Bytes> {
    let body = encode_protocol_error_json(status, message);
    let mut payload = Vec::with_capacity(12 + body.len());
    encode_rpc_reply_into(
        call_id,
        status.http_status(),
        ReplyKind::Protocol,
        &[],
        false,
        &body,
        &mut payload,
    )
    .ok()?;
    let seq = next_seq.fetch_add(1, Ordering::Relaxed);
    let mut framed = Vec::with_capacity(payload.len() + 24);
    frame_rpc_payload_limited_into(seq, &payload, max_wire_bytes, &mut framed).ok()?;
    Some(Bytes::from(framed))
}

fn send_protocol_error_reply(
    rpc_handle: &NvWireRpcHandle,
    next_seq: &AtomicU32,
    session_id: u32,
    call_id: u32,
    status: RpcStatus,
    message: &str,
) {
    if let Some(bytes) = build_protocol_error_reply_frame(
        next_seq,
        call_id,
        status,
        message,
        rpc_handle.max_frame_bytes(),
    ) {
        let _ = rpc_handle.try_send_to_peer(session_id, bytes);
    }
}
