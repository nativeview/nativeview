//! Cloneable per-peer lossless `Rpc | Push` sender handle ([`NveWireRpcHandle`]).

use std::sync::atomic::Ordering;
use std::sync::Arc;

use bytes::Bytes;
use tokio::sync::mpsc;

use crate::server_state::SharedServerState;
use crate::NveWireTransportError;

/// Cloneable handle for sending lossless `Rpc | Push` frames to individual peers from any task
/// (each peer owns a bounded `PEER_RPC_OUTBOUND_CAP` queue; no mutex is held across `.await`).
#[derive(Clone)]
pub struct NveWireRpcHandle {
    state: Arc<SharedServerState>,
    runtime: tokio::runtime::Handle,
}

impl NveWireRpcHandle {
    pub(crate) fn new(state: Arc<SharedServerState>, runtime: tokio::runtime::Handle) -> Self {
        Self { state, runtime }
    }

    /// Non-blocking send: `Backpressure` when the peer's bounded RPC queue is full, `Io` when the
    /// peer is gone.
    pub fn try_send_to_peer(
        &self,
        session_id: u32,
        frame: Bytes,
    ) -> Result<(), NveWireTransportError> {
        let tx = self.peer_sender(session_id)?;
        let len = frame.len() as u64;
        tx.try_send(frame).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                NveWireTransportError::Backpressure("peer RPC outbound queue full".to_owned())
            }
            mpsc::error::TrySendError::Closed(_) => peer_gone(),
        })?;
        self.record_sent(len);
        Ok(())
    }

    /// Lossless send awaiting queue capacity (replies must never be dropped).
    pub async fn send_to_peer(
        &self,
        session_id: u32,
        frame: Bytes,
    ) -> Result<(), NveWireTransportError> {
        let tx = self.peer_sender(session_id)?;
        let len = frame.len() as u64;
        tx.send(frame).await.map_err(|_| peer_gone())?;
        self.record_sent(len);
        Ok(())
    }

    /// Tokio runtime driving the wire server's peer tasks.
    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.runtime
    }

    /// Configured clamped per-frame payload limit (`1024..=MAX_WIRE_FRAME_BYTES`) enforced by
    /// this wire server.
    #[inline]
    pub fn max_frame_bytes(&self) -> usize {
        self.state.max_frame_bytes
    }

    fn peer_sender(&self, session_id: u32) -> Result<mpsc::Sender<Bytes>, NveWireTransportError> {
        self.state.peer_rpc_sender(session_id).ok_or_else(peer_gone)
    }

    fn record_sent(&self, len: u64) {
        self.state.frames_sent.fetch_add(1, Ordering::Relaxed);
        self.state.wire_bytes_tx.fetch_add(len, Ordering::Relaxed);
    }
}

fn peer_gone() -> NveWireTransportError {
    NveWireTransportError::Io("wire peer disconnected".to_owned())
}
