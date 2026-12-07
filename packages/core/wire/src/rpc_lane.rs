//! Lossless client-side `Rpc | Push` lane exposed by [`crate::NvWireClient::take_rpc_lane`] and
//! [`crate::ReconnectingWireClient::take_rpc_lane`].
//!
//! Inbound `Rpc | Push` channel frames are demuxed away from the lossy 256-slot UI queue into a
//! bounded `tokio::sync::mpsc` lane whose producers await capacity (never drop). Outbound frames
//! carry the connection epoch they were encoded for so a reconnecting client never replays stale
//! calls onto a newer session.

use bytes::Bytes;
use nativeview_wire_core::NvWireFrame;
use tokio::sync::mpsc;

use crate::NvWireTransportError;

/// Bounded capacity of the inbound [`RpcLaneEvent`] lane (producers await capacity).
pub const RPC_LANE_EVENTS_CAP: usize = 1024;
/// Bounded capacity of the outbound `Rpc | Push` frame lane.
pub const RPC_OUTBOUND_CAP: usize = 512;

/// Ordered connection lifecycle + `Rpc | Push` frame event.
#[derive(Debug, Clone)]
pub enum RpcLaneEvent {
    /// A connection epoch started (`1, 2, ...`; standalone clients only ever report `1`).
    /// May repeat for the same epoch; consumers treat it idempotently.
    Connected {
        /// Monotonic client-local connection epoch.
        epoch: u64,
    },
    /// One `NvWireChannel::Rpc | Push` frame received on the current epoch.
    Frame(NvWireFrame),
    /// The connection epoch ended; every in-flight call on it must fail fast.
    Disconnected {
        /// Monotonic connection epoch that ended.
        epoch: u64,
    },
}

/// Outbound frame tagged with the connection epoch it was encoded for.
#[derive(Debug, Clone)]
pub(crate) struct RpcOutbound {
    pub(crate) epoch: u64,
    pub(crate) frame: Bytes,
}

#[derive(Debug, Clone)]
enum SenderKind {
    /// Single-connection client: frames go straight to the connection writer.
    Direct(mpsc::Sender<Bytes>),
    /// Reconnecting client: the worker drops frames whose epoch is no longer active.
    Session(mpsc::Sender<RpcOutbound>),
}

/// Cloneable sender for encoded `Rpc | Push` frames (see [`RpcLane`]).
#[derive(Debug, Clone)]
pub struct RpcLaneSender(SenderKind);

impl RpcLaneSender {
    pub(crate) fn direct(tx: mpsc::Sender<Bytes>) -> Self {
        Self(SenderKind::Direct(tx))
    }

    pub(crate) fn session(tx: mpsc::Sender<RpcOutbound>) -> Self {
        Self(SenderKind::Session(tx))
    }

    /// Lossless send awaiting lane capacity.
    pub async fn send(&self, epoch: u64, frame: Bytes) -> Result<(), NvWireTransportError> {
        let res = match &self.0 {
            SenderKind::Direct(tx) => tx.send(frame).await.is_ok(),
            SenderKind::Session(tx) => tx.send(RpcOutbound { epoch, frame }).await.is_ok(),
        };
        res.then_some(()).ok_or_else(lane_closed)
    }

    /// Non-blocking send reporting `Backpressure` when the lane is full.
    pub fn try_send(&self, epoch: u64, frame: Bytes) -> Result<(), NvWireTransportError> {
        match &self.0 {
            SenderKind::Direct(tx) => tx.try_send(frame).map_err(try_send_error),
            SenderKind::Session(tx) => tx
                .try_send(RpcOutbound { epoch, frame })
                .map_err(try_send_error),
        }
    }
}

fn lane_closed() -> NvWireTransportError {
    NvWireTransportError::Io("RPC lane closed".to_owned())
}

fn try_send_error<T>(err: mpsc::error::TrySendError<T>) -> NvWireTransportError {
    match err {
        mpsc::error::TrySendError::Full(_) => {
            NvWireTransportError::Backpressure("RPC outbound lane full".to_owned())
        }
        mpsc::error::TrySendError::Closed(_) => lane_closed(),
    }
}

/// The lossless `Rpc | Push` lane of one client: an outbound sender, the ordered inbound event
/// stream, the already-active connection epoch (`0` if not yet connected), and the Tokio runtime
/// driving the connection (spawn lane consumers onto it).
#[derive(Debug)]
pub struct RpcLane {
    /// Cloneable lossless outbound sender for `Rpc | Push` frames.
    pub sender: RpcLaneSender,
    /// Ordered inbound connection lifecycle and `Rpc | Push` frame receiver.
    pub events: mpsc::Receiver<RpcLaneEvent>,
    /// Connection epoch already active when the lane was taken (`0` if not yet connected).
    pub initial_epoch: u64,
    /// Tokio runtime handle driving the underlying transport connection.
    pub runtime: tokio::runtime::Handle,
}
