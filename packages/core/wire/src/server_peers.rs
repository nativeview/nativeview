//! Per-connection peer handlers for dual-ALPN QUIC (`nve-wire-2` + `h3` WebTransport) and
//! TLS WebSocket (`wss://` + loopback `ws://`) peers, sharing one handshake, writer, and reader
//! pipeline plus the negotiated dedicated `Rpc | Push` stream 1 on QUIC / WebTransport.

use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use bytes::Bytes;
use futures_util::StreamExt;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;

use nve_wire_core::{
    NveWireHello, NveWireKind, NveWireRejectReason, NveWireTransportKind,
    NVE_WIRE_CAP_DEDICATED_RPC_STREAM,
};

use crate::io::{
    is_rpc_stream_bind, recv_rpc_lane, run_rpc_stream_writer, FrameReader, FrameWriter, QuicConn,
    StreamReader, StreamWriter, WsReader, WsWriter, REJECT_LINGER, RPC_STREAM_BIND_TIMEOUT,
};
use crate::server_state::{OutboundCommand, RegisteredPeer, SharedServerState, SERVER_CAPABILITIES};
use crate::tls::{NVE_WIRE_QUIC_ALPN_BYTES, WEBTRANSPORT_ALPN};
use crate::NveWirePeerEvent;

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
        let Ok(request) = web_transport_quinn::Request::accept(conn).await else {
            return;
        };
        let Ok(session) = request.ok().await else {
            return;
        };
        serve_quic_peer(session, NveWireTransportKind::WebTransport, state).await;
    } else if alpn.as_deref() == Some(NVE_WIRE_QUIC_ALPN_BYTES) {
        serve_quic_peer(conn, NveWireTransportKind::Quic, state).await;
    } else {
        conn.close(1u32.into(), b"unsupported ALPN");
    }
}

/// Reads and verifies the client `Hello`, writing a `Reject` on failure.
async fn accept_hello<R: FrameReader, W: FrameWriter>(
    reader: &mut R,
    writer: &mut W,
    state: &SharedServerState,
) -> Option<NveWireHello> {
    let first = reader.read_frame(state.max_frame_bytes).await.ok()??;
    let verdict = if first.kind != NveWireKind::Hello {
        Err((NveWireRejectReason::Unauthorized, "expected Hello"))
    } else {
        NveWireHello::decode(&first.payload)
            .map_err(|_| (NveWireRejectReason::Unauthorized, "malformed Hello"))
            .and_then(|hello| state.verify_hello(&hello).map(|()| hello))
    };
    match verdict {
        Ok(hello) => Some(hello),
        Err((reason, msg)) => {
            let _ = writer
                .write_frame(SharedServerState::make_reject(reason, msg))
                .await;
            writer.finish().await;
            None
        }
    }
}

/// Registers the peer, writes `HelloAck`, and emits `PeerConnected`.
async fn admit_peer<W: FrameWriter>(
    writer: &mut W,
    hello: NveWireHello,
    transport: NveWireTransportKind,
    state: &SharedServerState,
) -> Option<RegisteredPeer> {
    let peer = state.register_peer(transport);
    if writer
        .write_frame(state.make_hello_ack(peer.session_id, transport))
        .await
        .is_err()
    {
        state.unregister_peer(peer.session_id);
        return None;
    }
    state
        .emit_peer_event(NveWirePeerEvent::PeerConnected {
            session_id: peer.session_id,
            transport,
            bearer_token: hello.bearer_token,
            client_capabilities: hello.capabilities,
        })
        .await;
    Some(peer)
}

/// Stream-0 writer: UI/control frames plus (when no stream 1) biased-first `Rpc | Push` frames.
async fn run_peer_writer<W: FrameWriter>(
    mut writer: W,
    mut out_rx: mpsc::UnboundedReceiver<OutboundCommand>,
    mut rpc_rx: Option<mpsc::Receiver<Bytes>>,
    send_datagram: impl Fn(Bytes) + Send,
) {
    loop {
        let cmd = tokio::select! {
            biased;
            Some(bytes) = recv_rpc_lane(&mut rpc_rx) => OutboundCommand::Stream(bytes),
            cmd = out_rx.recv() => match cmd {
                Some(cmd) => cmd,
                None => break,
            },
        };
        match cmd {
            OutboundCommand::Stream(bytes) => {
                if writer.write_frame(bytes).await.is_err() {
                    break;
                }
            }
            OutboundCommand::Datagram(bytes) => send_datagram(bytes),
        }
    }
}

async fn run_peer_reader<R: FrameReader>(
    mut reader: R,
    session_id: u32,
    transport: NveWireTransportKind,
    reply_tx: mpsc::UnboundedSender<OutboundCommand>,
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
    state
        .emit_peer_event(NveWirePeerEvent::PeerDisconnected { session_id })
        .await;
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
    transport: NveWireTransportKind,
    state: Arc<SharedServerState>,
) {
    let Ok((send, recv)) = conn.accept_bi().await else {
        return;
    };
    let mut writer = StreamWriter(send);
    let mut reader = StreamReader(recv);
    let Some(hello) = accept_hello(&mut reader, &mut writer, &state).await else {
        let _ = tokio::time::timeout(REJECT_LINGER, conn.closed()).await;
        return;
    };
    let dedicated = hello.capabilities & SERVER_CAPABILITIES & NVE_WIRE_CAP_DEDICATED_RPC_STREAM != 0;
    let Some(peer) = admit_peer(&mut writer, hello, transport, &state).await else {
        return;
    };
    let session_id = peer.session_id;
    let mut tasks = Vec::with_capacity(3);
    let mut rpc_rx = Some(peer.rpc_rx);
    let mut reader1 = None;

    if dedicated {
        let Some((send1, r1)) = accept_rpc_stream(&conn, &state).await else {
            finish_peer(&state, session_id, tasks).await;
            return;
        };
        if let Some(rx) = rpc_rx.take() {
            tasks.push(tokio::spawn(run_rpc_stream_writer(StreamWriter(send1), rx)));
        }
        reader1 = Some(r1);
    }

    let conn_w = conn.clone();
    tasks.push(tokio::spawn(run_peer_writer(
        writer,
        peer.out_rx,
        rpc_rx,
        move |b| conn_w.send_datagram(b),
    )));

    let conn_d = conn.clone();
    let st_d = state.clone();
    let reply_d = peer.reply_tx.clone();
    tasks.push(tokio::spawn(async move {
        while let Some(raw) = conn_d.read_datagram().await {
            if let Ok(frame) = nve_wire_core::NveWireFrame::decode(&raw, st_d.max_frame_bytes)
                && !frame.channel.is_rpc_lane()
                && !st_d.route_inbound(session_id, transport, frame, &reply_d).await
            {
                break;
            }
        }
    }));

    if let Some(r1) = reader1 {
        let reply1 = peer.reply_tx.clone();
        let state1 = state.clone();
        tokio::select! {
            _ = wait_for_shutdown(&state) => {}
            _ = run_peer_reader(reader, session_id, transport, peer.reply_tx, state.clone()) => {}
            _ = run_peer_reader(r1, session_id, transport, reply1, state1) => {}
        }
    } else {
        tokio::select! {
            _ = wait_for_shutdown(&state) => {}
            _ = run_peer_reader(reader, session_id, transport, peer.reply_tx, state.clone()) => {}
        }
    }
    finish_peer(&state, session_id, tasks).await;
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
    let Ok(1) = stream.peek(&mut peek_byte).await else {
        return;
    };

    if peek_byte[0] == 0x16 {
        let Ok(tls_stream) = tls_acceptor.accept(stream).await else {
            return;
        };
        let Ok(ws) = tokio_tungstenite::accept_async(tls_stream).await else {
            return;
        };
        serve_ws_peer(ws, NveWireTransportKind::Wss, state).await;
    } else if allow_plain_loopback_ws && peer_addr.ip().is_loopback() {
        let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
            return;
        };
        serve_ws_peer(ws, NveWireTransportKind::Ws, state).await;
    }
}

async fn serve_ws_peer<S>(
    ws: tokio_tungstenite::WebSocketStream<S>,
    transport: NveWireTransportKind,
    state: Arc<SharedServerState>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (sink, stream) = ws.split();
    let mut writer = WsWriter(sink);
    let mut reader = WsReader(stream);
    let Some(hello) = accept_hello(&mut reader, &mut writer, &state).await else {
        return;
    };
    let Some(peer) = admit_peer(&mut writer, hello, transport, &state).await else {
        return;
    };
    let session_id = peer.session_id;
    // WSS/WS has no second stream: `Rpc | Push` frames interleave (biased first) on the socket.
    let writer_task = tokio::spawn(run_peer_writer(
        writer,
        peer.out_rx,
        Some(peer.rpc_rx),
        |_| {},
    ));
    tokio::select! {
        _ = wait_for_shutdown(&state) => {}
        _ = run_peer_reader(reader, session_id, transport, peer.reply_tx, state.clone()) => {}
    }
    finish_peer(&state, session_id, vec![writer_task]).await;
}
