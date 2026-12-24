//! Peer-identity binding and HLC future clock-drift validation for incoming CRDT records.

use nativeview_crdt::{CrdtRecord, PeerId};

use crate::doc::record_timestamp;
use crate::error::SyncError;
use crate::wire::SyncRejectReason;

/// Checks that a record claims no other author than its session. A frame with one such record is
/// hostile as a whole.
pub(crate) fn validate_author(
    session_peer: PeerId,
    rec: &CrdtRecord,
) -> Result<(), (SyncRejectReason, SyncError)> {
    let stated = match rec {
        CrdtRecord::GCounterSet { peer, .. } | CrdtRecord::PnCounterSet { peer, .. } => Some(*peer),
        // Only the room decides what is passed on.
        CrdtRecord::Skipped { .. } => {
            return Err((
                SyncRejectReason::InvalidSchema,
                SyncError::InvalidValue("a client cannot skip operations"),
            ));
        }
        _ => record_timestamp(rec).map(|timestamp| timestamp.peer_id),
    };
    for peer in [Some(rec.op_ids().id.peer), stated].into_iter().flatten() {
        if peer != session_peer {
            return Err((
                SyncRejectReason::Unauthorized,
                SyncError::PeerSpoofing {
                    session_peer,
                    record_peer: peer,
                },
            ));
        }
    }
    Ok(())
}

/// Returns `true` when a record's clock is too far ahead. An honest author can have a wrong clock,
/// so this refuses the record and not what else was sent with it.
pub(crate) fn is_clock_ahead(rec: &CrdtRecord, now_ms: u64, max_drift_ms: u64) -> bool {
    record_timestamp(rec)
        .is_some_and(|timestamp| timestamp.physical_ms.0 > now_ms.saturating_add(max_drift_ms))
}
