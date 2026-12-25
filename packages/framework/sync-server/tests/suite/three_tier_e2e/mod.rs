//! End-to-end 3-tier heterogeneous multiplayer + SDUI test suite (`nativeview-sync-server`).
//!
//! Covers:
//! 1. Stage-2 HTML DSD projection guarantees (HTTP/1.1 PRG `303`, CSP `style_nonce`,
//!    `StreamSlotRole::Input` immutability, `max_live_updates` compaction cap -> `303`).
//! 2. WebSocket CSWSH + `AuthResolver` upgrade policy (`403`/`401` BEFORE `101 Switching Protocols`).
//! 3. Bounded per-peer reliable outbound backpressure (`needs_keyframe` / `needs_digest`), slow-peer
//!    eviction, and 1-slot coalesced WSS presence mailbox (`LatestBytesSlot`).
//! 4. Live loopback 3-tier heterogeneous room:
//!    - Peer A: Offline-first CRDT (`WireSyncTransport` over QUIC) + 30 Hz cursor burst + abrupt drop.
//!    - Peer B: Thin `NV02` client (`ReconnectingWireClient` + `StoreWireReplica<HeadlessBackend>` +
//!      `WireResyncState`) dispatching upstream `EventBatch` press into server `Room::doc`.
//!    - Peer C: Zero-JS HTML DSD browser over real loopback HTTP/2 + `nativeview-server` `FormRoute`
//!      (`403` CSRF -> `204` live `<slot>` deltas -> 0 cursor updates -> compaction cap -> `303` ->
//!      HTTP/1.1 degradation).

use core::pin::Pin;
use core::sync::atomic::{AtomicBool, Ordering};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use http::header::{CONTENT_TYPE, LOCATION, ORIGIN};
use http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::{BodyExt as _, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::{
    FormActionResponse, NV_STREAM_END_TRAILER, StreamingMode, WebBackend,
};
use nativeview_engine::StoreWireReplica;
use nativeview_rpc::{
    CONTENT_TYPE_FORM_URLENCODED, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs,
    RpcStatus, procedures,
};
use nativeview_server::{
    AnonymousAuth, AuthError, AuthResolver, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig,
    extract_cookie_value,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, RealizationOrder};
use nativeview_sync::{
    PeerId, RoomConfig, RoomId, RoomStatus, SyncCounterKey, SyncKey, SyncListKey,
};
use nativeview_sync_server::{
    HtmlDsdConfig, HtmlDsdProjection, PeerConnectInfo, RoomRegistry, SyncLiveHttpConfig,
    SyncLiveHttpService, SyncWireServer, SyncWireServerConfig, SyncWsUpgradePolicy,
    UiHostAppFactory, UiHostPool, UiHostPoolConfig, UiProjection, WireSyncTransport,
};
use nativeview_sync_view::{
    LiveInputSlot, LiveSlot, RoomHandle, RoomProvider, use_presence_reader, use_synced_counter,
    use_synced_list, use_synced_state,
};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent};
use nativeview_test_support::text::live_texts;
use nativeview_view::{AriaProps, Node, ReactiveSurface, Text};
use nativeview_web_html::{StreamBoundary, StreamSlotRole};
use nativeview_wire::{
    DEFAULT_MAX_WIRE_FRAME_BYTES, NV_WIRE_FLAG_DATAGRAM, NvWireChannel, NvWireClient,
    NvWireClientConfig, NvWireFrame, NvWireKind, NvWireServer, NvWireServerConfig,
    NvWireServerEvent, NvWireTransportError, NvWireTransportKind, NvWireUri, ReconnectConfig,
    ReconnectingWireClient, WireInboundItem, WireResyncState,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const TITLE_KEY: SyncKey<String> = SyncKey::of("board.title");
const BLOCKS_KEY: SyncListKey<String> = SyncListKey::of("board.blocks");
const CLICKS_KEY: SyncCounterKey = SyncCounterKey::of("board.clicks");

fn test_surface_id() -> SurfaceId {
    SurfaceId::from_raw(1).expect("surface id 1")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

fn find_pressable_node(store: &NodeStore) -> Option<NodeId> {
    store.live_nodes().find(|&id| {
        store
            .try_row::<Accessibility>(id)
            .is_some_and(|row| row.role() == Some(AriaRole::Button))
    })
}

fn make_board_surface(room: RoomHandle) -> ReactiveSurface {
    ReactiveSurface::new(test_surface_id(), move || {
        RoomProvider::new(room, || {
            let title = use_synced_state(TITLE_KEY, || "Initial Title".to_owned());
            let blocks = use_synced_list::<String>(BLOCKS_KEY);
            let clicks = use_synced_counter(CLICKS_KEY);
            let presence = use_presence_reader::<String>();
            Node::new().children((
                LiveSlot::new("board-output").children((
                    Text(move || format!("title={}", *title.get())),
                    Text(move || {
                        let items = blocks.items();
                        let summary = items
                            .iter()
                            .map(|item| item.value.as_str())
                            .collect::<Vec<_>>();
                        format!("blocks={}", summary.join(","))
                    }),
                    Text(move || format!("clicks={}", clicks.value())),
                    Text(move || format!("online={}", presence.online_count())),
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Button))
                        .on_press(move |_| {
                            clicks.increment(1);
                            let _ = blocks.push("Clicked by Peer B".to_owned());
                        })
                        .child(Text("Bump")),
                )),
                LiveInputSlot::new("title-input").child(Text("Editor Form Input")),
            ))
        })
    })
}

// ============================================================================
// Form action procedure wired through `nativeview-server` `FormRoute`
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct UpdateTitleReq {
    #[n(0)]
    title: String,
}

impl FormDecode for UpdateTitleReq {
    fn from_form(form: &FormPairs) -> Result<Self, FieldErrors> {
        let mut errs = FieldErrors::new();
        let title = form.get("title").unwrap_or("").trim().to_owned();
        if title.is_empty() {
            errs.push("title", "title must not be empty");
        }
        errs.into_result(Self { title })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
#[cbor(map)]
struct UpdateTitleRes {
    #[n(0)]
    ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
enum BoardErr {
    #[n(0)]
    RoomUnavailable,
}

impl DomainStatus for BoardErr {
    fn rpc_status(&self) -> RpcStatus {
        RpcStatus::Unavailable
    }
}

procedures! {
    action UpdateTitle = "board.v1.Room/UpdateTitle" (UpdateTitleReq) -> UpdateTitleRes, BoardErr;
}

#[derive(Clone)]
struct BoardHttpState {
    sync_wire: Arc<SyncWireServer>,
    room_id: RoomId,
}

/// Spawns ONE real production `nativeview_http_hyper::serve_service_with_shutdown` listener serving BOTH
/// HTTP/1.1 AND HTTP/2 (`auto::Builder`) concurrently on the same socket!
async fn spawn_prod_http_server<S>(service: S) -> (SocketAddr, tokio::sync::oneshot::Sender<()>)
where
    S: hyper::service::Service<
            Request<hyper::body::Incoming>,
            Response = http::Response<nativeview_http_hyper::HttpBody>,
            Error = core::convert::Infallible,
        > + Clone
        + Send
        + Sync
        + 'static,
    S::Future: Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind prod http");
    let addr = listener.local_addr().expect("prod http addr");
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = nativeview_http_hyper::serve_service_with_shutdown(listener, service, async move {
            let _ = rx.await;
        })
        .await;
    });
    (addr, tx)
}

fn extract_cookie_pair(resp: &http::Response<hyper::body::Incoming>, name: &str) -> Option<String> {
    for val in resp.headers().get_all(http::header::SET_COOKIE) {
        if let Ok(s) = val.to_str()
            && let Some(first) = s.split(';').next()
            && let Some((k, v)) = first.split_once('=')
            && k.trim() == name
            && !v.trim().is_empty()
        {
            return Some(format!("{k}={v}"));
        }
    }
    None
}

/// Reads the body until it contains `needle`. One write can arrive as several HTTP/2 frames.
async fn read_body_until(
    body: &mut hyper::body::Incoming,
    needle: &str,
    timeout: Duration,
) -> Option<String> {
    let mut html = String::new();
    while !html.contains(needle) {
        html.push_str(&read_body_chunk_timeout(body, timeout).await?);
    }
    Some(html)
}

async fn read_body_chunk_timeout(
    body: &mut hyper::body::Incoming,
    timeout: Duration,
) -> Option<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            return None;
        }
        match tokio::time::timeout(rem, body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data()
                    && !data.is_empty()
                {
                    return Some(String::from_utf8_lossy(&data).into_owned());
                }
            }
            _ => return None,
        }
    }
}

mod backpressure;
mod dsd_and_upgrade;
mod heterogeneous_room;
