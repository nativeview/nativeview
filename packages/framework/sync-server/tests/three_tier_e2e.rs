#![cfg(feature = "dioxus")]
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
use dioxus_core::Element;
use futures_util::{SinkExt as _, StreamExt as _};
use http::header::{CONTENT_TYPE, LOCATION, ORIGIN};
use http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::{BodyExt as _, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::{FormActionResponse, StreamingMode, WebBackend, NV_STREAM_END_TRAILER};
use nativeview_dioxus::prelude::*;
use nativeview_engine::StoreWireReplica;
use nativeview_rpc::{
    procedures, CborCodec, DomainStatus, FieldErrors, FormDecode, FormPairs, RpcStatus,
    CONTENT_TYPE_FORM_URLENCODED,
};
use nativeview_server::{
    extract_cookie_value, AnonymousAuth, AuthError, AuthResolver, CsrfPolicy, Cx, RpcRegistry,
    Server, ServerConfig,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, RealizationOrder};
use nativeview_sync::{
    PeerId, RoomConfig, RoomId, RoomStatus, SyncCounterKey, SyncKey, SyncListKey,
};
use nativeview_sync_dioxus::{
    use_presence_reader, use_synced_counter, use_synced_list, use_synced_state, LiveInputSlot,
    LiveSlot, RoomHandle, RoomProvider,
};
use nativeview_sync_server::{
    extract_upgrade_principal, HtmlDsdConfig, HtmlDsdProjection, RoomRegistry, SyncLiveHttpConfig,
    SyncLiveHttpService, SyncWireServer, SyncWireServerConfig, SyncWsUpgradePolicy,
    UiHostAppFactory, UiHostPool, UiHostPoolConfig, UiProjection, WireSyncTransport,
};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent};
use nativeview_web_html::{StreamBoundary, StreamSlotRole};
use nativeview_wire::{
    NvWireChannel, NvWireClient, NvWireClientConfig, NvWireFrame, NvWireKind, NvWireServer,
    NvWireServerConfig, NvWireServerEvent, NvWireTransportError, NvWireTransportKind,
    NvWireUri, ReconnectConfig, ReconnectingWireClient, WireInboundItem, WireResyncState,
    DEFAULT_MAX_WIRE_FRAME_BYTES, NV_WIRE_FLAG_DATAGRAM,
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

fn collect_store_text(store: &NodeStore) -> String {
    let mut out = String::new();
    for id in store.live_nodes() {
        if let Some(t) = store.try_row::<TextContent>(id) {
            out.push_str(t.text());
            out.push('|');
        }
    }
    out
}

fn find_pressable_node(store: &NodeStore) -> Option<NodeId> {
    store.live_nodes().find(|&id| {
        store
            .try_row::<Accessibility>(id)
            .is_some_and(|row| row.role() == Some(AriaRole::Button))
    })
}

#[derive(Clone)]
struct BoardAppProps {
    room: RoomHandle,
}

impl PartialEq for BoardAppProps {
    fn eq(&self, other: &Self) -> bool {
        self.room == other.room
    }
}

fn board_root(props: BoardAppProps) -> Element {
    rsx! {
        RoomProvider {
            room: props.room,
            BoardView {}
        }
    }
}

#[component]
fn BoardView() -> Element {
    let title = use_synced_state(TITLE_KEY, || "Initial Title".to_owned());
    let blocks = use_synced_list::<String>(BLOCKS_KEY);
    let clicks = use_synced_counter(CLICKS_KEY);
    let presence = use_presence_reader::<String>();

    let title_str = title.get();
    let items = blocks.items();
    let click_val = clicks.value();
    let online = presence.online_count();
    let block_summary = items
        .iter()
        .map(|item| item.value.as_str())
        .collect::<Vec<_>>()
        .join(",");

    let clicks_press = clicks;
    let blocks_press = blocks;

    rsx! {
        view {
            LiveSlot {
                id: "board-output".to_owned(),
                text { "title={title_str}" }
                text { "blocks={block_summary}" }
                text { "clicks={click_val}" }
                text { "online={online}" }
                button {
                    onpress: move |_| {
                        clicks_press.increment(1);
                        let _ = blocks_press.push("Clicked by Peer B".to_owned());
                    },
                    text { "Bump" }
                }
            }
            LiveInputSlot {
                id: "title-input".to_owned(),
                text { "Editor Form Input" }
            }
        }
    }
}

fn make_board_surface(room: RoomHandle) -> DioxusSurface {
    DioxusSurface::new_with_props(test_surface_id(), board_root, BoardAppProps { room })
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

// ============================================================================
// 1. Ported Stage-2 HTML DSD Projection Tests
// ============================================================================

#[test]
fn html_dsd_http1_degrades_to_closed_prg_shell_and_303() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let child_id;
    {
        let mut tx = store.tx();
        let slot = tx.create();
        tx.edit::<StreamBoundary>(slot)
            .stream_slot("counter")
            .slot_role(Some(StreamSlotRole::Output));
        child_id = tx.create();
        tx.edit::<TextContent>(child_id).text("Count: 0");
        tx.set_children(slot, &[child_id]);
        tx.set_children(NodeId::ROOT, &[slot]);
        tx.commit_into(&mut changes);
    }

    let cfg = HtmlDsdConfig::negotiated(false, true)
        .with_title("HTTP/1.1 Degrade")
        .try_with_compaction_redirect("/board")
        .expect("valid same-origin redirect");
    assert_eq!(cfg.mode, StreamingMode::AsyncSsrWithPrgFallback);

    let mut proj = HtmlDsdProjection::new(WebBackend::new(), cfg);
    let init = proj
        .emit_initial(&store)
        .expect("emit_initial")
        .expect("initial output");
    let html = std::str::from_utf8(init.as_bytes()).expect("utf8");

    assert!(html.contains("data-nv-stream-host=\"prg-fallback\""));
    assert!(!html.contains("name=\"nv-sink\""));
    assert!(!html.contains("data-nv-live-slots"));
    assert!(html.ends_with(NV_STREAM_END_TRAILER));
    assert!(!html.contains("<script"));
    assert!(!proj.is_live_active());
    assert!(proj.is_closed());
    assert_eq!(proj.form_target_attr(), None);
    assert_eq!(
        proj.form_action_response(),
        FormActionResponse::SeeOther303 {
            location: "/board".to_owned()
        }
    );

    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(child_id).text("Count: 1");
        tx.commit_into(&mut changes);
    }
    assert!(proj.emit_commit(&store, &changes).expect("closed commit").is_none());
}

#[test]
fn html_dsd_csp_style_nonce_input_immutability_and_compaction_cap() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let out_child;
    let in_child;
    {
        let mut tx = store.tx();
        let out_slot = tx.create();
        tx.edit::<StreamBoundary>(out_slot)
            .stream_slot("status")
            .slot_role(Some(StreamSlotRole::Output));
        out_child = tx.create();
        tx.edit::<TextContent>(out_child).text("Initial Status");
        tx.set_children(out_slot, &[out_child]);

        let in_slot = tx.create();
        tx.edit::<StreamBoundary>(in_slot)
            .stream_slot("composer")
            .slot_role(Some(StreamSlotRole::Input));
        in_child = tx.create();
        tx.edit::<TextContent>(in_child).text("User Draft");
        tx.set_children(in_slot, &[in_child]);

        tx.set_children(NodeId::ROOT, &[out_slot, in_slot]);
        tx.commit_into(&mut changes);
    }

    let live_flag = Arc::new(AtomicBool::new(false));
    let cfg = HtmlDsdConfig::negotiated(true, true)
        .with_title("CSP Nonce Live")
        .with_style_nonce("nonce-abc123")
        .with_max_live_updates(2)
        .try_with_compaction_redirect("/board/reload")
        .expect("valid redirect");
    let mut proj = HtmlDsdProjection::with_live_flag(WebBackend::new(), cfg, Arc::clone(&live_flag));

    let init = proj
        .emit_initial(&store)
        .expect("emit_initial")
        .expect("initial");
    let shell = std::str::from_utf8(init.as_bytes()).expect("utf8");
    assert!(shell.contains("<style data-nv-base nonce=\"nonce-abc123\">"));
    assert!(shell.contains("<style data-nv-live-slots nonce=\"nonce-abc123\">"));
    assert!(shell.contains("name=\"nv-sink\""));
    assert!(!shell.contains("<script"));
    assert!(live_flag.load(Ordering::Acquire));
    assert_eq!(proj.form_action_response(), FormActionResponse::NoContent204);

    // Mutate ONLY the Input slot -> MUST emit None and keep live_update_count == 0.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(in_child).text("User Typed More");
        tx.commit_into(&mut changes);
    }
    assert!(proj.emit_commit(&store, &changes).expect("input commit").is_none());
    assert_eq!(proj.live_update_count(), 0);
    assert!(live_flag.load(Ordering::Acquire));

    // Update 1 on Output slot -> emits Commit chunk, still active.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(out_child).text("Status 1");
        tx.commit_into(&mut changes);
    }
    let chunk1 = proj
        .emit_commit(&store, &changes)
        .expect("output commit 1")
        .expect("chunk1");
    let c1_html = std::str::from_utf8(chunk1.as_bytes()).expect("utf8");
    assert!(c1_html.contains("slot=\"nv-slot-status\""));
    assert!(c1_html.contains("Status 1"));
    assert!(!c1_html.contains("composer"));
    assert!(!proj.needs_compaction());
    assert!(live_flag.load(Ordering::Acquire));
    assert_eq!(proj.live_update_count(), 1);

    // Update 2 hits max_live_updates == 2 -> emits Final with trailer and flips live_active -> false!
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(out_child).text("Status 2");
        tx.commit_into(&mut changes);
    }
    let chunk2 = proj
        .emit_commit(&store, &changes)
        .expect("output commit 2")
        .expect("chunk2");
    assert!(matches!(chunk2, nativeview_sync_server::ProjectionOutput::Final(_)));
    let c2_html = std::str::from_utf8(chunk2.as_bytes()).expect("utf8");
    assert!(c2_html.contains("Status 2"));
    assert!(c2_html.ends_with(NV_STREAM_END_TRAILER));
    assert!(proj.needs_compaction());
    assert!(proj.is_closed());
    assert!(!live_flag.load(Ordering::Acquire));
    assert_eq!(
        proj.form_action_response(),
        FormActionResponse::SeeOther303 {
            location: "/board/reload".to_owned()
        }
    );
}

// ============================================================================
// 2. WebSocket CSWSH + AuthResolver Upgrade Policy Tests
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
struct CookieUser {
    name: String,
}

#[derive(Clone)]
struct CookieAuth;

impl AuthResolver<(), CookieUser> for CookieAuth {
    fn try_resolve_sync(
        &self,
        _state: &(),
        headers: &HeaderMap,
    ) -> Option<Result<CookieUser, AuthError>> {
        match extract_cookie_value(headers, "nv_sid") {
            Some("valid-session") => Some(Ok(CookieUser {
                name: "alice".to_owned(),
            })),
            _ => Some(Err(AuthError::unauthenticated("missing or invalid session cookie"))),
        }
    }

    fn resolve<'a>(
        &'a self,
        state: &'a (),
        headers: &'a HeaderMap,
    ) -> Pin<Box<dyn core::future::Future<Output = Result<CookieUser, AuthError>> + Send + 'a>>
    {
        let res = self
            .try_resolve_sync(state, headers)
            .unwrap_or_else(|| Err(AuthError::unauthenticated("no auth")));
        Box::pin(async move { res })
    }
}

async fn raw_ws_upgrade_status(addr: SocketAddr, extra_headers: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("tcp connect");
    let req = format!(
        "GET /wire HTTP/1.1\r\n\
         Host: localhost\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\
         {extra_headers}\r\n"
    );
    stream.write_all(req.as_bytes()).await.expect("write upgrade");
    let mut buf = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .expect("read status")
        .expect("read ok");
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_upgrade_policy_rejects_cross_origin_cswsh_before_101_and_allows_same_origin() {
    let csrf = CsrfPolicy::allow_origins(["http://localhost", "http://127.0.0.1"]);
    let policy = SyncWsUpgradePolicy::new((), CookieAuth, csrf).into_arc();

    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("addr"),
        "127.0.0.1:0".parse().expect("addr"),
        "wire-hello-token",
    )
    .with_ws_upgrade_policy(policy);
    cfg.allow_plain_loopback_ws = true;

    let server = NvWireServer::bind_async(cfg).await.expect("bind wire server");
    let mut events_rx = server.take_server_events().expect("take server events");
    let ws_addr = server.wss_addr();

    // 1. Cross-origin Origin header with valid cookie -> 403 Forbidden BEFORE 101!
    let evil_resp = raw_ws_upgrade_status(
        ws_addr,
        "Origin: https://evil.example\r\nSec-Fetch-Site: cross-site\r\nCookie: nv_sid=valid-session\r\n",
    )
    .await;
    assert!(
        evil_resp.starts_with("HTTP/1.1 403"),
        "expected HTTP 403 on cross-origin CSWSH attempt, got: {evil_resp}"
    );

    // 2. Same-origin Origin but Sec-Fetch-Site: cross-site -> 403 Forbidden BEFORE 101!
    let cross_site_resp = raw_ws_upgrade_status(
        ws_addr,
        "Origin: http://localhost\r\nSec-Fetch-Site: cross-site\r\nCookie: nv_sid=valid-session\r\n",
    )
    .await;
    assert!(
        cross_site_resp.starts_with("HTTP/1.1 403"),
        "expected HTTP 403 on cross-site Fetch-Metadata, got: {cross_site_resp}"
    );

    // 3. Same-origin Origin + invalid cookie -> 401 Unauthorized BEFORE 101!
    let unauth_resp = raw_ws_upgrade_status(
        ws_addr,
        "Origin: http://localhost\r\nSec-Fetch-Site: same-origin\r\nCookie: nv_sid=wrong\r\n",
    )
    .await;
    assert!(
        unauth_resp.starts_with("HTTP/1.1 401"),
        "expected HTTP 401 on invalid cookie, got: {unauth_resp}"
    );
    assert_eq!(server.peer_count(), 0);

    // 4. Same-origin + valid session cookie -> 101 + HelloAck + CookieUser principal attached!
    let uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: None,
        wss_port: Some(ws_addr.port()),
        token: "wire-hello-token".to_owned(),
        cert_sha256: None,
        transport: NvWireTransportKind::Ws,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let client_cfg = NvWireClientConfig::new("wire-hello-token", "ws-cookie-peer")
        .with_ws_header("Origin", "http://localhost")
        .with_ws_header("Sec-Fetch-Site", "same-origin")
        .with_ws_header("Cookie", "nv_sid=valid-session");
    let client = NvWireClient::connect_uri_async(&uri, &client_cfg)
        .await
        .expect("same-origin cookie WS client must connect");

    let ev = tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("event timeout")
        .expect("event present");
    match ev {
        NvWireServerEvent::PeerConnected {
            upgrade_context, ..
        } => {
            let user = extract_upgrade_principal::<CookieUser>(upgrade_context.as_ref())
                .expect("UpgradePrincipal<CookieUser> attached");
            assert_eq!(user.name, "alice");
        }
        other => panic!("expected PeerConnected, got {other:?}"),
    }

    drop(client);
    server.shutdown();
}

// ============================================================================
// 3. Bounded Backpressure, Slow-Peer Eviction & 1-Slot WSS Presence Coalescing
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wire_server_bounded_backpressure_evicts_slow_peer_and_coalesces_wss_presence() {
    let mut cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("addr"),
        "127.0.0.1:0".parse().expect("addr"),
        "bp-token",
    )
    .with_peer_outbound_cap(4)
    .with_slow_peer_timeout(Duration::from_millis(150));
    cfg.allow_plain_loopback_ws = true;

    let server = NvWireServer::bind_async(cfg).await.expect("bind");
    let mut events_rx = server.take_server_events().expect("take events");
    let ws_addr = server.wss_addr();

    // Connect a raw tokio-tungstenite client that completes Hello/HelloAck and then STOPS reading!
    let ws_url = format!("ws://127.0.0.1:{}/wire", ws_addr.port());
    let (mut ws_stream, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("ws connect");

    let mut session = nativeview_wire::NvWireClientSession::new("bp-token", "stalled-ws-peer");
    let hello = session.build_hello().expect("hello");
    ws_stream
        .send(tokio_tungstenite::tungstenite::Message::Binary(hello.into()))
        .await
        .expect("send hello");

    // Read HelloAck so the peer is fully registered, then STOP reading!
    let ack_msg = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .expect("ack timeout")
        .expect("ack item")
        .expect("ack ok");
    assert!(matches!(
        ack_msg,
        tokio_tungstenite::tungstenite::Message::Binary(_)
    ));

    let peer_sid = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("connected timeout")
        .expect("connected")
    {
        NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
        other => panic!("expected PeerConnected, got {other:?}"),
    };

    // First test 1-slot presence coalescing while the peer is alive: blast 25 presence frames
    // rapidly so LatestBytesSlot overwrites stale frames instead of queuing 25 frames!
    for seq in 1..=25u32 {
        let pframe = NvWireFrame::new(NvWireKind::Presence, seq, vec![seq as u8; 32])
            .with_channel(NvWireChannel::Presence);
        let _ = server.send_datagram_to_peer(peer_sid, &pframe);
    }

    // Saturate the TCP send buffer + 4-slot bounded reliable channel with 64 KiB payloads so
    // `try_enqueue_reliable` hits Full, sets `needs_digest` + `needs_keyframe`, and eventually
    // evicts the stalled peer past `slow_peer_timeout` (150ms)!
    let big_delta = NvWireFrame::new(NvWireKind::CommandDelta, 1, vec![0xAB; 64 * 1024])
        .with_channel(NvWireChannel::UiScene);
    let big_sync = NvWireFrame::new(NvWireKind::CrdtDelta, 2, vec![0xCD; 64 * 1024])
        .with_channel(NvWireChannel::StateSync);
    let big_delta_bytes = Bytes::from(big_delta.encode().expect("encode delta"));
    let big_sync_bytes = Bytes::from(big_sync.encode().expect("encode sync"));

    let mut saw_backpressure = false;
    let mut saw_needs_keyframe = false;
    let mut saw_needs_digest = false;
    let deadline = Instant::now() + Duration::from_secs(3);

    // First saturate the TCP send buffer + 4-slot bounded reliable channel tightly without sleep
    // so BOTH `CommandDelta` (`needs_keyframe`) and `CrdtDelta` (`needs_digest`) deterministically
    // hit `Full` before `slow_peer_timeout` (150ms) evicts the peer.
    for _ in 0..256 {
        if let Err(NvWireTransportError::Backpressure(_)) = server.send_raw_reliable_to_peer(
            peer_sid,
            NvWireKind::CommandDelta,
            big_delta_bytes.clone(),
        ) {
            saw_backpressure = true;
            if server.peer_needs_keyframe(peer_sid) {
                saw_needs_keyframe = true;
            }
        }
        if let Err(NvWireTransportError::Backpressure(_)) = server.send_raw_reliable_to_peer(
            peer_sid,
            NvWireKind::CrdtDelta,
            big_sync_bytes.clone(),
        ) {
            saw_backpressure = true;
            if server.take_peer_needs_digest(peer_sid) {
                saw_needs_digest = true;
            }
        }
        if saw_needs_keyframe && saw_needs_digest {
            break;
        }
    }

    while Instant::now() < deadline {
        // Continue pushing `CrdtDelta` frames (not short-circuited by `needs_keyframe`) so the
        // unread TCP socket buffer actually saturates on loopback and triggers `slow_peer_timeout`.
        for _ in 0..8 {
            let _ = server.send_raw_reliable_to_peer(
                peer_sid,
                NvWireKind::CrdtDelta,
                big_sync_bytes.clone(),
            );
        }
        if server.metrics().slow_peers_evicted >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    let metrics = server.metrics();
    assert!(saw_backpressure, "expected bounded channel Backpressure error");
    assert!(
        saw_needs_keyframe && saw_needs_digest,
        "expected BOTH needs_keyframe ({saw_needs_keyframe}) AND needs_digest ({saw_needs_digest}) on bounded channel overflow"
    );
    assert!(metrics.dropped_outbound > 0, "expected dropped_outbound > 0");
    assert_eq!(
        metrics.slow_peers_evicted, 1,
        "expected stalled peer to be evicted exactly once past slow_peer_timeout"
    );

    // Wait for PeerDisconnected event after eviction.
    let mut saw_disconnected = false;
    let disc_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < disc_deadline {
        if let Ok(Some(ev)) =
            tokio::time::timeout(Duration::from_millis(200), events_rx.recv()).await
            && matches!(
                ev,
                NvWireServerEvent::PeerDisconnected { session_id } if session_id == peer_sid
            )
        {
            saw_disconnected = true;
            break;
        }
    }
    assert!(saw_disconnected, "expected PeerDisconnected after eviction");

    // Now verify 1-slot coalescing on a slow WS peer that resumes reading:
    let (mut ws2, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("ws2 connect");
    let mut s2 = nativeview_wire::NvWireClientSession::new("bp-token", "coalesce-ws-peer");
    ws2.send(tokio_tungstenite::tungstenite::Message::Binary(
        s2.build_hello().expect("hello2").into(),
    ))
    .await
    .expect("send hello2");
    let _ = ws2.next().await; // HelloAck
    let sid2 = match tokio::time::timeout(Duration::from_secs(2), events_rx.recv())
        .await
        .expect("sid2")
        .expect("sid2 ev")
    {
        NvWireServerEvent::PeerConnected { session_id, .. } => session_id,
        other => panic!("expected PeerConnected, got {other:?}"),
    };

    // Push 200 rapid presence datagrams in a tight sync loop so the single LatestBytesSlot
    // coalesces overwritten frames (`coalesced_presence > 0`) and never queues all 200!
    for seq in 1..=200u32 {
        let mut f = NvWireFrame::new(NvWireKind::Presence, seq, vec![seq as u8; 16])
            .with_channel(NvWireChannel::Presence);
        f.flags |= NV_WIRE_FLAG_DATAGRAM;
        let encoded = Bytes::from(f.encode().expect("enc"));
        let _ = server.send_raw_datagram_to_peer(sid2, encoded);
    }

    let mut received_seqs = Vec::new();
    let drain_deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < drain_deadline {
        match tokio::time::timeout(Duration::from_millis(50), ws2.next()).await {
            Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(bin)))) => {
                if let Ok(frame) = NvWireFrame::decode(&bin, DEFAULT_MAX_WIRE_FRAME_BYTES)
                    && frame.kind == NvWireKind::Presence
                {
                    received_seqs.push(frame.sequence);
                    if frame.sequence == 200 {
                        break;
                    }
                }
            }
            _ => break,
        }
    }
    assert!(
        server.metrics().coalesced_presence > 0,
        "expected LatestBytesSlot to coalesce rapid WSS presence bursts"
    );
    assert!(
        received_seqs.len() < 200,
        "coalesced 1-slot mailbox must not queue all 200 stale presence frames (got {})",
        received_seqs.len()
    );
    assert_eq!(
        received_seqs.last().copied(),
        Some(200),
        "peer must receive the latest presence sequence 200"
    );

    drop(ws_stream);
    drop(ws2);
    server.shutdown();
}

// ============================================================================
// 4. Full 3-Tier Heterogeneous Loopback E2E (QUIC CRDT + NV02 Thin + HTTP/2 DSD)
// ============================================================================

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
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind prod http");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_tier_heterogeneous_room_e2e_quic_nv02_and_http2_dsd() {
    let room_id = RoomId::of("collab-board-3tier");
    let registry = RoomRegistry::new();
    registry.create_default_room(RoomConfig::new(room_id).with_max_peers(32));

    let ui_pool = UiHostPool::with_config(UiHostPoolConfig {
        worker_count: 2,
        max_sessions_per_worker: 32,
    })
    .expect("ui pool");

    let app_factory: UiHostAppFactory = Arc::new(make_board_surface);
    let thin_factory = Arc::clone(&app_factory);
    let thin_room = room_id;

    let wire_cfg = NvWireServerConfig::new(
        "127.0.0.1:0".parse().expect("addr"),
        "127.0.0.1:0".parse().expect("addr"),
        "shared-token",
    )
    .with_token_verifier(Arc::new(|tok| {
        tok == "peer-a-crdt" || tok == "peer-b-thin" || tok == "peer-d-crdt"
    }));
    let wire_server = Arc::new(
        NvWireServer::bind_async(wire_cfg)
            .await
            .expect("bind wire"),
    );

    let sync_wire = Arc::new(
        SyncWireServer::attach(
            Arc::clone(&wire_server),
            registry.clone(),
            Some(ui_pool.clone()),
            SyncWireServerConfig::default()
                .with_presence_tick_interval(Duration::from_millis(20))
                .with_thin_client_selector(Arc::new(move |info| {
                    (info.bearer_token == "peer-b-thin")
                        .then(|| (thin_room, Arc::clone(&thin_factory)))
                })),
        )
        .expect("attach sync wire"),
    );

    // Build `nativeview-server` `Server` + `FormRoute` (`/rooms/update-title`) with strict CsrfPolicy!
    let mut rpc_builder = RpcRegistry::<BoardHttpState, (), CborCodec>::builder();
    rpc_builder.register_with_form::<UpdateTitle, _, _>(
        |cx: Cx<BoardHttpState, ()>, req: UpdateTitleReq| async move {
            let state = cx.state.clone();
            let title = req.title;
            let res = state.sync_wire.mutate_room_doc(state.room_id, |doc| {
                let rec = doc.set_lww(TITLE_KEY.state_key(), &title, now_ms())?;
                Ok(vec![rec])
            });
            match res {
                Ok(_) => Ok(UpdateTitleRes { ok: true }),
                Err(_) => Err(BoardErr::RoomUnavailable),
            }
        },
    );
    let rpc_registry = rpc_builder.build();
    let http_server = Server::new(
        BoardHttpState {
            sync_wire: Arc::clone(&sync_wire),
            room_id,
        },
        rpc_registry,
        AnonymousAuth,
        CsrfPolicy::allow_origins(["http://localhost", "http://127.0.0.1"]),
        ServerConfig::default().with_form_route::<UpdateTitle>("/rooms/update-title", "/rooms/live"),
    );

    let mut live_cfg = SyncLiveHttpConfig::new("/rooms/live", room_id);
    live_cfg.dsd_config = HtmlDsdConfig::default()
        .with_title("3-Tier Collab Board")
        .with_max_live_updates(5)
        .with_keepalive_interval(Duration::ZERO)
        .try_with_compaction_redirect("/rooms/live")
        .expect("redirect");

    let live_service = SyncLiveHttpService::new(
        http_server,
        registry.clone(),
        ui_pool.clone(),
        Arc::clone(&app_factory),
        Arc::new(WebBackend::new),
        live_cfg,
    );

    let (http_addr, http_shutdown) = spawn_prod_http_server(live_service.clone()).await;

    let quic_port = wire_server.quic_addr().port();
    let cert_sha = wire_server.cert_sha256();

    // =========================================================================
    // Peer A: Offline-first CRDT peer edits BEFORE connecting over QUIC
    // =========================================================================
    let peer_a_room = RoomHandle::local_client(room_id, PeerId::new(101));
    peer_a_room
        .set_lww(TITLE_KEY, &"Offline Title".to_owned())
        .expect("offline title");
    peer_a_room
        .rga_push(BLOCKS_KEY, &"Block 1".to_owned())
        .expect("b1");
    peer_a_room
        .rga_push(BLOCKS_KEY, &"Block 2".to_owned())
        .expect("b2");
    peer_a_room
        .rga_push(BLOCKS_KEY, &"Block 3".to_owned())
        .expect("b3");

    let peer_a_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "peer-a-crdt".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_a_cfg = NvWireClientConfig::new("peer-a-crdt", "peer-a").with_cert_sha256(cert_sha);
    let mut peer_a = WireSyncTransport::connect_sync(
        peer_a_room.clone(),
        peer_a_uri,
        peer_a_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("peer A connect QUIC");

    // Pump Peer A until JoinRoom + offline delta settle onto server Room::doc.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let _ = peer_a.pump(now_ms());
        let synced = registry
            .with_room_doc(room_id, |doc| {
                doc.read_lww_str(TITLE_KEY.state_key()) == Some("Offline Title")
                    && doc
                        .read_rga(BLOCKS_KEY.state_key())
                        .is_some_and(|l| l.visible_len() == 3)
            })
            .unwrap_or(false);
        if synced && peer_a_room.status() == RoomStatus::Connected {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(peer_a_room.status(), RoomStatus::Connected);

    // =========================================================================
    // Peer B: Thin NV02 native client (`ReconnectingWireClient` + `StoreWireReplica`)
    // =========================================================================
    let peer_b_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "peer-b-thin".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_b_cfg = NvWireClientConfig::new("peer-b-thin", "peer-b").with_cert_sha256(cert_sha);
    let mut peer_b = ReconnectingWireClient::connect_sync(
        peer_b_uri,
        peer_b_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("peer B connect QUIC");
    let mut replica_b =
        StoreWireReplica::new(HeadlessBackend::new(), RealizationOrder::default());
    let mut resync_b = WireResyncState::new();
    let mut peer_b_session = 0u64;

    // Receive initial SceneKeyframe on Peer B.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_initial_kf = false;
    while Instant::now() < deadline {
        if let Some(item) = peer_b.try_recv_item() {
            match item {
                WireInboundItem::SessionStarted {
                    session_id,
                    reconnected,
                } => {
                    peer_b_session = session_id;
                    resync_b.on_session_started(session_id, reconnected, got_initial_kf);
                }
                WireInboundItem::Frame { frame, .. }
                    if frame.kind == NvWireKind::SceneKeyframe =>
                {
                    replica_b
                        .submit_nv02_keyframe(&frame.payload)
                        .expect("apply initial keyframe");
                    resync_b.mark_keyframe_applied();
                    got_initial_kf = true;
                    break;
                }
                _ => {}
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(got_initial_kf, "Peer B must receive initial SceneKeyframe");
    let initial_b_text = collect_store_text(replica_b.store());
    assert!(
        initial_b_text.contains("title=Offline Title")
            && initial_b_text.contains("blocks=Block 1,Block 2,Block 3"),
        "Peer B SceneKeyframe must reflect Peer A offline edits: {initial_b_text}"
    );

    // Peer B clicks the button -> sends upstream NV0V v2 EventBatch -> mutates Room::doc!
    let button_node = find_pressable_node(replica_b.store()).expect("button node in NV02 store");
    let mut ev_buf = EventBatchBuf::new();
    ev_buf.push_press(test_surface_id(), button_node, TimestampUs(1_000), 10.0, 10.0);
    let mut ev_wire = Vec::new();
    ev_buf.encode_wire(&mut ev_wire);
    peer_b.send_events(ev_wire).expect("send EventBatch");

    // Verify BOTH Peer A (QUIC CRDT) and Peer B (CommandDelta) observe the button click!
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut peer_b_saw_click = false;
    let mut peer_a_saw_click = false;
    while Instant::now() < deadline && !(peer_b_saw_click && peer_a_saw_click) {
        let _ = peer_a.pump(now_ms());
        let a_clicks = peer_a_room.with_doc(|d| d.read_pn_counter(CLICKS_KEY.state_key()));
        let a_blocks = peer_a_room.with_doc(|d| {
            d.read_rga(BLOCKS_KEY.state_key())
                .map_or(0, |l| l.visible_len())
        });
        if a_clicks == Some(1) && a_blocks == 4 {
            peer_a_saw_click = true;
        }
        while let Some(item) = peer_b.try_recv_item() {
            if let WireInboundItem::Frame { frame, .. } = item {
                if frame.kind == NvWireKind::CommandDelta {
                    replica_b
                        .submit_nv02_frame(&frame.payload)
                        .expect("apply delta");
                } else if frame.kind == NvWireKind::SceneKeyframe {
                    replica_b
                        .submit_nv02_keyframe(&frame.payload)
                        .expect("apply kf");
                }
                let txt = collect_store_text(replica_b.store());
                if txt.contains("clicks=1") && txt.contains("Clicked by Peer B") {
                    peer_b_saw_click = true;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(peer_a_saw_click, "Peer A (QUIC CRDT) must see Peer B click");
    assert!(peer_b_saw_click, "Peer B (NV02) must receive CommandDelta for its click");

    // Verify Peer B WireResyncState KeyframeRequest recovery!
    resync_b.on_overflowed(peer_b_session, || peer_b.request_keyframe().is_ok());
    assert!(resync_b.is_waiting_for_keyframe());
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && resync_b.is_waiting_for_keyframe() {
        if let Some(WireInboundItem::Frame { frame, .. }) = peer_b.try_recv_item()
            && frame.kind == NvWireKind::SceneKeyframe
        {
            replica_b
                .submit_nv02_keyframe(&frame.payload)
                .expect("apply resync keyframe");
            resync_b.mark_keyframe_applied();
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !resync_b.is_waiting_for_keyframe(),
        "Peer B must recover via KeyframeRequest -> SceneKeyframe"
    );

    // =========================================================================
    // Peer C: Zero-JS HTML DSD browser over real production HTTP/2 + FormRoute
    //         (real Set-Cookie token, zero custom `x-nv-live-session` header!)
    // =========================================================================
    let h2_tcp = TcpStream::connect(http_addr).await.expect("connect h2");
    let (mut h2_tx, h2_conn) = hyper::client::conn::http2::handshake(
        TokioExecutor::new(),
        TokioIo::new(h2_tcp),
    )
    .await
    .expect("h2 handshake");
    tokio::spawn(async move {
        let _ = h2_conn.await;
    });

    let get_live = Request::builder()
        .method(Method::GET)
        .uri("http://localhost/rooms/live")
        .version(http::Version::HTTP_2)
        .body(Full::new(Bytes::new()))
        .expect("req");
    let live_resp = h2_tx.send_request(get_live).await.expect("send GET live");
    assert_eq!(live_resp.status(), StatusCode::OK);
    assert_eq!(
        live_resp.headers().get("x-accel-buffering").and_then(|v| v.to_str().ok()),
        Some("no")
    );
    let live_cookie = extract_cookie_pair(&live_resp, nativeview_sync_server::DEFAULT_LIVE_SESSION_COOKIE)
        .expect("HTTP/2 GET /rooms/live must mint Set-Cookie live session token");
    assert_eq!(live_service.live_sessions().len(), 1);
    let mut live_body = live_resp.into_body();
    let initial_html = read_body_chunk_timeout(&mut live_body, Duration::from_secs(2))
        .await
        .expect("initial DSD shell chunk");
    assert!(initial_html.contains("<template shadowrootmode=\"open\">"));
    assert!(initial_html.contains("name=\"nv-sink\""));
    assert!(initial_html.contains("title=Offline Title"));
    assert!(initial_html.contains("clicks=1"));
    assert!(!initial_html.contains("<script"));

    // Concurrent HTTP/1.1 browser on the SAME production listener gets closed PRG + 303 See Other
    // while Peer C's HTTP/2 stream stays live (multi-user HTTP/2 + HTTP/1.1 isolation!).
    let h1_tcp = TcpStream::connect(http_addr).await.expect("connect h1");
    let (mut h1_tx, h1_conn) = hyper::client::conn::http1::handshake(TokioIo::new(h1_tcp))
        .await
        .expect("h1 handshake");
    tokio::spawn(async move {
        let _ = h1_conn.await;
    });
    let get_h1 = Request::builder()
        .method(Method::GET)
        .uri("/rooms/live")
        .version(http::Version::HTTP_11)
        .body(Full::new(Bytes::new()))
        .expect("h1 get");
    let h1_resp = h1_tx.send_request(get_h1).await.expect("send h1 get");
    assert_eq!(h1_resp.status(), StatusCode::OK);
    let h1_bytes = h1_resp
        .into_body()
        .collect()
        .await
        .expect("collect h1")
        .to_bytes();
    let h1_html = String::from_utf8_lossy(&h1_bytes);
    assert!(h1_html.contains("data-nv-stream-host=\"prg-fallback\""));
    assert!(!h1_html.contains("name=\"nv-sink\""));
    assert!(h1_html.ends_with(NV_STREAM_END_TRAILER));
    let post_h1_concurrent = Request::builder()
        .method(Method::POST)
        .uri("/rooms/update-title")
        .version(http::Version::HTTP_11)
        .header(ORIGIN, "http://localhost")
        .header("sec-fetch-site", "same-origin")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .body(Full::new(Bytes::from_static(b"title=Concurrent+Http1")))
        .expect("h1 concurrent post");
    let post_h1_concurrent_resp = h1_tx
        .send_request(post_h1_concurrent)
        .await
        .expect("send concurrent h1 post");
    assert_eq!(
        post_h1_concurrent_resp.status(),
        StatusCode::SEE_OTHER,
        "concurrent HTTP/1.1 browser must receive 303 See Other even while Peer C HTTP/2 is live"
    );
    // Drain Peer C's live chunk triggered by the HTTP/1.1 browser's commit.
    let h1_pushed = read_body_chunk_timeout(&mut live_body, Duration::from_secs(2))
        .await
        .expect("Peer C receives live update from HTTP/1.1 user");
    assert!(h1_pushed.contains("title=Concurrent Http1"));

    // 1. Cross-origin CSRF attack on POST /rooms/update-title -> 403 Forbidden!
    let evil_post = Request::builder()
        .method(Method::POST)
        .uri("http://localhost/rooms/update-title")
        .version(http::Version::HTTP_2)
        .header(ORIGIN, "https://evil.example")
        .header("sec-fetch-site", "cross-site")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(http::header::COOKIE, &live_cookie)
        .body(Full::new(Bytes::from_static(b"title=Hacked")))
        .expect("evil post");
    let evil_resp = h2_tx.send_request(evil_post).await.expect("send evil post");
    assert_eq!(evil_resp.status(), StatusCode::FORBIDDEN);

    // 2. Valid same-origin POST with real browser Cookie -> 204 No Content + live <slot> delta!
    let ok_post = Request::builder()
        .method(Method::POST)
        .uri("http://localhost/rooms/update-title")
        .version(http::Version::HTTP_2)
        .header(ORIGIN, "http://localhost")
        .header("sec-fetch-site", "same-origin")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(http::header::COOKIE, &live_cookie)
        .body(Full::new(Bytes::from_static(b"title=From+ZeroJS+H2")))
        .expect("ok post");
    let ok_resp = h2_tx.send_request(ok_post).await.expect("send ok post");
    assert_eq!(ok_resp.status(), StatusCode::NO_CONTENT);

    let delta_chunk = read_body_chunk_timeout(&mut live_body, Duration::from_secs(2))
        .await
        .expect("live DSD delta chunk");
    assert!(
        delta_chunk.contains("slot=\"nv-slot-board-output\"")
            && delta_chunk.contains("title=From ZeroJS H2"),
        "expected output slot update on Peer C, got: {delta_chunk}"
    );
    assert!(
        !delta_chunk.contains("title-input"),
        "StreamSlotRole::Input must NEVER be overwritten by live deltas"
    );

    // Verify Peer A and Peer B ALSO converge to "From ZeroJS H2"!
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut a_conv = false;
    let mut b_conv = false;
    while Instant::now() < deadline && !(a_conv && b_conv) {
        let _ = peer_a.pump(now_ms());
        if peer_a_room.with_doc(|d| d.read_lww_str(TITLE_KEY.state_key()) == Some("From ZeroJS H2"))
        {
            a_conv = true;
        }
        while let Some(item) = peer_b.try_recv_item() {
            if let WireInboundItem::Frame { frame, .. } = item {
                if frame.kind == NvWireKind::CommandDelta {
                    let _ = replica_b.submit_nv02_frame(&frame.payload);
                } else if frame.kind == NvWireKind::SceneKeyframe {
                    let _ = replica_b.submit_nv02_keyframe(&frame.payload);
                }
                if collect_store_text(replica_b.store()).contains("title=From ZeroJS H2") {
                    b_conv = true;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(a_conv, "Peer A must converge to Zero-JS form update");
    assert!(b_conv, "Peer B must converge to Zero-JS form update");

    // =========================================================================
    // 0-JS Cursor Guard + Abrupt Disconnect PeerLeft Verification
    // =========================================================================
    // Connect observer Peer D over QUIC to verify Peer A's cursor presence & abrupt eviction.
    let peer_d_room = RoomHandle::local_client(room_id, PeerId::new(104));
    let peer_d_uri = NvWireUri {
        host: "127.0.0.1".to_owned(),
        quic_port: Some(quic_port),
        wss_port: None,
        token: "peer-d-crdt".to_owned(),
        cert_sha256: Some(cert_sha),
        transport: NvWireTransportKind::Quic,
        path: "/wire".to_owned(),
        width: None,
        height: None,
    };
    let peer_d_cfg = NvWireClientConfig::new("peer-d-crdt", "peer-d").with_cert_sha256(cert_sha);
    let mut peer_d = WireSyncTransport::connect_sync(
        peer_d_room.clone(),
        peer_d_uri,
        peer_d_cfg,
        ReconnectConfig::default(),
        None,
    )
    .expect("peer D connect");

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && peer_d_room.status() != RoomStatus::Connected {
        let _ = peer_d.pump(now_ms());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(peer_d_room.status(), RoomStatus::Connected);

    // Peer A establishes its initial presence slot (coarse membership change: online 0 -> 1).
    let base_ts = now_ms();
    peer_a_room.set_local_cursor(10.0, 20.0);
    let _ = peer_a.pump(base_ts);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && peer_d_room.remote_cursors().is_empty() {
        let _ = peer_a.pump(now_ms() + 100);
        let _ = peer_d.pump(now_ms() + 100);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        !peer_d_room.remote_cursors().is_empty(),
        "Peer D must observe Peer A's initial cursor via QUIC presence datagrams"
    );
    // Drain the single coarse membership update (online 0 -> 1) if emitted on Peer C.
    let _ = read_body_chunk_timeout(&mut live_body, Duration::from_millis(120)).await;

    // Now Peer A blasts 15 pure cursor-only moves at ~30 Hz (zero meta/membership changes).
    let burst_ts = now_ms() + 500;
    for step in 1..=15u64 {
        peer_a_room.set_local_cursor(10.0 + step as f32 * 5.0, 20.0 + step as f32 * 3.0);
        let _ = peer_a.pump(burst_ts + step * 40);
        let _ = peer_d.pump(burst_ts + step * 40);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Critical 0-JS Guard: Peer C's HTTP/2 stream MUST emit ZERO chunks during Peer A's cursor burst!
    let spurious = read_body_chunk_timeout(&mut live_body, Duration::from_millis(150)).await;
    assert!(
        spurious.is_none(),
        "0-JS HtmlDsdProjection must NEVER emit live updates on 30 Hz cursor bursts, got: {spurious:?}"
    );

    // Abruptly kill Peer A (no LeaveRoom, no PeerLeft) -> server PeerDisconnected broadcasts PeerLeft!
    peer_a.abort_abrupt();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !peer_d_room.remote_cursors().is_empty() {
        let _ = peer_d.pump(now_ms() + 2_000);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        peer_d_room.remote_cursors().is_empty(),
        "Peer A abrupt disconnect must broadcast reliable PeerLeft and evict ghost cursor"
    );
    // Drain the 1 coarse membership change chunk (PeerLeft) if emitted on Peer C.
    let _ = read_body_chunk_timeout(&mut live_body, Duration::from_millis(150)).await;

    // =========================================================================
    // Compaction Cap -> NV_STREAM_END_TRAILER + 303 See Other + RAII cleanup
    // =========================================================================
    // Drive remaining POST updates until max_live_updates closes Peer C's HTTP/2 stream!
    let mut saw_trailer = false;
    for i in 1..=6usize {
        let body_str = format!("title=Compact+Step+{i}");
        let req = Request::builder()
            .method(Method::POST)
            .uri("http://localhost/rooms/update-title")
            .version(http::Version::HTTP_2)
            .header(ORIGIN, "http://localhost")
            .header("sec-fetch-site", "same-origin")
            .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
            .header(http::header::COOKIE, &live_cookie)
            .body(Full::new(Bytes::from(body_str)))
            .expect("compact post");
        let resp = h2_tx.send_request(req).await.expect("send compact post");
        if resp.status() == StatusCode::SEE_OTHER {
            assert_eq!(
                resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()),
                Some("/rooms/live")
            );
            break;
        }
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
        if let Some(chunk) = read_body_chunk_timeout(&mut live_body, Duration::from_secs(2)).await
            && chunk.contains(NV_STREAM_END_TRAILER)
        {
            saw_trailer = true;
            break;
        }
    }
    assert!(
        saw_trailer,
        "crossing max_live_updates must close Peer C's HTTP/2 stream with NV_STREAM_END_TRAILER"
    );
    drop(live_body);

    // Wait briefly for the RAII `LiveSessionGuard` to unregister Peer C's compacted stream (0 leaks!).
    let cleanup_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < cleanup_deadline && !live_service.live_sessions().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        live_service.live_sessions().len(),
        0,
        "compacted HTTP/2 stream must auto-unregister from LiveSessionRegistry via RAII Drop guard"
    );

    // Next POST MUST return 303 See Other (never 204 after compaction!).
    let post_after = Request::builder()
        .method(Method::POST)
        .uri("http://localhost/rooms/update-title")
        .version(http::Version::HTTP_2)
        .header(ORIGIN, "http://localhost")
        .header("sec-fetch-site", "same-origin")
        .header(CONTENT_TYPE, CONTENT_TYPE_FORM_URLENCODED)
        .header(http::header::COOKIE, &live_cookie)
        .body(Full::new(Bytes::from_static(b"title=After+Compaction")))
        .expect("post after");
    let resp_after = h2_tx.send_request(post_after).await.expect("send post after");
    assert_eq!(
        resp_after.status(),
        StatusCode::SEE_OTHER,
        "POST after compaction cap must flip from 204 to 303 See Other"
    );
    assert_eq!(
        resp_after.headers().get(LOCATION).and_then(|v| v.to_str().ok()),
        Some("/rooms/live")
    );

    let _ = http_shutdown.send(());
    peer_b.shutdown();
    drop(peer_d);
    sync_wire.shutdown();
    wire_server.shutdown();
}
