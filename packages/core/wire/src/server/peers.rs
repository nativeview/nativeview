//! Per-connection peer handlers for dual-ALPN QUIC (`nv-wire-2` + `h3` WebTransport) and
//! TLS WebSocket (`wss://` + loopback `ws://`) peers, enforcing bounded outbound backpressure,
//! 1-slot coalesced WSS presence mailboxes, `slow_peer_timeout` writer eviction, and optional
//! `accept_hdr_async` [`crate::WsUpgradePolicy`] CSWSH protection.

use std::any::Any;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Notify};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request as WsRequest, Response as WsResponse,
};
use tokio_tungstenite::WebSocketStream;

use nativeview_wire_core::{
    NvWireFrame, NvWireHello, NvWireKind, NvWireRejectReason, NvWireTransportKind,
    NV_WIRE_CAP_DEDICATED_RPC_STREAM,
};

use crate::io::{
    is_rpc_stream_bind, recv_rpc_lane, run_rpc_stream_writer, FrameReader, FrameWriter, QuicConn,
    StreamReader, StreamWriter, WsReader, WsWriter, REJECT_LINGER, RPC_STREAM_BIND_TIMEOUT,
};
use super::policy::{ws_http, LatestBytesSlot, WsUpgradeDecision, WsUpgradePolicy};
use super::state::{
    PeerDatagramSink, RegisteredPeer, SharedServerState, SERVER_CAPABILITIES,
};
use crate::tls::{NV_WIRE_QUIC_ALPN_BYTES, WEBTRANSPORT_ALPN};

/// Upper bound on every pre-authenticated handshake step (TLS, WS/WT upgrade, async auth, `Hello`).
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[inline]
fn clamp_reject_status(status: u16) -> ws_http::StatusCode {
    if (400..600).contains(&status) {
        ws_http::StatusCode::from_u16(status).unwrap_or(ws_http::StatusCode::FORBIDDEN)
    } else {
        ws_http::StatusCode::FORBIDDEN
    }
}

fn negotiated_alpn(conn: &quinn::Connection) -> Option<Vec<u8>> {
    let data = conn.handshake_data()?;
    if let Ok(hd) = data.downcast::<web_transport_quinn::crypto::HandshakeData>() {
        return hd.protocol;
    }
    None
}

pub(crate) async fn handle_quic_or_wt_connection(
    conn: quinn::Connection,
    state: Arc<SharedServerState>,
) {
    let alpn = negotiated_alpn(&conn);
    if alpn.as_deref() == Some(WEBTRANSPORT_ALPN) {
        let quic_conn = conn.clone();
        let Ok(Ok(request)) =
            tokio::time::timeout(HANDSHAKE_TIMEOUT, web_transport_quinn::Request::accept(conn))
                .await
        else {
            return;
        };
        let (upgrade_ctx, upgrade_authed) = if let Some(policy) = state.ws_upgrade_policy.clone() {
            let uri = request.url.as_str().to_owned();
            match policy.check_upgrade(&uri, &request.headers) {
                WsUpgradeDecision::Reject { status, .. } => {
                    state.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(
                        REJECT_LINGER,
                        request.reject(clamp_reject_status(status)),
                    )
                    .await;
                    return;
                }
                WsUpgradeDecision::Accept(sync_ctx) => {
                    match tokio::time::timeout(
                        HANDSHAKE_TIMEOUT,
                        policy.verify_async(&uri, &request.headers, sync_ctx),
                    )
                    .await
                    {
                        Ok(Ok(final_ctx)) => (final_ctx, true),
                        Ok(Err((reason, _))) => {
                            state.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
                            let code = if reason == NvWireRejectReason::Unauthorized {
                                ws_http::StatusCode::UNAUTHORIZED
                            } else {
                                ws_http::StatusCode::FORBIDDEN
                            };
                            let _ = tokio::time::timeout(REJECT_LINGER, request.reject(code)).await;
                            return;
                        }
                        Err(_) => {
                            state.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
                            let _ = tokio::time::timeout(
                                REJECT_LINGER,
                                request.reject(ws_http::StatusCode::REQUEST_TIMEOUT),
                            )
                            .await;
                            return;
                        }
                    }
                }
            }
        } else {
            (None, false)
        };
        let Ok(Ok(session)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, request.ok()).await else {
            return;
        };
        let sink = PeerDatagramSink::WebTransport(Arc::new(session.clone()), quic_conn);
        serve_quic_peer(
            session,
            NvWireTransportKind::WebTransport,
            sink,
            upgrade_ctx,
            upgrade_authed,
            state,
        )
        .await;
    } else if alpn.as_deref() == Some(NV_WIRE_QUIC_ALPN_BYTES) {
        let sink = PeerDatagramSink::Quic(conn.clone());
        serve_quic_peer(conn, NvWireTransportKind::Quic, sink, None, false, state).await;
    } else {
        conn.close(1u32.into(), b"unsupported ALPN");
    }
}

/// Reads and verifies the client `Hello` within [`HANDSHAKE_TIMEOUT`], writing a `Reject` on failure.
async fn accept_hello<R: FrameReader, W: FrameWriter>(
    reader: &mut R,
    writer: &mut W,
    state: &SharedServerState,
    ws_upgrade_authenticated: bool,
) -> Option<NvWireHello> {
    let first = tokio::time::timeout(HANDSHAKE_TIMEOUT, reader.read_frame(state.max_frame_bytes))
        .await
        .ok()?
        .ok()??;
    let verdict = if first.kind != NvWireKind::Hello {
        Err((NvWireRejectReason::Unauthorized, "expected Hello"))
    } else {
        NvWireHello::decode(&first.payload)
            .map_err(|_| (NvWireRejectReason::Unauthorized, "malformed Hello"))
            .and_then(|hello| state.verify_hello(&hello, ws_upgrade_authenticated).map(|()| hello))
    };
    match verdict {
        Ok(hello) => Some(hello),
        Err((reason, msg)) => {
            let _ = tokio::time::timeout(
                REJECT_LINGER,
                writer.write_frame(SharedServerState::make_reject(reason, msg)),
            )
            .await;
            let _ = tokio::time::timeout(REJECT_LINGER, writer.finish()).await;
            None
        }
    }
}

/// Reserves a unique non-zero `session_id`, writes `HelloAck`, activates the peer in `table.active`
/// BEFORE emitting `PeerConnected` (so immediate `evict_peer`, `send_scene_keyframe_to_peer`, and
/// `NvWireRpcHandle::send_to_peer` on `PeerConnected` never race `table.active`), and only emits
/// synthetic join `KeyframeRequest` / starts readers AFTER `PeerConnected` (guaranteeing no `Frame`
/// precedes `PeerConnected`).
async fn admit_peer<W: FrameWriter>(
    writer: &mut W,
    hello: NvWireHello,
    transport: NvWireTransportKind,
    datagram_sink: PeerDatagramSink,
    upgrade_context: Option<Arc<dyn Any + Send + Sync>>,
    state: &SharedServerState,
) -> Option<RegisteredPeer> {
    let session_id = state.reserve_session_id();
    let ack_ok = matches!(
        tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            writer.write_frame(state.make_hello_ack(session_id, transport)),
        )
        .await,
        Ok(Ok(()))
    );
    if !ack_ok {
        state.release_reserved_session(session_id);
        return None;
    }
    let peer = state.activate_peer(session_id, transport, datagram_sink);
    state
        .emit_peer_connected(
            session_id,
            transport,
            hello.bearer_token,
            hello.capabilities,
            upgrade_context,
        )
        .await;
    if peer.emit_join_kf_req {
        state
            .forward_inbound_async(
                peer.session_id,
                transport,
                NvWireFrame::new(NvWireKind::KeyframeRequest, 0, Vec::new()),
            )
            .await;
    }
    Some(peer)
}

async fn recv_latest_presence(slot: &Option<Arc<LatestBytesSlot>>) -> Bytes {
    match slot {
        Some(mailbox) => mailbox.wait_take().await,
        None => std::future::pending().await,
    }
}

/// Stream-0 writer: biased priority across (1) lossless `Rpc | Push` (when no stream 1),
/// (2) bounded reliable frames (`SceneKeyframe`, `CommandDelta`, `StateSync`, `Control`), and
/// (3) 1-slot coalesced WSS presence mailbox (never starving reliable frames).
#[allow(clippy::too_many_arguments)]
async fn run_peer_writer<W: FrameWriter>(
    mut writer: W,
    mut reliable_rx: mpsc::Receiver<Bytes>,
    mut rpc_rx: Option<mpsc::Receiver<Bytes>>,
    latest_presence: Option<Arc<LatestBytesSlot>>,
    slow_peer_timeout: Duration,
    state: Arc<SharedServerState>,
    evicted: Arc<AtomicBool>,
    writer_failed: Arc<Notify>,
) {
    loop {
        let bytes = tokio::select! {
            biased;
            Some(bytes) = recv_rpc_lane(&mut rpc_rx) => bytes,
            res = reliable_rx.recv() => match res {
                Some(bytes) => bytes,
                None => break,
            },
            bytes = recv_latest_presence(&latest_presence) => bytes,
        };
        match tokio::time::timeout(slow_peer_timeout, writer.write_frame(bytes)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                writer_failed.notify_one();
                break;
            }
            Err(_) => {
                if !evicted.swap(true, Ordering::AcqRel) {
                    state.slow_peers_evicted.fetch_add(1, Ordering::Relaxed);
                }
                writer_failed.notify_one();
                break;
            }
        }
    }
}

async fn run_peer_reader<R: FrameReader>(
    mut reader: R,
    session_id: u32,
    transport: NvWireTransportKind,
    reply_tx: mpsc::Sender<Bytes>,
    state: Arc<SharedServerState>,
) {
    while let Ok(Some(frame)) = reader.read_frame(state.max_frame_bytes).await {
        if !state
            .route_inbound(session_id, transport, frame, &reply_tx)
            .await
        {
            break;
        }
    }
}

async fn wait_for_shutdown(state: &SharedServerState) {
    let notified = state.shutdown_notify.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();
    if state.shutdown.load(Ordering::Acquire) {
        return;
    }
    notified.await;
}

async fn finish_peer(
    state: &SharedServerState,
    session_id: u32,
    tasks: Vec<tokio::task::JoinHandle<()>>,
) {
    for task in &tasks {
        task.abort();
    }
    for task in tasks {
        let _ = task.await;
    }
    state.unregister_peer(session_id);
    state.emit_peer_disconnected(session_id).await;
}

/// Accepts the client-opened dedicated stream 1 and validates its bind frame.
async fn accept_rpc_stream<Q: QuicConn>(
    conn: &Q,
    state: &SharedServerState,
) -> Option<(Q::Send, StreamReader<Q::Recv>)> {
    let accept = async {
        let (send, recv) = conn.accept_bi().await.ok()?;
        let mut reader = StreamReader(recv);
        let bind = reader.read_frame(state.max_frame_bytes).await.ok()??;
        is_rpc_stream_bind(&bind).then_some((send, reader))
    };
    tokio::time::timeout(RPC_STREAM_BIND_TIMEOUT, accept)
        .await
        .ok()
        .flatten()
}

async fn serve_quic_peer<Q: QuicConn>(
    conn: Q,
    transport: NvWireTransportKind,
    datagram_sink: PeerDatagramSink,
    upgrade_context: Option<Arc<dyn Any + Send + Sync>>,
    upgrade_authenticated: bool,
    state: Arc<SharedServerState>,
) {
    let Ok(Ok((send, recv))) = tokio::time::timeout(HANDSHAKE_TIMEOUT, conn.accept_bi()).await
    else {
        return;
    };
    let mut writer = StreamWriter(send);
    let mut reader = StreamReader(recv);
    let Some(hello) = accept_hello(&mut reader, &mut writer, &state, upgrade_authenticated).await
    else {
        let _ = tokio::time::timeout(REJECT_LINGER, conn.closed()).await;
        return;
    };
    let dedicated = hello.capabilities & SERVER_CAPABILITIES & NV_WIRE_CAP_DEDICATED_RPC_STREAM != 0;
    let Some(peer) = admit_peer(
        &mut writer,
        hello,
        transport,
        datagram_sink,
        upgrade_context,
        &state,
    )
    .await
    else {
        return;
    };
    let session_id = peer.session_id;
    let mut tasks = Vec::with_capacity(3);
    let mut rpc_rx = Some(peer.rpc_rx);
    let mut reader1 = None;

    if dedicated {
        let accepted = tokio::select! {
            biased;
            _ = wait_for_shutdown(&state) => None,
            _ = peer.evict_notify.notified() => None,
            res = accept_rpc_stream(&conn, &state) => res,
        };
        let Some((send1, r1)) = accepted else {
            finish_peer(&state, session_id, tasks).await;
            conn.close(0, b"bye");
            return;
        };
        if let Some(rx) = rpc_rx.take() {
            tasks.push(tokio::spawn(run_rpc_stream_writer(StreamWriter(send1), rx)));
        }
        reader1 = Some(r1);
    }

    let writer_failed = Arc::new(Notify::new());
    tasks.push(tokio::spawn(run_peer_writer(
        writer,
        peer.reliable_rx,
        rpc_rx,
        None,
        state.slow_peer_timeout,
        Arc::clone(&state),
        peer.evicted,
        Arc::clone(&writer_failed),
    )));

    let conn_d = conn.clone();
    let st_d = Arc::clone(&state);
    let reply_d = peer.reply_tx.clone();
    tasks.push(tokio::spawn(async move {
        while let Some(raw) = conn_d.read_datagram().await {
            if let Ok(frame) = NvWireFrame::decode(&raw, st_d.max_frame_bytes)
                && !frame.channel.is_rpc_lane()
                && !st_d.route_inbound(session_id, transport, frame, &reply_d).await
            {
                break;
            }
        }
    }));

    if let Some(r1) = reader1 {
        let reply1 = peer.reply_tx.clone();
        let state1 = Arc::clone(&state);
        tokio::select! {
            _ = wait_for_shutdown(&state) => {}
            _ = peer.evict_notify.notified() => {}
            _ = writer_failed.notified() => {}
            _ = run_peer_reader(reader, session_id, transport, peer.reply_tx, Arc::clone(&state)) => {}
            _ = run_peer_reader(r1, session_id, transport, reply1, state1) => {}
        }
    } else {
        tokio::select! {
            _ = wait_for_shutdown(&state) => {}
            _ = peer.evict_notify.notified() => {}
            _ = writer_failed.notified() => {}
            _ = run_peer_reader(reader, session_id, transport, peer.reply_tx, Arc::clone(&state)) => {}
        }
    }
    finish_peer(&state, session_id, tasks).await;
    conn.close(0, b"bye");
}

struct CapturedUpgrade {
    uri: String,
    headers: ws_http::HeaderMap,
    sync_ctx: Option<Arc<dyn Any + Send + Sync>>,
}

struct UpgradePolicyCallback {
    policy: Arc<dyn WsUpgradePolicy>,
    state: Arc<SharedServerState>,
    captured: Arc<Mutex<Option<CapturedUpgrade>>>,
}

impl Callback for UpgradePolicyCallback {
    fn on_request(
        self,
        request: &WsRequest,
        response: WsResponse,
    ) -> Result<WsResponse, ErrorResponse> {
        let uri = request.uri().to_string();
        match self.policy.check_upgrade(&uri, request.headers()) {
            WsUpgradeDecision::Accept(sync_ctx) => {
                *self.captured.lock().unwrap_or_else(|e| e.into_inner()) = Some(CapturedUpgrade {
                    uri,
                    headers: request.headers().clone(),
                    sync_ctx,
                });
                Ok(response)
            }
            WsUpgradeDecision::Reject { status, reason } => {
                self.state
                    .rejected_handshakes
                    .fetch_add(1, Ordering::Relaxed);
                let code = clamp_reject_status(status);
                let mut err = ErrorResponse::new(Some(reason));
                *err.status_mut() = code;
                Err(err)
            }
        }
    }
}

async fn accept_ws_stream<S>(
    stream: S,
    state: &Arc<SharedServerState>,
) -> Option<(WebSocketStream<S>, Option<Arc<dyn Any + Send + Sync>>, bool)>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Some(policy) = state.ws_upgrade_policy.clone() else {
        let ws = tokio::time::timeout(HANDSHAKE_TIMEOUT, tokio_tungstenite::accept_async(stream))
            .await
            .ok()?
            .ok()?;
        return Some((ws, None, false));
    };

    let captured = Arc::new(Mutex::new(None));
    let cb = UpgradePolicyCallback {
        policy: Arc::clone(&policy),
        state: Arc::clone(state),
        captured: Arc::clone(&captured),
    };
    let ws = tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        tokio_tungstenite::accept_hdr_async(stream, cb),
    )
    .await
    .ok()?
    .ok()?;
    let cap = captured.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    match tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        policy.verify_async(&cap.uri, &cap.headers, cap.sync_ctx),
    )
    .await
    {
        Ok(Ok(final_ctx)) => Some((ws, final_ctx, true)),
        Ok(Err((reason, detail))) => {
            state.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
            let (sink, _stream) = ws.split();
            let mut writer = WsWriter(sink);
            let _ = tokio::time::timeout(
                REJECT_LINGER,
                writer.write_frame(SharedServerState::make_reject(reason, &detail)),
            )
            .await;
            let _ = tokio::time::timeout(REJECT_LINGER, writer.finish()).await;
            None
        }
        Err(_) => {
            state.rejected_handshakes.fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

pub(crate) async fn handle_tcp_ws_connection(
    stream: TcpStream,
    peer_addr: SocketAddr,
    tls_acceptor: TlsAcceptor,
    allow_plain_loopback_ws: bool,
    state: Arc<SharedServerState>,
) {
    let _ = stream.set_nodelay(true);
    let mut peek_byte = [0u8; 1];
    let Ok(Ok(1)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, stream.peek(&mut peek_byte)).await
    else {
        return;
    };

    if peek_byte[0] == 0x16 {
        let Ok(Ok(tls_stream)) =
            tokio::time::timeout(HANDSHAKE_TIMEOUT, tls_acceptor.accept(stream)).await
        else {
            return;
        };
        let Some((ws, upgrade_ctx, ws_authed)) = accept_ws_stream(tls_stream, &state).await else {
            return;
        };
        serve_ws_peer(ws, NvWireTransportKind::Wss, peer_addr, upgrade_ctx, ws_authed, state).await;
    } else if allow_plain_loopback_ws && peer_addr.ip().is_loopback() {
        let Some((ws, upgrade_ctx, ws_authed)) = accept_ws_stream(stream, &state).await else {
            return;
        };
        serve_ws_peer(ws, NvWireTransportKind::Ws, peer_addr, upgrade_ctx, ws_authed, state).await;
    }
}

async fn serve_ws_peer<S>(
    ws: WebSocketStream<S>,
    transport: NvWireTransportKind,
    peer_addr: SocketAddr,
    upgrade_context: Option<Arc<dyn Any + Send + Sync>>,
    ws_upgrade_authenticated: bool,
    state: Arc<SharedServerState>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sink, stream) = ws.split();
    let mut writer = WsWriter(sink);
    let mut reader = WsReader(stream);
    let Some(hello) = accept_hello(&mut reader, &mut writer, &state, ws_upgrade_authenticated).await
    else {
        return;
    };
    let datagram_sink = PeerDatagramSink::WsMailbox(Arc::new(LatestBytesSlot::new()), peer_addr);
    let Some(peer) = admit_peer(
        &mut writer,
        hello,
        transport,
        datagram_sink,
        upgrade_context,
        &state,
    )
    .await
    else {
        return;
    };
    let session_id = peer.session_id;
    let writer_failed = Arc::new(Notify::new());
    let writer_task = tokio::spawn(run_peer_writer(
        writer,
        peer.reliable_rx,
        Some(peer.rpc_rx),
        peer.latest_presence,
        state.slow_peer_timeout,
        Arc::clone(&state),
        peer.evicted,
        Arc::clone(&writer_failed),
    ));
    tokio::select! {
        _ = wait_for_shutdown(&state) => {}
        _ = peer.evict_notify.notified() => {}
        _ = writer_failed.notified() => {}
        _ = run_peer_reader(reader, session_id, transport, peer.reply_tx, Arc::clone(&state)) => {}
    }
    finish_peer(&state, session_id, vec![writer_task]).await;
}
