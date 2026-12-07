//! Error types for `nativeview-sync-server`.

use core::fmt;

use nativeview_backend_web::StreamingError;
use nativeview_sync::{RoomId, SyncError};
use nativeview_wire::NvWireTransportError;
use nativeview_wire_core::NvWireError;

use crate::broker::RoomBrokerCodecError;

/// Unified error type returned by `nativeview-sync-server` registry, transport, and projection APIs.
#[derive(Debug)]
pub enum SyncServerError {
    /// CRDT or presence protocol error from `nativeview-sync`.
    Sync(SyncError),
    /// Wire frame codec error from `nativeview-wire-core`.
    WireCore(NvWireError),
    /// Network transport error from `nativeview-wire`.
    Wire(NvWireTransportError),
    /// Declarative Shadow DOM streaming error from `nativeview-backend-web`.
    Streaming(StreamingError),
    /// Binary `NVSB` v1 room broker framing codec error.
    BrokerCodec(RoomBrokerCodecError),
    /// Horizontal multi-node room broker transport or relay error.
    Broker(String),
    /// Target [`RoomId`] is not registered in [`crate::RoomRegistry`].
    RoomNotFound(RoomId),
    /// Single-consumer wire event lane was already claimed by another driver.
    LaneAlreadyTaken(&'static str),
    /// Failed to initialize a [`crate::UiHostPool`] worker thread or runtime.
    PoolInit(String),
    /// All [`crate::UiHostPool`] worker slots or live-session entries are full.
    PoolOverloaded,
    /// [`crate::UiHostPool`] workers have shut down.
    PoolClosed,
    /// Server-side UI rendering or initial projection failed.
    Render(String),
    /// HTTP response construction failed.
    Http(String),
    /// Caller supplied an invalid configuration value.
    InvalidConfig(&'static str),
}

impl From<SyncError> for SyncServerError {
    #[inline]
    fn from(err: SyncError) -> Self {
        Self::Sync(err)
    }
}

impl From<NvWireError> for SyncServerError {
    #[inline]
    fn from(err: NvWireError) -> Self {
        Self::WireCore(err)
    }
}

impl From<NvWireTransportError> for SyncServerError {
    #[inline]
    fn from(err: NvWireTransportError) -> Self {
        Self::Wire(err)
    }
}

impl From<StreamingError> for SyncServerError {
    #[inline]
    fn from(err: StreamingError) -> Self {
        Self::Streaming(err)
    }
}

impl From<RoomBrokerCodecError> for SyncServerError {
    #[inline]
    fn from(err: RoomBrokerCodecError) -> Self {
        Self::BrokerCodec(err)
    }
}

impl fmt::Display for SyncServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sync(e) => write!(f, "sync protocol error: {e}"),
            Self::WireCore(e) => write!(f, "wire framing error: {e}"),
            Self::Wire(e) => write!(f, "wire transport error: {e}"),
            Self::Streaming(e) => write!(f, "HTML DSD streaming error: {e}"),
            Self::BrokerCodec(e) => write!(f, "room broker codec error: {e}"),
            Self::Broker(msg) => write!(f, "room broker error: {msg}"),
            Self::RoomNotFound(id) => write!(f, "room not found: {id:?}"),
            Self::LaneAlreadyTaken(lane) => write!(f, "wire event lane already taken: {lane}"),
            Self::PoolInit(msg) => write!(f, "UI host pool init failed: {msg}"),
            Self::PoolOverloaded => write!(f, "UI host pool overloaded"),
            Self::PoolClosed => write!(f, "UI host pool closed"),
            Self::Render(msg) => write!(f, "UI host render failed: {msg}"),
            Self::Http(msg) => write!(f, "HTTP error: {msg}"),
            Self::InvalidConfig(msg) => write!(f, "invalid sync-server configuration: {msg}"),
        }
    }
}

impl std::error::Error for SyncServerError {}
