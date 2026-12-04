//! Typed error model for `nativeview-sync` codecs, CRDT slot operations, presence ingestion,
//! and room policy / security enforcement.

use core::fmt;

use nativeview_codec::CodecError;
use nativeview_interop::crdt::{CrdtWireError, PeerId};
use nativeview_wire_core::NvWireError;

use crate::doc::SyncSlotKind;
use crate::handles::{RoomId, SessionId, StateKey};
use crate::wire::SyncRejectReason;

/// Unified error type returned by `nativeview-sync` codecs, [`crate::SyncDoc`],
/// [`crate::PresenceTable`], [`crate::Room`], and [`crate::SyncClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    Codec(CodecError),
    CrdtWire(CrdtWireError),
    Wire(NvWireError),
    CborEncode(String),
    CborDecode(String),
    UnsupportedVersion(u8),
    InvalidOp(u8),
    InvalidRole(u8),
    InvalidAuthorityMode(u8),
    InvalidRejectReason(u8),
    NonZeroReserved(u16),
    UnknownFlags(u16),
    PayloadTooLarge {
        kind: &'static str,
        len: usize,
        max: usize,
    },
    InvalidEntryCount {
        count: usize,
        min: usize,
        max: usize,
    },
    SlotKindMismatch {
        key: StateKey,
        expected: SyncSlotKind,
        actual: SyncSlotKind,
    },
    SlotLimitExceeded {
        max_slots: usize,
    },
    OutOfOrderGapLimitExceeded {
        peer: PeerId,
        max_gaps: usize,
    },
    EpochMismatch {
        expected: u32,
        actual: u32,
    },
    RoomFull {
        max_peers: usize,
    },
    SessionNotFound(SessionId),
    RoomMismatch {
        expected: RoomId,
        actual: RoomId,
    },
    Unauthorized(SyncRejectReason),
    PeerSpoofing {
        session_peer: PeerId,
        record_peer: PeerId,
    },
    ClockDriftExceeded {
        record_ms: u64,
        server_ms: u64,
        max_drift_ms: u64,
    },
    InvalidValue(&'static str),
}

impl From<CodecError> for SyncError {
    #[inline]
    fn from(err: CodecError) -> Self {
        Self::Codec(err)
    }
}

impl From<CrdtWireError> for SyncError {
    #[inline]
    fn from(err: CrdtWireError) -> Self {
        Self::CrdtWire(err)
    }
}

impl From<NvWireError> for SyncError {
    #[inline]
    fn from(err: NvWireError) -> Self {
        Self::Wire(err)
    }
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(e) => write!(f, "sync codec error: {e}"),
            Self::CrdtWire(e) => write!(f, "sync CRDT wire error: {e}"),
            Self::Wire(e) => write!(f, "sync wire framing error: {e}"),
            Self::CborEncode(msg) => write!(f, "sync CBOR encode error: {msg}"),
            Self::CborDecode(msg) => write!(f, "sync CBOR decode error: {msg}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported sync wire version: {v}"),
            Self::InvalidOp(v) => write!(f, "unknown sync opcode: {v}"),
            Self::InvalidRole(v) => write!(f, "unknown peer role: {v}"),
            Self::InvalidAuthorityMode(v) => write!(f, "unknown authority mode: {v}"),
            Self::InvalidRejectReason(v) => write!(f, "unknown reject reason: {v}"),
            Self::NonZeroReserved(v) => write!(f, "non-zero reserved field: {v:#x}"),
            Self::UnknownFlags(v) => write!(f, "unknown sync frame flags: {v:#06x}"),
            Self::PayloadTooLarge { kind, len, max } => {
                write!(f, "sync {kind} payload {len}B exceeds max {max}B")
            }
            Self::InvalidEntryCount { count, min, max } => {
                write!(f, "sync entry count {count} out of bounds [{min}..={max}]")
            }
            Self::SlotKindMismatch {
                key,
                expected,
                actual,
            } => write!(
                f,
                "sync slot {key} has kind {actual:?}, expected {expected:?}"
            ),
            Self::SlotLimitExceeded { max_slots } => {
                write!(f, "sync document slot limit reached ({max_slots})")
            }
            Self::OutOfOrderGapLimitExceeded { peer, max_gaps } => {
                write!(f, "peer {peer} exceeded out-of-order gap limit ({max_gaps})")
            }
            Self::EpochMismatch { expected, actual } => {
                write!(f, "room epoch mismatch: expected {expected}, got {actual}")
            }
            Self::RoomFull { max_peers } => {
                write!(f, "room peer capacity reached ({max_peers})")
            }
            Self::SessionNotFound(sid) => write!(f, "unknown room session {sid}"),
            Self::RoomMismatch { expected, actual } => {
                write!(f, "room mismatch: expected {expected}, got {actual}")
            }
            Self::Unauthorized(reason) => write!(f, "sync operation rejected: {reason:?}"),
            Self::PeerSpoofing {
                session_peer,
                record_peer,
            } => write!(
                f,
                "peer identity mismatch: session owns {session_peer}, record claimed {record_peer}"
            ),
            Self::ClockDriftExceeded {
                record_ms,
                server_ms,
                max_drift_ms,
            } => write!(
                f,
                "HLC physical timestamp {record_ms}ms exceeds server clock {server_ms}ms + {max_drift_ms}ms drift bound"
            ),
            Self::InvalidValue(msg) => write!(f, "invalid sync value: {msg}"),
        }
    }
}

impl std::error::Error for SyncError {}
