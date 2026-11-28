//! Internal encoding & subscriber notification helpers for [`crate::registry`].

use bytes::Bytes;
use nve_interop::crdt::{CrdtRecord, NveCrdtDelta, OpId, PeerId, VersionVector};
use nve_sync::{
    encode_single_presence_into, PresenceEntryHeader, PresenceEntryRef, PresenceOp, RoomId,
    SyncBody, SyncError, SyncFrame, PRESENCE_FLAG_LEAVING, PRESENCE_SINGLE_UPDATE_BUF_LEN,
    SYNC_FLAG_FULL_SNAPSHOT,
};
use tokio::sync::mpsc;

use crate::registry::{PresenceSubscription, RoomUiEvent};

pub(crate) struct UiSubscriber {
    pub(crate) sub_id: u64,
    pub(crate) presence_sub: PresenceSubscription,
    pub(crate) tx: mpsc::Sender<RoomUiEvent>,
}

pub(crate) fn encode_ui_delta_bytes(
    room_id: RoomId,
    room_epoch: u32,
    sender: PeerId,
    vv: VersionVector,
    records: Vec<CrdtRecord>,
) -> Result<Bytes, SyncError> {
    let delta = NveCrdtDelta::new(sender, vv, records);
    SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch, delta })
        .with_flags(SYNC_FLAG_FULL_SNAPSHOT)
        .encode_bytes()
}

pub(crate) fn encode_peer_left_bytes(room_id: RoomId, peer_id: PeerId, now_ms: u64) -> Option<Bytes> {
    let entry = PresenceEntryRef {
        header: PresenceEntryHeader {
            peer_id,
            seq: 0,
            cursor_x_bits: nve_codec::CANONICAL_F32_NAN_BITS,
            cursor_y_bits: nve_codec::CANONICAL_F32_NAN_BITS,
            flags: PRESENCE_FLAG_LEAVING,
            meta_len: 0,
        },
        meta: &[],
    };
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let written = encode_single_presence_into(
        room_id,
        PresenceOp::PeerLeft,
        now_ms as u32,
        entry,
        &mut stack,
    )
    .ok()?;
    Some(Bytes::copy_from_slice(&stack[..written]))
}

pub(crate) fn notify_ui_sync(
    subs: &mut Vec<UiSubscriber>,
    bytes: Bytes,
    exclude_sub_id: Option<u64>,
) {
    subs.retain(|sub| {
        if Some(sub.sub_id) == exclude_sub_id {
            return !sub.tx.is_closed();
        }
        match sub.tx.try_send(RoomUiEvent::SyncDelta(bytes.clone())) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => true,
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    });
}

pub(crate) fn notify_ui_presence(
    subs: &mut Vec<UiSubscriber>,
    bytes: Bytes,
    meta_changed: bool,
) {
    subs.retain(|sub| {
        let deliver = match sub.presence_sub {
            PresenceSubscription::None => false,
            PresenceSubscription::MetaOnly => meta_changed,
            PresenceSubscription::Full => true,
        };
        if !deliver {
            return !sub.tx.is_closed();
        }
        match sub.tx.try_send(RoomUiEvent::Presence(bytes.clone())) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => true,
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    });
}

#[inline]
pub(crate) fn record_op_id_local(rec: &CrdtRecord) -> OpId {
    match rec {
        CrdtRecord::LwwSet { op_id, .. }
        | CrdtRecord::GCounterSet { op_id, .. }
        | CrdtRecord::PnCounterSet { op_id, .. }
        | CrdtRecord::OrSetAddU64 { op_id, .. }
        | CrdtRecord::OrSetAddString { op_id, .. } => *op_id,
        CrdtRecord::RgaInsert { id, .. } => *id,
        CrdtRecord::RgaDelete { remove_op, .. } | CrdtRecord::OrSetRemove { remove_op, .. } => {
            *remove_op
        }
    }
}
