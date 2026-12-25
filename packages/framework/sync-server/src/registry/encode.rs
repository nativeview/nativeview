//! Internal encoding, presence snapshot seeding, scratch buffers, and overflow-safe subscriber
//! notification helpers for [`crate::registry`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, PeerId, VersionVector};
use nativeview_sync::{
    MAX_PRESENCE_FRAME_BYTES, PRESENCE_FLAG_LEAVING, PRESENCE_SINGLE_UPDATE_BUF_LEN, PeerPrincipal,
    PeerRole, PresenceEntryHeader, PresenceEntryRef, PresenceFrameView, PresenceOp, PresenceTable,
    PresenceTickScratch, RoomId, SessionId, SyncBody, SyncError, SyncFrame,
    encode_single_presence_into,
};
use nativeview_wire_core::{NV_WIRE_HEADER_SIZE, NV_WIRE_TRAILER_SIZE};
use tokio::sync::{mpsc, watch};

/// Current wall-clock time in milliseconds since UNIX epoch (monotonic-safe fallback `1`).
#[inline]
pub fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
}

/// Controls which presence updates wake a server-side `UiHostSession`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceSubscription {
    /// Only `SyncDoc` CRDT mutations wake this session.
    None,
    /// Only `SyncDoc` mutations + coarse membership/metadata changes (`BatchSnapshot`, `PeerLeft`,
    /// meta edits) wake this session — **NEVER** 20–30 Hz cursor-only ticks (0-JS guard!).
    MetaOnly,
    /// `SyncDoc` mutations + full presence including 20–30 Hz cursor ticks.
    Full,
}

/// Notification pushed from [`crate::registry::RoomRegistry`] into a subscribed `UiHostSession`.
#[derive(Debug, Clone)]
pub enum RoomUiEvent {
    /// Pre-encoded incremental `SyncFrame` (`SyncDelta`) bytes shared via `Bytes`.
    SyncDelta(Bytes),
    /// Pre-encoded `PresenceFrame` bytes filtered by [`PresenceSubscription`].
    Presence(Bytes),
}

/// Reusable scratch buffers for zero-allocation steady-state 20–30 Hz presence ticks across rooms.
#[derive(Debug, Default)]
pub struct SyncPresenceTickScratch {
    /// Per-room presence encoding and TTL sweep scratch buffers.
    pub presence: PresenceTickScratch,
    /// Reusable `NvWireFrame` datagram encoding buffer.
    pub wire_frame_buf: Vec<u8>,
    /// Reusable snapshot of joined peer [`SessionId`]s for the room being flushed.
    pub sessions: Vec<SessionId>,
}

impl SyncPresenceTickScratch {
    /// Pre-allocates worst-case presence, session, and wire framing capacity for `max_peers` so
    /// steady-state ticks perform **0 heap allocations**.
    pub fn with_capacity(max_peers: usize) -> Self {
        Self {
            presence: PresenceTickScratch::with_capacity(max_peers),
            wire_frame_buf: Vec::with_capacity(
                NV_WIRE_HEADER_SIZE + MAX_PRESENCE_FRAME_BYTES + NV_WIRE_TRAILER_SIZE,
            ),
            sessions: Vec::with_capacity(max_peers),
        }
    }
}

pub(crate) struct UiSubscriber {
    pub(crate) sub_id: u64,
    pub(crate) presence_sub: PresenceSubscription,
    /// For whom this session works, and what it may do.
    pub(crate) principal: PeerPrincipal,
    /// Role of the session, `None` once it lost access.
    pub(crate) access: watch::Sender<Option<PeerRole>>,
    pub(crate) tx: mpsc::Sender<RoomUiEvent>,
    pub(crate) needs_sync_resync: Arc<AtomicBool>,
    pub(crate) needs_presence_resync: Arc<AtomicBool>,
}

/// Encodes all active presence entries of `src` into standalone `PresenceFrame` `Bytes` buffers.
pub(crate) fn encode_presence_snapshot_bytes(
    room_id: RoomId,
    src: &PresenceTable,
    now_ms: u64,
) -> Result<Vec<Bytes>, SyncError> {
    encode_presence_snapshot_bytes_filtered(room_id, src, now_ms, false)
}

/// Encodes only locally-connected active presence entries (`session_id.is_some()`) into standalone
/// `PresenceOp::BatchSnapshot` `Bytes` buffers for multi-node broker resync.
pub(crate) fn encode_local_presence_snapshot_bytes(
    room_id: RoomId,
    src: &PresenceTable,
    now_ms: u64,
) -> Result<Vec<Bytes>, SyncError> {
    encode_presence_snapshot_bytes_filtered(room_id, src, now_ms, true)
}

fn encode_presence_snapshot_bytes_filtered(
    room_id: RoomId,
    src: &PresenceTable,
    now_ms: u64,
    local_only: bool,
) -> Result<Vec<Bytes>, SyncError> {
    let mut out = Vec::new();
    if src.active_count() > 0 {
        let mut snap = PresenceTickScratch::with_capacity(src.active_count());
        let count = if local_only {
            src.encode_local_snapshot_frames_into(room_id, now_ms as u32, &mut snap)?
        } else {
            src.encode_snapshot_frames_into(room_id, now_ms as u32, &mut snap)?
        };
        for i in 0..count {
            if let Some(slice) = snap.frame_slice(i) {
                out.push(Bytes::copy_from_slice(slice));
            }
        }
    }
    Ok(out)
}

/// Encodes an incremental `SyncDelta` for local UI subscribers WITHOUT `SYNC_FLAG_FULL_SNAPSHOT`
/// so partial deltas never advance causal CRDT frontiers falsely.
pub(crate) fn encode_ui_delta_bytes(
    room_id: RoomId,
    room_epoch: u32,
    sender: PeerId,
    vv: VersionVector,
    records: Vec<CrdtRecord>,
) -> Result<Bytes, SyncError> {
    let delta = NvCrdtDelta::new(sender, vv, records);
    SyncFrame::new(room_id, SyncBody::SyncDelta { room_epoch, delta }).encode_bytes()
}

pub(crate) fn encode_peer_left_into_stack(
    room_id: RoomId,
    peer_id: PeerId,
    now_ms: u64,
    stack: &mut [u8; PRESENCE_SINGLE_UPDATE_BUF_LEN],
) -> Option<usize> {
    let entry = PresenceEntryRef {
        header: PresenceEntryHeader {
            peer_id,
            seq: 0,
            cursor_x_bits: nativeview_codec::CANONICAL_F32_NAN_BITS,
            cursor_y_bits: nativeview_codec::CANONICAL_F32_NAN_BITS,
            flags: PRESENCE_FLAG_LEAVING,
            meta_len: 0,
        },
        meta: &[],
    };
    encode_single_presence_into(room_id, PresenceOp::PeerLeft, now_ms as u32, entry, stack).ok()
}

pub(crate) fn encode_peer_left_bytes(
    room_id: RoomId,
    peer_id: PeerId,
    now_ms: u64,
) -> Option<Bytes> {
    let mut stack = [0u8; PRESENCE_SINGLE_UPDATE_BUF_LEN];
    let written = encode_peer_left_into_stack(room_id, peer_id, now_ms, &mut stack)?;
    Some(Bytes::copy_from_slice(&stack[..written]))
}

pub(crate) fn snapshot_presence_into_table(
    room_id: RoomId,
    src: &PresenceTable,
    dst: &mut PresenceTable,
    now_ms: u64,
    clear_dst_first: bool,
) -> Result<(), SyncError> {
    if clear_dst_first {
        dst.clear();
    }
    if src.active_count() > 0 {
        let mut snap_scratch = PresenceTickScratch::with_capacity(src.active_count());
        let count = src.encode_snapshot_frames_into(room_id, now_ms as u32, &mut snap_scratch)?;
        for i in 0..count {
            if let Some(slice) = snap_scratch.frame_slice(i)
                && let Ok(view) = PresenceFrameView::decode(slice)
            {
                for pe in view.entries() {
                    let _ = dst.ingest_snapshot_entry(pe, now_ms);
                }
            }
        }
    }
    Ok(())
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
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                // Mark the subscriber for causal `delta_since` resync once it drains its queue.
                sub.needs_sync_resync.store(true, Ordering::Release);
                true
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    });
}

pub(crate) fn notify_ui_presence(subs: &mut Vec<UiSubscriber>, bytes: Bytes, meta_changed: bool) {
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
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                sub.needs_presence_resync.store(true, Ordering::Release);
                true
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    });
}

/// Checks whether any local UI subscriber cares about `(meta_dirty, cursor_dirty)` and copies
/// `payload` into one shared `Bytes` buffer only when at least one subscriber will receive it.
pub(crate) fn notify_ui_presence_if_interested(
    subs: &mut Vec<UiSubscriber>,
    payload: &[u8],
    meta_dirty: bool,
    cursor_dirty: bool,
) {
    if subs.is_empty() || !(meta_dirty || cursor_dirty) {
        return;
    }
    let want_any = subs.iter().any(|s| match s.presence_sub {
        PresenceSubscription::None => false,
        PresenceSubscription::MetaOnly => meta_dirty,
        PresenceSubscription::Full => true,
    });
    if want_any {
        notify_ui_presence(subs, Bytes::copy_from_slice(payload), meta_dirty);
    }
}
