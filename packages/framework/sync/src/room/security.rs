//! Peer-identity binding and HLC future clock-drift validation for incoming CRDT records.

use nve_interop::crdt::{CrdtRecord, OpId, PeerId};

use crate::error::SyncError;
use crate::wire::SyncRejectReason;

#[inline]
pub(crate) fn record_op_id(rec: &CrdtRecord) -> OpId {
    match rec {
        CrdtRecord::LwwSet { op_id, .. }
        | CrdtRecord::GCounterSet { op_id, .. }
        | CrdtRecord::PnCounterSet { op_id, .. }
        | CrdtRecord::OrSetAddU64 { op_id, .. }
        | CrdtRecord::OrSetAddString { op_id, .. } => *op_id,
        CrdtRecord::OrSetRemove { remove_op, .. } | CrdtRecord::RgaDelete { remove_op, .. } => {
            *remove_op
        }
        CrdtRecord::RgaInsert { id, .. } => *id,
    }
}

pub(crate) fn validate_record_security(
    session_peer: PeerId,
    rec: &CrdtRecord,
    now_ms: u64,
    max_clock_drift_ms: u64,
) -> Result<(), (SyncRejectReason, SyncError)> {
    match rec {
        CrdtRecord::LwwSet {
            op_id, timestamp, ..
        } => {
            if op_id.peer != session_peer {
                return Err((
                    SyncRejectReason::Unauthorized,
                    SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: op_id.peer,
                    },
                ));
            }
            let ts_peer = PeerId::new(timestamp.peer_id);
            if ts_peer != session_peer {
                return Err((
                    SyncRejectReason::Unauthorized,
                    SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: ts_peer,
                    },
                ));
            }
            let max_allowed = now_ms.saturating_add(max_clock_drift_ms);
            if timestamp.physical_ms > max_allowed {
                return Err((
                    SyncRejectReason::ClockDriftExceeded,
                    SyncError::ClockDriftExceeded {
                        record_ms: timestamp.physical_ms,
                        server_ms: now_ms,
                        max_drift_ms: max_clock_drift_ms,
                    },
                ));
            }
            Ok(())
        }
        CrdtRecord::GCounterSet { peer, op_id, .. }
        | CrdtRecord::PnCounterSet { peer, op_id, .. } => {
            if *peer != session_peer {
                return Err((
                    SyncRejectReason::Unauthorized,
                    SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: *peer,
                    },
                ));
            }
            if op_id.peer != session_peer {
                return Err((
                    SyncRejectReason::Unauthorized,
                    SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: op_id.peer,
                    },
                ));
            }
            Ok(())
        }
        CrdtRecord::OrSetAddU64 { op_id, .. } | CrdtRecord::OrSetAddString { op_id, .. } => {
            if op_id.peer != session_peer {
                return Err((
                    SyncRejectReason::Unauthorized,
                    SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: op_id.peer,
                    },
                ));
            }
            Ok(())
        }
        CrdtRecord::OrSetRemove { remove_op, .. } | CrdtRecord::RgaDelete { remove_op, .. } => {
            if remove_op.peer != session_peer {
                return Err((
                    SyncRejectReason::Unauthorized,
                    SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: remove_op.peer,
                    },
                ));
            }
            Ok(())
        }
        CrdtRecord::RgaInsert { id, .. } => {
            if id.peer != session_peer {
                return Err((
                    SyncRejectReason::Unauthorized,
                    SyncError::PeerSpoofing {
                        session_peer,
                        record_peer: id.peer,
                    },
                ));
            }
            Ok(())
        }
    }
}
