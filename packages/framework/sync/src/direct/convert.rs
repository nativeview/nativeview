//! Values of the engine as the types of the generated SDKs, and back.

use nativeview_abi::NvModStatus;
use nativeview_crdt::{CrdtValue, OpId};

use crate::client::RoomStatus as CoreRoomStatus;
use crate::error::SyncError;
use crate::spec::{RefusalReason, RoomStatus, SyncOpId, SyncValue};
use crate::wire::SyncRejectReason;

#[inline]
pub(super) fn map_status(st: CoreRoomStatus) -> RoomStatus {
    match st {
        CoreRoomStatus::Offline => RoomStatus::Offline,
        CoreRoomStatus::Connecting => RoomStatus::Connecting,
        CoreRoomStatus::Syncing => RoomStatus::Syncing,
        CoreRoomStatus::Connected => RoomStatus::Connected,
        CoreRoomStatus::Refused => RoomStatus::Refused,
    }
}

pub(super) fn map_reason(reason: SyncRejectReason) -> RefusalReason {
    match reason {
        SyncRejectReason::Unauthorized => RefusalReason::NoAccess,
        SyncRejectReason::AccessRevoked => RefusalReason::AccessRevoked,
        SyncRejectReason::PeerIdTaken => RefusalReason::PeerIdTaken,
        SyncRejectReason::RoomFull => RefusalReason::RoomFull,
        SyncRejectReason::RoomNotFound => RefusalReason::RoomNotFound,
        SyncRejectReason::UnsupportedVersion => RefusalReason::UnsupportedVersion,
        // The client joins again by itself.
        SyncRejectReason::NotJoined | SyncRejectReason::PeerIdBusy => RefusalReason::Busy,
        SyncRejectReason::InvalidSchema
        | SyncRejectReason::RateLimited
        | SyncRejectReason::ConflictRejected
        | SyncRejectReason::ClockDriftExceeded => RefusalReason::Other,
    }
}

#[inline]
pub(super) fn map_op_id(op: OpId) -> SyncOpId {
    SyncOpId {
        peer_id: op.peer.0,
        seq: op.seq,
    }
}

#[inline]
pub(super) fn to_crdt_value(v: SyncValue) -> CrdtValue {
    match v {
        SyncValue::Null => CrdtValue::Unit,
        SyncValue::Bool(b) => CrdtValue::Bool(b),
        SyncValue::Uint32(n) => CrdtValue::U32(n),
        SyncValue::Uint64(n) => CrdtValue::U64(n),
        SyncValue::Int64(n) => CrdtValue::I64(n),
        SyncValue::Text(s) => CrdtValue::Utf8(s),
        SyncValue::Bytes(b) => CrdtValue::Bytes(b),
    }
}

#[inline]
pub(super) fn from_crdt_value(v: &CrdtValue) -> SyncValue {
    match v {
        CrdtValue::Unit => SyncValue::Null,
        CrdtValue::Bool(b) => SyncValue::Bool(*b),
        CrdtValue::U32(n) => SyncValue::Uint32(*n),
        CrdtValue::U64(n) => SyncValue::Uint64(*n),
        CrdtValue::I64(n) => SyncValue::Int64(*n),
        CrdtValue::Utf8(s) => SyncValue::Text(s.clone()),
        CrdtValue::Bytes(b) => SyncValue::Bytes(b.clone()),
    }
}

#[inline]
pub(super) fn map_sync_error(err: SyncError) -> NvModStatus {
    match err {
        SyncError::Unauthorized(_) | SyncError::PeerRetired(_) => NvModStatus::PermissionDenied,
        SyncError::Codec(_) | SyncError::CrdtWire(_) | SyncError::Wire(_) => NvModStatus::Codec,
        SyncError::PayloadTooLarge { .. }
        | SyncError::SnapshotTooLarge { .. }
        | SyncError::FrameWorkBudgetExceeded { .. }
        | SyncError::SlotLimitExceeded { .. }
        | SyncError::OutOfOrderGapLimitExceeded { .. }
        | SyncError::InvalidValue(_)
        | SyncError::SlotKindMismatch { .. }
        | SyncError::RoomMismatch { .. }
        | SyncError::EpochMismatch { .. }
        | SyncError::PeerSpoofing { .. }
        | SyncError::UnsupportedVersion(_)
        | SyncError::InvalidOp(_)
        | SyncError::InvalidRole(_)
        | SyncError::InvalidAuthorityMode(_)
        | SyncError::InvalidRejectReason(_)
        | SyncError::NonZeroReserved(_)
        | SyncError::UnknownFlags(_)
        | SyncError::InvalidEntryCount { .. }
        | SyncError::Text(_)
        | SyncError::CborDecode(_)
        | SyncError::CborEncode(_) => NvModStatus::InvalidArg,
        _ => NvModStatus::InternalError,
    }
}
