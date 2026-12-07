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
    /// Low-level binary codec error from `nativeview-codec`.
    Codec(CodecError),
    /// CRDT delta wire decoding/validation error from `nativeview-interop`.
    CrdtWire(CrdtWireError),
    /// Outer `NvWireFrame` framing error from `nativeview-wire-core`.
    Wire(NvWireError),
    /// Failed to encode a structured [`crate::SyncValue`] as RFC 8949 CBOR.
    CborEncode(String),
    /// Failed to validate or decode an RFC 8949 CBOR value payload.
    CborDecode(String),
    /// Wire frame declared an unsupported protocol version byte.
    UnsupportedVersion(u8),
    /// Wire frame contained an unrecognized operation discriminator byte.
    InvalidOp(u8),
    /// `JoinRoom` declared an unrecognized [`crate::PeerRole`] byte.
    InvalidRole(u8),
    /// `JoinAck` declared an unrecognized [`crate::AuthorityMode`] byte.
    InvalidAuthorityMode(u8),
    /// `SyncReject` declared an unrecognized [`crate::SyncRejectReason`] byte.
    InvalidRejectReason(u8),
    /// A reserved zero header/body field contained a non-zero value.
    NonZeroReserved(u16),
    /// Frame header set one or more undefined flag bits.
    UnknownFlags(u16),
    /// Payload or collection exceeded a hard security/MTU byte cap.
    PayloadTooLarge {
        /// Human-readable label identifying the bounded field.
        kind: &'static str,
        /// Observed byte or element length.
        len: usize,
        /// Maximum permitted length.
        max: usize,
    },
    /// Presence frame entry count fell outside `[min..=max]`.
    InvalidEntryCount {
        /// Observed entry count.
        count: usize,
        /// Minimum permitted entry count.
        min: usize,
        /// Maximum permitted entry count.
        max: usize,
    },
    /// Operation targeted an existing slot with an incompatible CRDT family.
    SlotKindMismatch {
        /// Target state slot key.
        key: StateKey,
        /// CRDT kind requested by the operation.
        expected: SyncSlotKind,
        /// Existing CRDT kind stored in the slot.
        actual: SyncSlotKind,
    },
    /// Document reached its configured `max_slots` capacity.
    SlotLimitExceeded {
        /// Configured maximum number of slots.
        max_slots: usize,
    },
    /// Peer exceeded its bounded out-of-order sequence gap tracker capacity.
    OutOfOrderGapLimitExceeded {
        /// Peer that produced too many unbridged sequence gaps.
        peer: PeerId,
        /// Configured maximum gaps per peer.
        max_gaps: usize,
    },
    /// Incoming frame's room epoch did not match the active room epoch.
    EpochMismatch {
        /// Expected room epoch.
        expected: u32,
        /// Epoch carried in the incoming frame.
        actual: u32,
    },
    /// Room or presence table reached its configured peer capacity.
    RoomFull {
        /// Configured maximum number of peers.
        max_peers: usize,
    },
    /// Frame referenced a [`SessionId`] not currently joined to the room.
    SessionNotFound(SessionId),
    /// Frame targeted a different [`RoomId`] than the receiving room/client.
    RoomMismatch {
        /// Expected room identifier.
        expected: RoomId,
        /// Room identifier carried in the incoming frame.
        actual: RoomId,
    },
    /// Operation was denied by [`crate::RoomPolicy`].
    Unauthorized(SyncRejectReason),
    /// Record or presence entry claimed a [`PeerId`] different from the session's bound peer.
    PeerSpoofing {
        /// Authenticated peer ID bound to the session.
        session_peer: PeerId,
        /// Spoofed peer ID claimed inside the frame or record.
        record_peer: PeerId,
    },
    /// Record HLC physical timestamp exceeded the server's clock-drift tolerance.
    ClockDriftExceeded {
        /// Physical timestamp (ms) claimed by the record.
        record_ms: u64,
        /// Server wall-clock timestamp (ms) at ingestion.
        server_ms: u64,
        /// Configured maximum future drift in milliseconds.
        max_drift_ms: u64,
    },
    /// Value failed semantic or type validation.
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
