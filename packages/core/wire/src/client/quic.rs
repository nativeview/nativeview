//! Raw QUIC (`nv-wire-2`) and HTTP/3 WebTransport (`h3`) connection setup for
//! [`NvWireClient`], sharing one generic task pipeline (stream 0 + datagrams + the negotiated
//! dedicated `Rpc | Push` stream 1), plus Happy-Eyeballs racing.

use std::net::SocketAddr;
use std::sync::Arc;

use nativeview_wire_core::{
    NvWireFrame, NvWireHelloAck, NvWireTransportKind, NV_WIRE_CAP_DEDICATED_RPC_STREAM,
};

use crate::client::{decode_hello_response, encode_hello, ClientParts, NvWireClient};
use super::inbound::{run_client_reader, run_client_writer, ClientIo};
use crate::framing::{read_stream_frame, write_stream_raw};
use crate::io::{
    rpc_stream_bind_frame, run_rpc_stream_writer, FrameWriter, QuicConn, StreamReader,
    StreamWriter,
};
use crate::tls::{
    build_quic_client_config_with_transport, build_quic_transport_config_raw,
    ensure_crypto_provider,
};
use crate::{NvWireClientConfig, NvWireTransportError};

/// Writes `Hello` on stream 0 and awaits `HelloAck` / `Reject`.
async fn exchange_hello<Q: QuicConn>(
    send: &mut Q::Send,
    recv: &mut Q::Recv,
    config: &NvWireClientConfig,
) -> Result<NvWireHelloAck, NvWireTransportError> {
    write_stream_raw(send, &encode_hello(config, true)?).await?;
    match read_stream_frame(recv, config.max_frame_bytes).await? {
        Some(f) => decode_hello_response(f),
        None => Err(NvWireTransportError::Connect(
            "server closed stream before HelloAck".to_owned(),
        )),
    }
}

/// Opens + binds dedicated stream 1 when both peers advertised it.
async fn open_rpc_stream<Q: QuicConn>(
    conn: &Q,
    ack: &NvWireHelloAck,
) -> Result<Option<(Q::Send, Q::Recv)>, NvWireTransportError> {
    if ack.server_capabilities & NV_WIRE_CAP_DEDICATED_RPC_STREAM == 0 {
        return Ok(None);
    }
    let (send, recv) = conn.open_bi().await?;
    let mut writer = StreamWriter(send);
    writer
        .write_frame(bytes::Bytes::from(rpc_stream_bind_frame()?))
        .await?;
    Ok(Some((writer.0, recv)))
}

/// Spawns the writer / reader / datagram / stream-1 tasks of an established QUIC-family session.
fn spawn_quic_client<Q: QuicConn, K: Send + 'static>(
    conn: Q,
    stream0: (Q::Send, Q::Recv),
    stream1: Option<(Q::Send, Q::Recv)>,
    ack: NvWireHelloAck,
    transport: NvWireTransportKind,
    max_len: usize,
    keepalive: K,
) -> NvWireClient {
    let io = ClientIo::new();
    let ClientIo {
        router,
        inbound_rx,
        out_tx,
        out_rx,
        rpc_out_tx,
        rpc_out_rx,
        signals,
    } = io;
    let parts_router = router.clone();
    let parts_signals = signals.clone();
    let dedicated = stream1.is_some();
    let mut tasks = Vec::with_capacity(5);
    let mut rpc_rx = Some(rpc_out_rx);

    if let Some((send1, recv1)) = stream1 {
        if let Some(rx) = rpc_rx.take() {
            tasks.push(tokio::spawn(run_rpc_stream_writer(StreamWriter(send1), rx)).abort_handle());
        }
        tasks.push(
            tokio::spawn(run_client_reader(StreamReader(recv1), router.clone(), max_len))
                .abort_handle(),
        );
    }

    let conn_w = conn.clone();
    let conn_c = conn.clone();
    tasks.push(
        tokio::spawn(run_client_writer(
            StreamWriter(stream0.0),
            out_rx,
            rpc_rx,
            Some(move |b| conn_w.send_datagram(b)),
            move || async move {
                // Allow the server to finish reading stream-0 frames through `Bye` and close the
                // QUIC session cleanly (immediate `CONNECTION_CLOSE` discards un-ACKed frames).
                let _ =
                    tokio::time::timeout(std::time::Duration::from_millis(80), conn_c.closed())
                        .await;
                conn_c.close(0, b"bye");
                drop(keepalive);
            },
            signals,
        ))
        .abort_handle(),
    );

    let router_d = router.clone();
    tasks.push(
        tokio::spawn(async move {
            while let Some(raw) = conn.read_datagram().await {
                if let Ok(frame) = NvWireFrame::decode(&raw, max_len)
                    && !frame.channel.is_rpc_lane()
                {
                    router_d.route(frame).await;
                }
            }
        })
        .abort_handle(),
    );
    tasks.push(
        tokio::spawn(run_client_reader(StreamReader(stream0.1), router, max_len)).abort_handle(),
    );

    NvWireClient::from_parts(
        ack.session_id.0,
        transport,
        dedicated,
        ClientParts {
            outbound_tx: out_tx,
            inbound_rx,
            rpc_out_tx,
            router: parts_router,
            signals: parts_signals,
        },
        tasks,
    )
}

impl NvWireClient {
    /// Connects over raw QUIC (`nv-wire-2` ALPN) with SHA-256 certificate pinning.
    pub async fn connect_quic(
        addr: SocketAddr,
        config: &NvWireClientConfig,
    ) -> Result<Self, NvWireTransportError> {
        let cert_hash = config.cert_sha256.ok_or_else(|| {
            NvWireTransportError::Tls("QUIC connect requires pinned cert_sha256".to_owned())
        })?;
        let client_cfg = build_quic_client_config_with_transport(
            cert_hash,
            config.quic_keep_alive_interval,
            config.quic_max_idle_timeout,
        )?;
        let bind_addr: SocketAddr = if addr.is_ipv6() {
            SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0))
        } else {
            SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, 0))
        };
        let udp = std::net::UdpSocket::bind(bind_addr)
            .map_err(|e| NvWireTransportError::Io(e.to_string()))?;
        let ep_cfg = web_transport_quinn::crypto::endpoint_config()
            .map_err(|e| NvWireTransportError::Tls(e.to_string()))?;
        let mut endpoint = quinn::Endpoint::new(ep_cfg, None, udp, Arc::new(quinn::TokioRuntime))
            .map_err(|e| NvWireTransportError::Io(e.to_string()))?;
        endpoint.set_default_client_config(client_cfg);

        let handshake = async {
            let conn = endpoint
                .connect(addr, &config.server_name)
                .map_err(|e| NvWireTransportError::Connect(e.to_string()))?
                .await
                .map_err(|e| NvWireTransportError::Connect(e.to_string()))?;
            let (mut send, mut recv) = QuicConn::open_bi(&conn).await?;
            let ack = exchange_hello::<quinn::Connection>(&mut send, &mut recv, config).await?;
            let stream1 = open_rpc_stream(&conn, &ack).await?;
            Ok::<_, NvWireTransportError>((conn, (send, recv), stream1, ack))
        };
        let (conn, stream0, stream1, ack) = tokio::time::timeout(config.connect_timeout, handshake)
            .await
            .map_err(|_| NvWireTransportError::Connect("QUIC handshake timed out".to_owned()))??;
        Ok(spawn_quic_client(
            conn,
            stream0,
            stream1,
            ack,
            NvWireTransportKind::Quic,
            config.max_frame_bytes,
            endpoint,
        ))
    }

    /// Connects over real HTTP/3 WebTransport (`h3` ALPN) with 13-day ECDSA SHA-256 cert pinning.
    pub async fn connect_webtransport(
        url_str: &str,
        config: &NvWireClientConfig,
    ) -> Result<Self, NvWireTransportError> {
        let _ = ensure_crypto_provider();
        let cert_hash = config.cert_sha256.ok_or_else(|| {
            NvWireTransportError::Tls("WebTransport connect requires pinned cert_sha256".to_owned())
        })?;
        let parsed_url = url::Url::parse(url_str)
            .map_err(|e| NvWireTransportError::Connect(format!("invalid WT url: {e}")))?;

        let transport = build_quic_transport_config_raw(
            config.quic_keep_alive_interval,
            config.quic_max_idle_timeout,
        )?;

        let client = web_transport_quinn::ClientBuilder::new()
            .with_transport_config(transport)
            .with_server_certificate_hashes(vec![cert_hash.to_vec()])
            .map_err(|e| NvWireTransportError::Tls(format!("WT client builder failed: {e}")))?;

        let handshake = async {
            let session = client.connect(parsed_url).await.map_err(|e| {
                NvWireTransportError::Connect(format!("WebTransport connect failed: {e}"))
            })?;
            let (mut send, mut recv) = QuicConn::open_bi(&session).await?;
            let ack =
                exchange_hello::<web_transport_quinn::Session>(&mut send, &mut recv, config)
                    .await?;
            let stream1 = open_rpc_stream(&session, &ack).await?;
            Ok::<_, NvWireTransportError>((session, (send, recv), stream1, ack))
        };
        let (session, stream0, stream1, ack) =
            tokio::time::timeout(config.connect_timeout, handshake)
                .await
                .map_err(|_| {
                    NvWireTransportError::Connect("WebTransport handshake timed out".to_owned())
                })??;
        Ok(spawn_quic_client(
            session,
            stream0,
            stream1,
            ack,
            NvWireTransportKind::WebTransport,
            config.max_frame_bytes,
            (),
        ))
    }

    /// Happy-Eyeballs race: attempts QUIC (`nv-wire-2`) immediately, and if QUIC fails early or
    /// exceeds `config.fallback_delay` (default `250ms`), races `wss_url` in parallel. First wins.
    pub async fn connect_happy_eyeballs(
        quic_addr: SocketAddr,
        wss_url: &str,
        config: &NvWireClientConfig,
    ) -> Result<Self, NvWireTransportError> {
        let quic_fut = Self::connect_quic(quic_addr, config);
        tokio::pin!(quic_fut);

        let quic_early = tokio::select! {
            res = &mut quic_fut => Some(res),
            _ = tokio::time::sleep(config.fallback_delay) => None,
        };

        if let Some(Ok(client)) = quic_early {
            return Ok(client);
        }
        if let Some(Err(NvWireTransportError::Auth(msg))) = quic_early {
            return Err(NvWireTransportError::Auth(msg));
        }

        let wss_fut = Self::connect_ws(wss_url, config);
        tokio::pin!(wss_fut);

        if quic_early.is_some() {
            return wss_fut.await;
        }

        tokio::select! {
            q_res = &mut quic_fut => match q_res {
                Ok(c) => Ok(c),
                Err(e @ NvWireTransportError::Auth(_)) => Err(e),
                Err(_) => wss_fut.await,
            },
            w_res = &mut wss_fut => match w_res {
                Ok(c) => Ok(c),
                Err(e @ NvWireTransportError::Auth(_)) => Err(e),
                Err(_) => quic_fut.await,
            },
        }
    }
}
