//! Transport-generic frame I/O seams shared by every client and server peer task:
//! [`FrameWriter`] / [`FrameReader`] over QUIC/WebTransport byte streams and WebSocket messages,
//! [`QuicConn`] over raw QUIC (`nve-wire-2`) connections and HTTP/3 WebTransport sessions, and the
//! biased `Rpc | Push`-first outbound merge used when no dedicated stream 1 was negotiated.

use std::future::Future;
#[cfg(feature = "server")]
use std::time::Duration;

use bytes::Bytes;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use nve_wire_core::{NveWireChannel, NveWireFrame, NveWireKind};

use crate::framing::{read_stream_frame, write_stream_raw};
use crate::NveWireTransportError;

/// Upper bound for the dedicated stream-1 accept + bind handshake after `HelloAck`.
#[cfg(feature = "server")]
pub(crate) const RPC_STREAM_BIND_TIMEOUT: Duration = Duration::from_secs(5);

/// Grace period letting a peer drain a `Reject` frame before the connection is dropped.
#[cfg(feature = "server")]
pub(crate) const REJECT_LINGER: Duration = Duration::from_millis(250);

/// First frame a client writes on dedicated stream 1: an empty `Ping` on the `Rpc` channel (QUIC
/// only surfaces a peer-opened stream to `accept_bi` once bytes arrive on it).
#[cfg(feature = "client")]
pub(crate) fn rpc_stream_bind_frame() -> Result<Vec<u8>, NveWireTransportError> {
    Ok(NveWireFrame::new(NveWireKind::Ping, 0, Vec::new())
        .with_channel(NveWireChannel::Rpc)
        .encode()?)
}

#[cfg(feature = "server")]
#[inline]
pub(crate) fn is_rpc_stream_bind(frame: &NveWireFrame) -> bool {
    frame.kind == NveWireKind::Ping && frame.channel == NveWireChannel::Rpc
}

/// Writes pre-encoded `NveWireFrame` bytes onto one ordered transport lane.
pub(crate) trait FrameWriter: Send + 'static {
    fn write_frame(
        &mut self,
        bytes: Bytes,
    ) -> impl Future<Output = Result<(), NveWireTransportError>> + Send;
    /// Gracefully finishes the lane (QUIC `FIN` / WebSocket close).
    fn finish(&mut self) -> impl Future<Output = ()> + Send;
}

/// Reads validated `NveWireFrame`s from one ordered transport lane (`Ok(None)` on clean EOF).
pub(crate) trait FrameReader: Send + 'static {
    fn read_frame(
        &mut self,
        max_frame_bytes: usize,
    ) -> impl Future<Output = Result<Option<NveWireFrame>, NveWireTransportError>> + Send;
}

/// QUIC / WebTransport byte-stream writer.
pub(crate) struct StreamWriter<W>(pub(crate) W);
/// QUIC / WebTransport byte-stream reader.
pub(crate) struct StreamReader<R>(pub(crate) R);

impl<W: AsyncWrite + Unpin + Send + 'static> FrameWriter for StreamWriter<W> {
    async fn write_frame(&mut self, bytes: Bytes) -> Result<(), NveWireTransportError> {
        write_stream_raw(&mut self.0, &bytes).await
    }

    async fn finish(&mut self) {
        let _ = self.0.shutdown().await;
    }
}

impl<R: AsyncRead + Unpin + Send + 'static> FrameReader for StreamReader<R> {
    async fn read_frame(
        &mut self,
        max_frame_bytes: usize,
    ) -> Result<Option<NveWireFrame>, NveWireTransportError> {
        read_stream_frame(&mut self.0, max_frame_bytes).await
    }
}

/// WebSocket binary-message writer (`wss://` / loopback `ws://`).
pub(crate) struct WsWriter<S>(pub(crate) SplitSink<WebSocketStream<S>, Message>);
/// WebSocket binary-message reader (`wss://` / loopback `ws://`).
pub(crate) struct WsReader<S>(pub(crate) SplitStream<WebSocketStream<S>>);

impl<S> FrameWriter for WsWriter<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    async fn write_frame(&mut self, bytes: Bytes) -> Result<(), NveWireTransportError> {
        self.0
            .send(Message::Binary(bytes))
            .await
            .map_err(|e| NveWireTransportError::Io(e.to_string()))
    }

    async fn finish(&mut self) {
        let _ = self.0.close().await;
    }
}

impl<S> FrameReader for WsReader<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    async fn read_frame(
        &mut self,
        max_frame_bytes: usize,
    ) -> Result<Option<NveWireFrame>, NveWireTransportError> {
        loop {
            match self.0.next().await {
                Some(Ok(Message::Binary(raw))) => {
                    return Ok(Some(NveWireFrame::decode(&raw, max_frame_bytes)?));
                }
                Some(Ok(Message::Close(_))) | None => return Ok(None),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(NveWireTransportError::Io(e.to_string())),
            }
        }
    }
}

/// Connection-level operations shared by raw QUIC (`quinn::Connection`) and HTTP/3
/// WebTransport (`web_transport_quinn::Session`).
pub(crate) trait QuicConn: Clone + Send + Sync + 'static {
    type Send: AsyncWrite + Unpin + Send + 'static;
    type Recv: AsyncRead + Unpin + Send + 'static;

    #[cfg(feature = "client")]
    fn open_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), NveWireTransportError>> + Send;
    #[cfg(feature = "server")]
    fn accept_bi(
        &self,
    ) -> impl Future<Output = Result<(Self::Send, Self::Recv), NveWireTransportError>> + Send;
    #[cfg(feature = "client")]
    fn send_datagram(&self, bytes: Bytes);
    fn read_datagram(&self) -> impl Future<Output = Option<Bytes>> + Send;
    #[cfg(feature = "client")]
    fn close(&self, code: u32, reason: &[u8]);
    #[cfg(feature = "server")]
    fn closed(&self) -> impl Future<Output = ()> + Send;
}

impl QuicConn for quinn::Connection {
    type Send = quinn::SendStream;
    type Recv = quinn::RecvStream;

    #[cfg(feature = "client")]
    async fn open_bi(&self) -> Result<(Self::Send, Self::Recv), NveWireTransportError> {
        quinn::Connection::open_bi(self)
            .await
            .map_err(|e| NveWireTransportError::Connect(e.to_string()))
    }

    #[cfg(feature = "server")]
    async fn accept_bi(&self) -> Result<(Self::Send, Self::Recv), NveWireTransportError> {
        quinn::Connection::accept_bi(self)
            .await
            .map_err(|e| NveWireTransportError::Connect(e.to_string()))
    }

    #[cfg(feature = "client")]
    fn send_datagram(&self, bytes: Bytes) {
        let _ = quinn::Connection::send_datagram(self, bytes);
    }

    async fn read_datagram(&self) -> Option<Bytes> {
        quinn::Connection::read_datagram(self).await.ok()
    }

    #[cfg(feature = "client")]
    fn close(&self, code: u32, reason: &[u8]) {
        quinn::Connection::close(self, code.into(), reason);
    }

    #[cfg(feature = "server")]
    async fn closed(&self) {
        let _ = quinn::Connection::closed(self).await;
    }
}

impl QuicConn for web_transport_quinn::Session {
    type Send = web_transport_quinn::SendStream;
    type Recv = web_transport_quinn::RecvStream;

    #[cfg(feature = "client")]
    async fn open_bi(&self) -> Result<(Self::Send, Self::Recv), NveWireTransportError> {
        web_transport_quinn::Session::open_bi(self)
            .await
            .map_err(|e| NveWireTransportError::Connect(e.to_string()))
    }

    #[cfg(feature = "server")]
    async fn accept_bi(&self) -> Result<(Self::Send, Self::Recv), NveWireTransportError> {
        web_transport_quinn::Session::accept_bi(self)
            .await
            .map_err(|e| NveWireTransportError::Connect(e.to_string()))
    }

    #[cfg(feature = "client")]
    fn send_datagram(&self, bytes: Bytes) {
        let _ = web_transport_quinn::Session::send_datagram(self, bytes);
    }

    async fn read_datagram(&self) -> Option<Bytes> {
        web_transport_quinn::Session::read_datagram(self).await.ok()
    }

    #[cfg(feature = "client")]
    fn close(&self, code: u32, reason: &[u8]) {
        web_transport_quinn::Session::close(self, code, reason);
    }

    #[cfg(feature = "server")]
    async fn closed(&self) {
        let _ = web_transport_quinn::Session::closed(self).await;
    }
}

/// Receives the next item from an optional lossless `Rpc | Push` outbound lane, parking forever
/// once the lane is absent (dedicated stream 1 owns it) or closed.
pub(crate) async fn recv_rpc_lane<T>(rx: &mut Option<mpsc::Receiver<T>>) -> Option<T> {
    let Some(lane) = rx.as_mut() else {
        return std::future::pending().await;
    };
    match lane.recv().await {
        Some(item) => Some(item),
        None => {
            *rx = None;
            std::future::pending().await
        }
    }
}

/// Drains a dedicated stream-1 `Rpc | Push` lane into `writer` until the lane or stream closes.
pub(crate) async fn run_rpc_stream_writer<W: FrameWriter>(
    mut writer: W,
    mut rpc_rx: mpsc::Receiver<Bytes>,
) {
    while let Some(bytes) = rpc_rx.recv().await {
        if writer.write_frame(bytes).await.is_err() {
            break;
        }
    }
}
