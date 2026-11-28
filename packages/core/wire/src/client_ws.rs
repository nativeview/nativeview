//! TLS WebSocket (`wss://` / `ws://`) and URI-based dispatch helpers for [`NveWireClient`].

use std::borrow::Cow;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};
use tokio_tungstenite::tungstenite::Message;

use nve_wire_core::{NveWireFrame, NveWireTransportKind, NveWireUri};

use crate::client::{decode_hello_response, encode_hello, ClientParts, NveWireClient};
use crate::client_inbound::{run_client_reader, run_client_writer, ClientIo};
use crate::io::{WsReader, WsWriter};
use crate::tls::build_pinned_client_tls_config;
use crate::{NveWireClientConfig, NveWireTransportError};

fn strip_ipv6_brackets(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host)
}

fn format_url_host(host: &str) -> Cow<'_, str> {
    let bare = strip_ipv6_brackets(host);
    if bare.contains(':') {
        Cow::Owned(format!("[{bare}]"))
    } else {
        Cow::Borrowed(bare)
    }
}

async fn resolve_socket_addr(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<SocketAddr, NveWireTransportError> {
    let bare = strip_ipv6_brackets(host);
    let mut addrs = tokio::time::timeout(timeout, tokio::net::lookup_host((bare, port)))
        .await
        .map_err(|_| NveWireTransportError::Connect("DNS lookup timed out".to_owned()))?
        .map_err(|e| NveWireTransportError::Connect(e.to_string()))?;
    addrs
        .next()
        .ok_or_else(|| NveWireTransportError::Connect("could not resolve host".to_owned()))
}

impl NveWireClient {
    /// Connects over TLS WebSocket (`wss://`) with SHA-256 cert pinning, or local `ws://`.
    ///
    /// Wraps the entire TCP dial, TLS handshake, WebSocket upgrade, and `Hello`/`HelloAck`
    /// exchange inside `config.connect_timeout`.
    pub async fn connect_ws(
        url_str: &str,
        config: &NveWireClientConfig,
    ) -> Result<Self, NveWireTransportError> {
        let parsed = url::Url::parse(url_str)
            .map_err(|e| NveWireTransportError::Connect(format!("invalid WS url: {e}")))?;
        let host = match parsed.host() {
            Some(url::Host::Ipv6(ip)) => ip.to_string(),
            Some(url::Host::Ipv4(ip)) => ip.to_string(),
            Some(url::Host::Domain(domain)) => domain.to_owned(),
            None => {
                return Err(NveWireTransportError::Connect(
                    "WS url missing host".to_owned(),
                ))
            }
        };
        let is_tls = parsed.scheme() == "wss";
        let port = parsed
            .port_or_known_default()
            .ok_or_else(|| NveWireTransportError::Connect("WS url missing port".to_owned()))?;

        let handshake_fut = async move {
            let tcp = TcpStream::connect((host.as_str(), port))
                .await
                .map_err(|e| NveWireTransportError::Connect(e.to_string()))?;
            let _ = tcp.set_nodelay(true);

            let mut ws_req = url_str
                .into_client_request()
                .map_err(|e| NveWireTransportError::Connect(format!("WS request build failed: {e}")))?;
            for (k, v) in &config.ws_extra_headers {
                let name = HeaderName::from_bytes(k.as_bytes()).map_err(|e| {
                    NveWireTransportError::Connect(format!("invalid WS header name {k:?}: {e}"))
                })?;
                let val = HeaderValue::from_str(v).map_err(|e| {
                    NveWireTransportError::Connect(format!("invalid WS header value for {k:?}: {e}"))
                })?;
                ws_req.headers_mut().append(name, val);
            }

            if is_tls {
                let cert_hash = config.cert_sha256.ok_or_else(|| {
                    NveWireTransportError::Tls("WSS connect requires pinned cert_sha256".to_owned())
                })?;
                let tls_cfg =
                    build_pinned_client_tls_config(cert_hash, vec![b"http/1.1".to_vec()])?;
                let connector = TlsConnector::from(Arc::new(tls_cfg));
                let sni = ServerName::try_from(config.server_name.clone())
                    .map_err(|e| NveWireTransportError::Tls(e.to_string()))?;
                let tls_stream = connector
                    .connect(sni, tcp)
                    .await
                    .map_err(|e| NveWireTransportError::Tls(e.to_string()))?;
                let (ws, _) = tokio_tungstenite::client_async(ws_req, tls_stream)
                    .await
                    .map_err(|e| NveWireTransportError::Connect(e.to_string()))?;
                Self::finish_ws_handshake(ws, NveWireTransportKind::Wss, config).await
            } else {
                let (ws, _) = tokio_tungstenite::client_async(ws_req, tcp)
                    .await
                    .map_err(|e| NveWireTransportError::Connect(e.to_string()))?;
                Self::finish_ws_handshake(ws, NveWireTransportKind::Ws, config).await
            }
        };

        tokio::time::timeout(config.connect_timeout, handshake_fut)
            .await
            .map_err(|_| NveWireTransportError::Connect("WS handshake timed out".to_owned()))?
    }

    async fn finish_ws_handshake<S>(
        ws: tokio_tungstenite::WebSocketStream<S>,
        transport_kind: NveWireTransportKind,
        config: &NveWireClientConfig,
    ) -> Result<Self, NveWireTransportError>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let (mut sink, mut stream) = ws.split();
        let hello_bytes = encode_hello(config, false)?;
        sink.send(Message::Binary(Bytes::from(hello_bytes)))
            .await
            .map_err(|e| NveWireTransportError::Io(e.to_string()))?;

        let ack = loop {
            match stream.next().await {
                Some(Ok(Message::Binary(raw))) => {
                    let frame = NveWireFrame::decode(&raw, config.max_frame_bytes)?;
                    break decode_hello_response(frame)?;
                }
                Some(Ok(Message::Ping(data))) => {
                    let _ = sink.send(Message::Pong(data)).await;
                }
                Some(Ok(Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) | None => {
                    return Err(NveWireTransportError::Connect(
                        "WS peer closed before HelloAck".to_owned(),
                    ))
                }
                Some(Ok(_)) => {
                    return Err(NveWireTransportError::Connect(
                        "unexpected non-binary WS message before HelloAck".to_owned(),
                    ))
                }
                Some(Err(e)) => return Err(NveWireTransportError::Io(e.to_string())),
            }
        };

        let ClientIo {
            router,
            inbound_rx,
            out_tx,
            out_rx,
            rpc_out_tx,
            rpc_out_rx,
            signals,
        } = ClientIo::new();
        let parts_router = router.clone();
        let parts_signals = signals.clone();

        let writer_jh = tokio::spawn(run_client_writer(
            WsWriter(sink),
            out_rx,
            Some(rpc_out_rx),
            None::<fn(Bytes)>,
            || async {},
            signals,
        ));
        let reader_jh = tokio::spawn(run_client_reader(
            WsReader(stream),
            router,
            config.max_frame_bytes,
        ));

        Ok(Self::from_parts(
            ack.session_id,
            transport_kind,
            false,
            ClientParts {
                outbound_tx: out_tx,
                inbound_rx,
                rpc_out_tx,
                router: parts_router,
                signals: parts_signals,
            },
            vec![writer_jh.abort_handle(), reader_jh.abort_handle()],
        ))
    }

    /// Synchronous blocking helper that creates an internal Tokio runtime and connects via `uri`.
    pub fn connect_uri_sync(
        uri: &NveWireUri,
        config: &NveWireClientConfig,
    ) -> Result<Self, NveWireTransportError> {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|e| NveWireTransportError::Io(e.to_string()))?,
        );
        let mut client = rt.block_on(Self::connect_uri_async(uri, config))?;
        client.set_runtime(rt);
        Ok(client)
    }

    /// Connects according to `uri.transport` (and available QUIC/WSS ports) using async DNS
    /// resolution bounded by `config.connect_timeout`.
    pub async fn connect_uri_async(
        uri: &NveWireUri,
        config: &NveWireClientConfig,
    ) -> Result<Self, NveWireTransportError> {
        let mut cfg = config.clone();
        if cfg.bearer_token.is_empty() && !uri.token.is_empty() {
            cfg.bearer_token = uri.token.clone();
        }
        if cfg.cert_sha256.is_none() {
            cfg.cert_sha256 = uri.cert_sha256;
        }
        let host = &uri.host;
        let url_host = format_url_host(host);
        let path = if uri.path.starts_with('/') {
            uri.path.as_str()
        } else {
            "/nve-wire"
        };
        let timeout = cfg.connect_timeout;

        let connect_fut = async {
            match uri.transport {
                NveWireTransportKind::Quic => {
                    let port = uri.quic_port.or(uri.wss_port).ok_or_else(|| {
                        NveWireTransportError::Connect("missing QUIC port".to_owned())
                    })?;
                    let addr = resolve_socket_addr(host, port, timeout).await?;
                    Self::connect_quic(addr, &cfg).await
                }
                NveWireTransportKind::WebTransport => {
                    let port = uri.quic_port.or(uri.wss_port).ok_or_else(|| {
                        NveWireTransportError::Connect("missing WebTransport port".to_owned())
                    })?;
                    let url = format!("https://{url_host}:{port}{path}");
                    Self::connect_webtransport(&url, &cfg).await
                }
                NveWireTransportKind::Wss => {
                    let port = uri.wss_port.or(uri.quic_port).ok_or_else(|| {
                        NveWireTransportError::Connect("missing WSS port".to_owned())
                    })?;
                    let url = format!("wss://{url_host}:{port}{path}");
                    Self::connect_ws(&url, &cfg).await
                }
                NveWireTransportKind::Ws => {
                    let port = uri.wss_port.or(uri.quic_port).ok_or_else(|| {
                        NveWireTransportError::Connect("missing WS port".to_owned())
                    })?;
                    let url = format!("ws://{url_host}:{port}{path}");
                    Self::connect_ws(&url, &cfg).await
                }
                NveWireTransportKind::Auto => match (uri.quic_port, uri.wss_port) {
                    (Some(qp), Some(wp)) => {
                        let scheme = if cfg.cert_sha256.is_some() { "wss" } else { "ws" };
                        let ws_url = format!("{scheme}://{url_host}:{wp}{path}");
                        if cfg.cert_sha256.is_some() {
                            let addr = resolve_socket_addr(host, qp, timeout).await?;
                            Self::connect_happy_eyeballs(addr, &ws_url, &cfg).await
                        } else {
                            Self::connect_ws(&ws_url, &cfg).await
                        }
                    }
                    (Some(qp), None) => {
                        let addr = resolve_socket_addr(host, qp, timeout).await?;
                        Self::connect_quic(addr, &cfg).await
                    }
                    (None, Some(wp)) => {
                        let scheme = if cfg.cert_sha256.is_some() { "wss" } else { "ws" };
                        let ws_url = format!("{scheme}://{url_host}:{wp}{path}");
                        Self::connect_ws(&ws_url, &cfg).await
                    }
                    (None, None) => Err(NveWireTransportError::Connect(
                        "URI specifies neither QUIC nor WSS port".to_owned(),
                    )),
                },
            }
        };

        tokio::time::timeout(timeout, connect_fut)
            .await
            .map_err(|_| NveWireTransportError::Connect("wire connect timed out".to_owned()))?
    }
}
