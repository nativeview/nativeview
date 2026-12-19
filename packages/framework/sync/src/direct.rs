//! Direct-FFI stateful Rust service implementing [`crate::spec::SyncHybrid`] over
//! [`crate::SyncClient`], [`crate::SyncDoc`], and [`crate::PresenceTable`].
//!
//! Locks are always dropped before pushing EXT-3 events (`push_sync_doc_changed`,
//! `push_sync_presence_changed`, `push_sync_outbound_ready`) so re-entrant event listeners can
//! safely read room state without deadlocking.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;
use nativeview_crdt::{CrdtValue, OpId, PeerId, VersionVector};

use crate::client::{RoomStatus as CoreRoomStatus, SyncClient};
use crate::error::SyncError;
use crate::handles::{RoomId, SeededKeyBuildHasher, StateKey, SyncSlotId};
use crate::spec::{
    push_sync_doc_changed, push_sync_outbound_ready, push_sync_presence_changed, PeerPresence,
    RoomDirtyEvent, RoomStatus, SyncHybrid, SyncListItem, SyncOpId, SyncRoomHandle, SyncValue,
};
use crate::wire::{
    SyncBody, SyncFrame, MAX_PRESENCE_FRAME_BYTES, SYNC_FLAG_FULL_SNAPSHOT,
};

/// Maximum sync frame payload bytes accepted when decoding inbound sync frames (`4 MiB`).
const MAX_INBOUND_SYNC_FRAME_BYTES: usize = 4 * 1024 * 1024;

struct RoomEntry {
    client: SyncClient,
    key_names: HashMap<StateKey, String, SeededKeyBuildHasher>,
    dirty_scratch: Vec<SyncSlotId>,
}

impl RoomEntry {
    fn new(room_name: &str, peer_id: u64) -> Self {
        let room_id = RoomId::of(room_name);
        Self {
            client: SyncClient::new(room_id, PeerId::new(peer_id)),
            key_names: HashMap::with_hasher(SeededKeyBuildHasher::new_random()),
            dirty_scratch: Vec::with_capacity(16),
        }
    }

    fn record_key_name(&mut self, key_str: &str) -> StateKey {
        let sk = StateKey::of(key_str);
        if !self.key_names.contains_key(&sk) {
            self.key_names.insert(sk, key_str.to_owned());
        }
        sk
    }

    fn snapshot_peers(&self) -> Vec<PeerPresence> {
        let mut out: Vec<PeerPresence> = self
            .client
            .presence()
            .iter_active()
            .map(|(slot, meta)| {
                let cursor = slot.cursor();
                PeerPresence {
                    peer_id: slot.peer_id.0,
                    meta: meta.to_vec(),
                    cursor_x: cursor.map(|(x, _)| x),
                    cursor_y: cursor.map(|(_, y)| y),
                    last_seen_ms: slot.last_seen_ms,
                }
            })
            .collect();
        out.sort_unstable_by_key(|p| p.peer_id);
        out
    }

    fn drain_dirty_key_names(&mut self) -> Vec<String> {
        self.dirty_scratch.clear();
        self.client.doc_mut().drain_dirty_slots(&mut self.dirty_scratch);
        let mut names = Vec::with_capacity(self.dirty_scratch.len());
        for &slot in &self.dirty_scratch {
            if let Some(meta) = self.client.doc().meta(slot) {
                let name = self
                    .key_names
                    .get(&meta.state_key)
                    .cloned()
                    .unwrap_or_else(|| meta.state_key.to_string());
                names.push(name);
            }
        }
        names
    }
}

struct SyncEngineInner {
    next_id: u64,
    rooms: HashMap<u64, RoomEntry>,
}

impl Default for SyncEngineInner {
    fn default() -> Self {
        Self {
            next_id: 1,
            rooms: HashMap::new(),
        }
    }
}

/// Thread-safe, zero-polling Direct-FFI sync engine managing live CRDT rooms and push events.
#[derive(Clone, Default)]
pub struct DirectSyncEngine {
    inner: Arc<Mutex<SyncEngineInner>>,
}

impl DirectSyncEngine {
    /// Creates a new empty [`DirectSyncEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, SyncEngineInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[inline]
fn map_status(st: CoreRoomStatus) -> RoomStatus {
    match st {
        CoreRoomStatus::Offline => RoomStatus::Offline,
        CoreRoomStatus::Connecting => RoomStatus::Connecting,
        CoreRoomStatus::Syncing => RoomStatus::Syncing,
        CoreRoomStatus::Connected => RoomStatus::Connected,
    }
}

#[inline]
fn map_op_id(op: OpId) -> SyncOpId {
    SyncOpId {
        peer_id: op.peer.0,
        seq: op.seq,
    }
}

#[inline]
fn to_crdt_value(v: SyncValue) -> CrdtValue {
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
fn from_crdt_value(v: &CrdtValue) -> SyncValue {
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
fn map_sync_error(err: SyncError) -> NvModStatus {
    match err {
        SyncError::Unauthorized(_) => NvModStatus::PermissionDenied,
        SyncError::Codec(_) | SyncError::CrdtWire(_) | SyncError::Wire(_) => {
            NvModStatus::Codec
        }
        SyncError::PayloadTooLarge { .. }
        | SyncError::SlotLimitExceeded { .. }
        | SyncError::OutOfOrderGapLimitExceeded { .. }
        | SyncError::InvalidValue(_)
        | SyncError::SlotKindMismatch { .. }
        | SyncError::RoomMismatch { .. }
        | SyncError::EpochMismatch { .. }
        | SyncError::PeerSpoofing { .. }
        | SyncError::ClockDriftExceeded { .. }
        | SyncError::UnsupportedVersion(_)
        | SyncError::InvalidOp(_)
        | SyncError::InvalidRole(_)
        | SyncError::InvalidAuthorityMode(_)
        | SyncError::InvalidRejectReason(_)
        | SyncError::NonZeroReserved(_)
        | SyncError::UnknownFlags(_)
        | SyncError::InvalidEntryCount { .. }
        | SyncError::CborDecode(_)
        | SyncError::CborEncode(_) => NvModStatus::InvalidArg,
        _ => NvModStatus::InternalError,
    }
}

impl SyncHybrid for DirectSyncEngine {
    fn create_room(&mut self, room_name: &str, peer_id: u64) -> Result<SyncRoomHandle, NvModStatus> {
        if room_name.is_empty() || peer_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        let mut st = self.lock_inner();
        let id = st.next_id;
        st.next_id = st.next_id.checked_add(1).ok_or(NvModStatus::InternalError)?;
        st.rooms.insert(id, RoomEntry::new(room_name, peer_id));
        Ok(SyncRoomHandle(id))
    }

    fn destroy_room(&mut self, room: SyncRoomHandle) -> Result<(), NvModStatus> {
        let mut st = self.lock_inner();
        if st.rooms.remove(&room.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn status(&mut self, room: SyncRoomHandle) -> Result<RoomStatus, NvModStatus> {
        let st = self.lock_inner();
        st.rooms
            .get(&room.raw())
            .map(|e| map_status(e.client.status()))
            .ok_or(NvModStatus::NullHandle)
    }

    fn connect(&mut self, room: SyncRoomHandle) -> Result<(), NvModStatus> {
        let new_status = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            entry.client.connect();
            map_status(entry.client.status())
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: Vec::new(),
            status: new_status,
        });
        let _ = push_sync_outbound_ready(room.raw(), false);
        Ok(())
    }

    fn disconnect(&mut self, room: SyncRoomHandle) -> Result<(), NvModStatus> {
        let (new_status, had_peers) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let had_peers = entry.client.presence().active_count() > 0;
            entry.client.disconnect();
            (map_status(entry.client.status()), had_peers)
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: Vec::new(),
            status: new_status,
        });
        if had_peers {
            let _ = push_sync_presence_changed(room.raw(), Vec::new());
        }
        let _ = push_sync_outbound_ready(room.raw(), false);
        Ok(())
    }

    fn set_lww(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        value: SyncValue,
        now_ms: u64,
    ) -> Result<SyncOpId, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let crdt_val = to_crdt_value(value);
        let (op_id, status, connected) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let sk = entry.record_key_name(key);
            let op = entry
                .client
                .set_lww(sk, &crdt_val, now_ms)
                .map_err(map_sync_error)?;
            entry.dirty_scratch.clear();
            entry.client.doc_mut().drain_dirty_slots(&mut entry.dirty_scratch);
            let st_now = map_status(entry.client.status());
            let connected = matches!(
                entry.client.status(),
                CoreRoomStatus::Connected | CoreRoomStatus::Syncing
            );
            (map_op_id(op), st_now, connected)
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: vec![key.to_owned()],
            status,
        });
        if connected {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(op_id)
    }

    fn get_lww(&mut self, room: SyncRoomHandle, key: &str) -> Result<Option<SyncValue>, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let sk = StateKey::of(key);
        Ok(entry.client.doc().read_lww_scalar(sk).map(from_crdt_value))
    }

    fn list_push(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        value: SyncValue,
    ) -> Result<SyncOpId, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let crdt_val = to_crdt_value(value);
        let (op_id, status, connected) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let sk = entry.record_key_name(key);
            let op = entry
                .client
                .rga_push(sk, &crdt_val)
                .map_err(map_sync_error)?;
            entry.dirty_scratch.clear();
            entry.client.doc_mut().drain_dirty_slots(&mut entry.dirty_scratch);
            let st_now = map_status(entry.client.status());
            let connected = matches!(
                entry.client.status(),
                CoreRoomStatus::Connected | CoreRoomStatus::Syncing
            );
            (map_op_id(op), st_now, connected)
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: vec![key.to_owned()],
            status,
        });
        if connected {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(op_id)
    }

    fn list_delete(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        target: SyncOpId,
    ) -> Result<SyncOpId, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let target_op = OpId::new(PeerId::new(target.peer_id), target.seq);
        let (op_id, status, connected) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let sk = entry.record_key_name(key);
            let op = entry
                .client
                .rga_delete(sk, target_op)
                .map_err(map_sync_error)?;
            entry.dirty_scratch.clear();
            entry.client.doc_mut().drain_dirty_slots(&mut entry.dirty_scratch);
            let st_now = map_status(entry.client.status());
            let connected = matches!(
                entry.client.status(),
                CoreRoomStatus::Connected | CoreRoomStatus::Syncing
            );
            (map_op_id(op), st_now, connected)
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: vec![key.to_owned()],
            status,
        });
        if connected {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(op_id)
    }

    fn list_read(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
    ) -> Result<Vec<SyncListItem>, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let sk = StateKey::of(key);
        let items = entry
            .client
            .doc()
            .read_rga(sk)
            .map(|list| {
                list.iter_visible()
                    .map(|node| SyncListItem {
                        op_id: map_op_id(node.id),
                        value: from_crdt_value(&node.value),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(items)
    }

    fn counter_increment(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        delta: u64,
    ) -> Result<SyncOpId, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let (op_id, status, connected) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let sk = entry.record_key_name(key);
            let op = entry
                .client
                .pn_increment(sk, delta)
                .map_err(map_sync_error)?;
            entry.dirty_scratch.clear();
            entry.client.doc_mut().drain_dirty_slots(&mut entry.dirty_scratch);
            let st_now = map_status(entry.client.status());
            let connected = matches!(
                entry.client.status(),
                CoreRoomStatus::Connected | CoreRoomStatus::Syncing
            );
            (map_op_id(op), st_now, connected)
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: vec![key.to_owned()],
            status,
        });
        if connected {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(op_id)
    }

    fn counter_decrement(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        delta: u64,
    ) -> Result<SyncOpId, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let (op_id, status, connected) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let sk = entry.record_key_name(key);
            let op = entry
                .client
                .pn_decrement(sk, delta)
                .map_err(map_sync_error)?;
            entry.dirty_scratch.clear();
            entry.client.doc_mut().drain_dirty_slots(&mut entry.dirty_scratch);
            let st_now = map_status(entry.client.status());
            let connected = matches!(
                entry.client.status(),
                CoreRoomStatus::Connected | CoreRoomStatus::Syncing
            );
            (map_op_id(op), st_now, connected)
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: vec![key.to_owned()],
            status,
        });
        if connected {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(op_id)
    }

    fn counter_value(&mut self, room: SyncRoomHandle, key: &str) -> Result<i64, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let sk = StateKey::of(key);
        Ok(entry.client.doc().read_pn_counter(sk).unwrap_or(0))
    }

    fn set_cursor(&mut self, room: SyncRoomHandle, x: f32, y: f32) -> Result<(), NvModStatus> {
        {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            entry.client.set_cursor(x, y);
        }
        let _ = push_sync_outbound_ready(room.raw(), true);
        Ok(())
    }

    fn set_presence_meta(&mut self, room: SyncRoomHandle, meta: &[u8]) -> Result<(), NvModStatus> {
        {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            entry
                .client
                .set_presence_meta(meta)
                .map_err(map_sync_error)?;
        }
        let _ = push_sync_outbound_ready(room.raw(), true);
        Ok(())
    }

    fn peers(&mut self, room: SyncRoomHandle) -> Result<Vec<PeerPresence>, NvModStatus> {
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.snapshot_peers())
    }

    fn export_snapshot(&mut self, room: SyncRoomHandle) -> Result<Vec<u8>, NvModStatus> {
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let delta = entry.client.doc().delta_since(&VersionVector::new());
        let frame = SyncFrame::new(
            entry.client.room_id(),
            SyncBody::SyncDelta {
                room_epoch: entry.client.room_epoch(),
                delta,
            },
        )
        .with_flags(SYNC_FLAG_FULL_SNAPSHOT);
        frame.encode().map_err(map_sync_error)
    }

    fn ingest_sync_frame(
        &mut self,
        room: SyncRoomHandle,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<(), NvModStatus> {
        let frame = SyncFrame::decode(bytes, MAX_INBOUND_SYNC_FRAME_BYTES).map_err(map_sync_error)?;
        let (changed_keys, prev_status, new_status, has_outbound) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let prev = map_status(entry.client.status());
            entry
                .client
                .handle_sync_frame(frame, now_ms)
                .map_err(map_sync_error)?;
            let keys = entry.drain_dirty_key_names();
            let next = map_status(entry.client.status());
            let has_out = !entry.client.sync_outbox.is_empty();
            (keys, prev, next, has_out)
        };
        if !changed_keys.is_empty() || prev_status != new_status {
            let _ = push_sync_doc_changed(RoomDirtyEvent {
                room_id: room.raw(),
                changed_keys,
                status: new_status,
            });
        }
        if has_outbound {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(())
    }

    fn ingest_presence_frame(
        &mut self,
        room: SyncRoomHandle,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<u32, NvModStatus> {
        let (applied, peers) = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            let applied = entry
                .client
                .handle_presence_bytes(bytes, now_ms)
                .map_err(map_sync_error)?;
            let peers = if applied > 0 {
                Some(entry.snapshot_peers())
            } else {
                None
            };
            (applied, peers)
        };
        if let Some(peers) = peers {
            let _ = push_sync_presence_changed(room.raw(), peers);
        }
        Ok(u32::try_from(applied).unwrap_or(u32::MAX))
    }

    fn pop_sync_outbound(&mut self, room: SyncRoomHandle) -> Result<Option<Vec<u8>>, NvModStatus> {
        let mut st = self.lock_inner();
        let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        match entry.client.pop_sync_outbound() {
            Some(frame) => frame.encode().map(Some).map_err(map_sync_error),
            None => Ok(None),
        }
    }

    fn poll_presence_frame(
        &mut self,
        room: SyncRoomHandle,
        now_ms: u64,
    ) -> Result<Option<Vec<u8>>, NvModStatus> {
        let mut buf = [0u8; MAX_PRESENCE_FRAME_BYTES];
        let written = {
            let mut st = self.lock_inner();
            let entry = st.rooms.get_mut(&room.raw()).ok_or(NvModStatus::NullHandle)?;
            entry
                .client
                .poll_presence_into(now_ms, &mut buf)
                .map_err(map_sync_error)?
        };
        Ok(written.map(|len| buf[..len].to_vec()))
    }

    fn live_room_count(&mut self) -> u32 {
        let st = self.lock_inner();
        u32::try_from(st.rooms.len()).unwrap_or(u32::MAX)
    }
}
