//! Unified `NvWireClient` supporting raw QUIC (`nv-wire-2`), HTTP/3 WebTransport (`h3`),
//! TLS WebSocket (`wss://`), and Happy-Eyeballs racing (QUIC first, 250ms WSS fallback).
//!
//! Connection setup lives in `client_quic` (QUIC / WebTransport) and `client_ws` (WSS / WS /
//! URI dispatch); this module owns the transport-agnostic client handle.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use crossbeam_channel::Receiver;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use nativeview_wire_core::{
    NvWireChannel, NvWireFrame, NvWireHello, NvWireHelloAck, NvWireKind, NvWireMetrics,
    NvWireRejectReason, NvWireTransportKind, NV_WIRE_CAP_DEDICATED_RPC_STREAM,
    NV_WIRE_FLAG_DATAGRAM,
};

pub(crate) mod inbound;
mod quic;
mod ws;

use inbound::{
    ClientInboundEvent, ClientOut, ClientStats, InboundRouter, WriterSignals,
};
use crate::rpc_lane::{RpcLane, RpcLaneEvent, RpcLaneSender};
use crate::{NvWireClientConfig, NvWireTransportError};

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClientSessionId(u32);

/// Connected `nativeview-wire` client (QUIC, WebTransport, WSS, or Happy-Eyeballs).
pub struct NvWireClient {
    session_id: ClientSessionId,
    transport_kind: NvWireTransportKind,
    dedicated_rpc_stream: bool,
    outbound_tx: mpsc::Sender<ClientOut>,
    inbound_rx: Receiver<NvWireFrame>,
    inbound_notify: Arc<tokio::sync::Notify>,
    writer_done: Arc<tokio::sync::Notify>,
    writer_exited: Arc<AtomicBool>,
    stats: Arc<ClientStats>,
    rpc_out_tx: mpsc::Sender<Bytes>,
    router: InboundRouter,
    runtime_handle: tokio::runtime::Handle,
    next_sequence: AtomicU32,
    closed: AtomicBool,
    task_aborts: Mutex<Vec<AbortHandle>>,
    _runtime: Option<Arc<tokio::runtime::Runtime>>,
}

/// Remaining [`ClientIo`] parts once the transport tasks own their receivers.
pub(crate) struct ClientParts {
    pub(crate) outbound_tx: mpsc::Sender<ClientOut>,
    pub(crate) inbound_rx: Receiver<NvWireFrame>,
    pub(crate) rpc_out_tx: mpsc::Sender<Bytes>,
    pub(crate) router: InboundRouter,
    pub(crate) signals: WriterSignals,
}

impl NvWireClient {
    pub(crate) fn from_parts(
        session_id: u32,
        transport_kind: NvWireTransportKind,
        dedicated_rpc_stream: bool,
        parts: ClientParts,
        task_aborts: Vec<AbortHandle>,
    ) -> Self {
        Self {
            session_id: ClientSessionId(session_id),
            transport_kind,
            dedicated_rpc_stream,
            outbound_tx: parts.outbound_tx,
            inbound_rx: parts.inbound_rx,
            inbound_notify: parts.router.notify.clone(),
            writer_done: parts.signals.done.clone(),
            writer_exited: parts.signals.exited.clone(),
            stats: parts.router.stats.clone(),
            rpc_out_tx: parts.rpc_out_tx,
            router: parts.router,
            runtime_handle: tokio::runtime::Handle::current(),
            next_sequence: AtomicU32::new(2),
            closed: AtomicBool::new(false),
            task_aborts: Mutex::new(task_aborts),
            _runtime: None,
        }
    }

    pub(crate) fn set_runtime(&mut self, rt: Arc<tokio::runtime::Runtime>) {
        self._runtime = Some(rt);
    }

    /// Returns the server-assigned `HelloAck.session_id` for this connection.
    #[inline]
    pub fn session_id(&self) -> u32 {
        self.session_id.0
    }

    /// Returns the negotiated transport kind (`Quic`, `WebTransport`, `Wss`, or `Ws`).
    #[inline]
    pub fn transport_kind(&self) -> NvWireTransportKind {
        self.transport_kind
    }

    /// `true` when `Rpc | Push` frames ride a dedicated QUIC / WebTransport stream 1.
    #[inline]
    pub fn has_dedicated_rpc_stream(&self) -> bool {
        self.dedicated_rpc_stream
    }

    /// Returns `true` while the underlying transport stream is still live.
    #[inline]
    pub fn is_connected(&self) -> bool {
        self.stats.connected.load(Ordering::Acquire)
    }

    /// Returns a snapshot of cumulative client traffic and frame metrics.
    #[inline]
    pub fn metrics(&self) -> NvWireMetrics {
        self.stats.snapshot(self.session_id.0)
    }

    #[inline]
    pub(crate) fn dropped_inbound(&self) -> u64 {
        self.stats.dropped_inbound.load(Ordering::Acquire)
    }

    /// Takes (once) this connection's lossless `Rpc | Push` lane, lazily installing the inbound
    /// demux channel so UI-only clients never block stream 0 on unread `Rpc | Push` frames.
    pub fn take_rpc_lane(&self) -> Option<RpcLane> {
        let (events, initial_epoch) = self.router.install_rpc_events()?;
        Some(RpcLane {
            sender: RpcLaneSender::direct(self.rpc_out_tx.clone()),
            events,
            initial_epoch,
            runtime: self.runtime_handle.clone(),
        })
    }

    pub(crate) fn take_rpc_events(&self) -> Option<mpsc::Receiver<RpcLaneEvent>> {
        self.router.install_rpc_events().map(|(rx, _)| rx)
    }

    /// Lossless send of one pre-encoded `Rpc | Push` frame (awaits lane capacity).
    pub(crate) async fn send_rpc_frame(&self, frame: Bytes) -> Result<(), NvWireTransportError> {
        let len = frame.len() as u64;
        self.rpc_out_tx
            .send(frame)
            .await
            .map_err(|_| NvWireTransportError::Io("wire client RPC lane closed".to_owned()))?;
        self.stats.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
        Ok(())
    }

    fn alloc_seq(&self) -> u32 {
        self.next_sequence.fetch_add(1, Ordering::Relaxed)
    }

    fn send_outbound(&self, cmd: ClientOut, byte_len: u64) -> Result<(), NvWireTransportError> {
        self.outbound_tx.try_send(cmd).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                NvWireTransportError::Backpressure("wire client outbound queue full".to_owned())
            }
            mpsc::error::TrySendError::Closed(_) => {
                NvWireTransportError::Io("wire client outbound closed".to_owned())
            }
        })?;
        self.stats
            .wire_bytes_tx
            .fetch_add(byte_len, Ordering::Relaxed);
        Ok(())
    }

    /// Encodes and queues a reliable [`NvWireFrame`] onto the primary stream.
    pub fn send_frame(&self, frame: &NvWireFrame) -> Result<(), NvWireTransportError> {
        let header = frame.header()?;
        let bytes = crate::framing::encode_wire_frame_bytes(header, &frame.payload)?;
        let len = bytes.len() as u64;
        self.send_outbound(ClientOut::Stream(bytes), len)
    }

    /// Encodes and queues an unreliable RFC 9221 datagram [`NvWireFrame`] without cloning `frame`.
    pub fn send_datagram(&self, frame: &NvWireFrame) -> Result<(), NvWireTransportError> {
        let mut header = frame.header()?;
        header.flags |= NV_WIRE_FLAG_DATAGRAM;
        let bytes = crate::framing::encode_wire_frame_bytes(header, &frame.payload)?;
        let len = bytes.len() as u64;
        self.send_outbound(ClientOut::Datagram(bytes), len)
    }

    /// Wraps `event_ring_bytes` in an `EventBatch` frame on `InputEvents` and queues it.
    pub fn send_events(
        &self,
        event_ring_bytes: impl AsRef<[u8]>,
    ) -> Result<(), NvWireTransportError> {
        self.send_events_with_sequence(self.alloc_seq(), event_ring_bytes)
    }

    /// Wraps `event_ring_bytes` in an `EventBatch` frame on `InputEvents` with an explicit wire
    /// `sequence` so callers can correlate server [`NvWireKind::DispatchOutcome`] replies.
    pub fn send_events_with_sequence(
        &self,
        sequence: u32,
        event_ring_bytes: impl AsRef<[u8]>,
    ) -> Result<(), NvWireTransportError> {
        let bytes = crate::framing::encode_wire_frame_parts(
            NvWireChannel::InputEvents,
            NvWireKind::EventBatch,
            nativeview_wire_core::NV_WIRE_FLAG_XXH64,
            sequence,
            event_ring_bytes.as_ref(),
        )?;
        let len = bytes.len() as u64;
        self.send_outbound(ClientOut::Stream(bytes), len)?;
        self.stats.events_sent.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Queues an explicit `KeyframeRequest` asking the server for a fresh `SceneKeyframe`.
    pub fn request_keyframe(&self) -> Result<(), NvWireTransportError> {
        let bytes = crate::framing::encode_wire_frame_parts(
            NvWireChannel::Control,
            NvWireKind::KeyframeRequest,
            nativeview_wire_core::NV_WIRE_FLAG_XXH64,
            self.alloc_seq(),
            &[],
        )?;
        let len = bytes.len() as u64;
        self.send_outbound(ClientOut::Stream(bytes), len)
    }

    pub(crate) fn request_keyframe_reconnect_init(&self) -> Result<(), NvWireTransportError> {
        let marker = [crate::KEYFRAME_REQ_RECONNECT_INIT];
        let bytes = crate::framing::encode_wire_frame_parts(
            NvWireChannel::Control,
            NvWireKind::KeyframeRequest,
            nativeview_wire_core::NV_WIRE_FLAG_XXH64,
            self.alloc_seq(),
            &marker,
        )?;
        let len = bytes.len() as u64;
        self.send_outbound(ClientOut::Stream(bytes), len)
    }

    pub(crate) async fn send_keyframe_request_async(
        &self,
        reconnect_init: bool,
    ) -> Result<(), NvWireTransportError> {
        let marker = [crate::KEYFRAME_REQ_RECONNECT_INIT];
        let payload: &[u8] = if reconnect_init { &marker } else { &[] };
        let bytes = crate::framing::encode_wire_frame_parts(
            NvWireChannel::Control,
            NvWireKind::KeyframeRequest,
            nativeview_wire_core::NV_WIRE_FLAG_XXH64,
            self.alloc_seq(),
            payload,
        )?;
        let len = bytes.len() as u64;
        self.outbound_tx
            .send(ClientOut::Stream(bytes))
            .await
            .map_err(|_| NvWireTransportError::Io("wire client outbound closed".to_owned()))?;
        self.stats.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
        Ok(())
    }

    /// Reliably sends a `FrameAck` control frame, awaiting outbound stream capacity so backpressure
    /// from input bursts never drops a scene-commit acknowledgement.
    pub(crate) async fn send_frame_ack_async(
        &self,
        acked_sequence: u32,
        status: u8,
    ) -> Result<(), NvWireTransportError> {
        let stack = nativeview_wire_core::encode_frame_ack_frame(self.alloc_seq(), acked_sequence, status)?;
        let bytes = Bytes::copy_from_slice(&stack);
        let len = bytes.len() as u64;
        self.outbound_tx
            .send(ClientOut::Stream(bytes))
            .await
            .map_err(|_| NvWireTransportError::Io("wire client outbound closed".to_owned()))?;
        self.stats.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
        Ok(())
    }

    /// Non-blocking pop of the next inbound [`NvWireFrame`], if one is queued.
    pub fn try_recv_frame(&self) -> Option<NvWireFrame> {
        self.inbound_rx.try_recv().ok()
    }

    /// Blocks up to `timeout` waiting for the next inbound [`NvWireFrame`].
    pub fn recv_frame_timeout(&self, timeout: Duration) -> Option<NvWireFrame> {
        self.inbound_rx.recv_timeout(timeout).ok()
    }

    pub(crate) async fn next_inbound_event(&self) -> Option<ClientInboundEvent> {
        loop {
            let notified = self.inbound_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.stats.inbound_overflow.swap(false, Ordering::AcqRel) {
                return Some(ClientInboundEvent::Overflowed);
            }
            if let Ok(frame) = self.inbound_rx.try_recv() {
                return Some(ClientInboundEvent::Frame(frame));
            }
            if !self.stats.connected.load(Ordering::Acquire) {
                if self.stats.inbound_overflow.swap(false, Ordering::AcqRel) {
                    return Some(ClientInboundEvent::Overflowed);
                }
                return self.inbound_rx.try_recv().ok().map(ClientInboundEvent::Frame);
            }
            notified.await;
        }
    }

    /// Awaits the next inbound [`NvWireFrame`], returning `None` once disconnected and drained.
    pub async fn next_frame(&self) -> Option<NvWireFrame> {
        loop {
            match self.next_inbound_event().await? {
                ClientInboundEvent::Frame(f) => return Some(f),
                ClientInboundEvent::Overflowed => continue,
            }
        }
    }

    /// Awaits the next inbound [`NvWireFrame`] up to `timeout`.
    pub async fn recv_frame_async(&self, timeout: Duration) -> Option<NvWireFrame> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.inbound_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Ok(frame) = self.inbound_rx.try_recv() {
                return Some(frame);
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.inbound_rx.try_recv().ok();
            }
        }
    }

    fn abort_tasks(&self) {
        let mut aborts = self.task_aborts.lock().unwrap_or_else(|e| e.into_inner());
        for h in aborts.drain(..) {
            h.abort();
        }
    }

    /// Sends a single graceful `Bye` + `Close` and waits up to `flush_timeout` for the writer
    /// task to flush before aborting all remaining transport tasks.
    pub async fn close_graceful(&self, flush_timeout: Duration) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.stats.connected.store(false, Ordering::Release);
        let done = self.writer_done.notified();
        tokio::pin!(done);
        done.as_mut().enable();
        let deadline = tokio::time::Instant::now() + flush_timeout;
        let bye = NvWireFrame::new(NvWireKind::Bye, self.alloc_seq(), Vec::new());
        if let Ok(encoded) = bye.encode() {
            let _ = tokio::time::timeout_at(
                deadline,
                self.outbound_tx.send(ClientOut::Stream(Bytes::from(encoded))),
            )
            .await;
        }
        let close_queued = matches!(
            tokio::time::timeout_at(deadline, self.outbound_tx.send(ClientOut::Close)).await,
            Ok(Ok(()))
        );
        if close_queued && !self.writer_exited.load(Ordering::Acquire) {
            let _ = tokio::time::timeout_at(deadline, done).await;
        }
        self.abort_tasks();
        self.router.on_disconnect_sync();
    }

    /// Best-effort synchronous close sending `Bye`, aborting transport tasks, and closing the RPC lane.
    pub fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.stats.connected.store(false, Ordering::Release);
        let bye = NvWireFrame::new(NvWireKind::Bye, self.alloc_seq(), Vec::new());
        if let Ok(encoded) = bye.encode() {
            let _ = self
                .outbound_tx
                .try_send(ClientOut::Stream(Bytes::from(encoded)));
        }
        let _ = self.outbound_tx.try_send(ClientOut::Close);
        self.abort_tasks();
        self.router.on_disconnect_sync();
    }
}

impl Drop for NvWireClient {
    fn drop(&mut self) {
        self.close();
    }
}

pub(crate) fn encode_hello(
    config: &NvWireClientConfig,
    dedicated_rpc_stream: bool,
) -> Result<Vec<u8>, NvWireTransportError> {
    let mut hello = NvWireHello::new(config.bearer_token.clone(), config.client_name.clone());
    if dedicated_rpc_stream {
        hello.capabilities |= NV_WIRE_CAP_DEDICATED_RPC_STREAM;
    }
    let payload = hello.encode()?;
    Ok(NvWireFrame::new(NvWireKind::Hello, 1, payload).encode()?)
}

pub(crate) fn decode_hello_response(
    frame: NvWireFrame,
) -> Result<NvWireHelloAck, NvWireTransportError> {
    match frame.kind {
        NvWireKind::HelloAck => Ok(NvWireHelloAck::decode(&frame.payload)?),
        NvWireKind::Reject => {
            let (reason, detail) = NvWireRejectReason::decode(&frame.payload)?;
            Err(NvWireTransportError::Auth(format!(
                "rejected ({reason:?}): {detail}"
            )))
        }
        other => Err(NvWireTransportError::Connect(format!(
            "unexpected handshake reply kind: {other:?}"
        ))),
    }
}
