//! Error types for `nativeview-sync-server`.

use core::fmt;

use nativeview_backend_web::StreamingError;
use nativeview_sync::{RoomId, SyncError};
use nativeview_wire::NvWireTransportError;
use nativeview_wire_core::NvWireError;

/// Unified error type returned by `nativeview-sync-server` registry, transport, and projection APIs.
#[derive(Debug)]
pub enum SyncServerError {
    Sync(SyncError),
    WireCore(NvWireError),
    Wire(NvWireTransportError),
    Streaming(StreamingError),
    RoomNotFound(RoomId),
    LaneAlreadyTaken(&'static str),
    PoolInit(String),
    PoolOverloaded,
    PoolClosed,
    Render(String),
    Http(String),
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

impl fmt::Display for SyncServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sync(e) => write!(f, "sync protocol error: {e}"),
            Self::WireCore(e) => write!(f, "wire framing error: {e}"),
            Self::Wire(e) => write!(f, "wire transport error: {e}"),
            Self::Streaming(e) => write!(f, "HTML DSD streaming error: {e}"),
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
