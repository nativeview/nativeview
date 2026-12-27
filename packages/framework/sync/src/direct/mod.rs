//! Direct-FFI stateful Rust service implementing [`crate::spec::SyncHybrid`] over
//! [`crate::SyncClient`], [`crate::SyncDoc`], and [`crate::PresenceTable`].
//!
//! Locks are always dropped before pushing EXT-3 events (`push_sync_doc_changed`,
//! `push_sync_presence_changed`, `push_sync_outbound_ready`) so re-entrant event listeners can
//! safely read room state without deadlocking.

mod convert;
mod entry;
mod random;
mod text;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;
use nativeview_crdt::{OpId, PeerId, VersionVector};

use crate::client::SyncClient;
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::spec::{
    PeerPresence, RoomAccess, RoomDirtyEvent, RoomRefusal, RoomStatus, SetAsideText,
    SyncAnchorBias, SyncAnchorPosition, SyncHybrid, SyncListItem, SyncOpId, SyncPerson,
    SyncRoomHandle, SyncTextAnchor, SyncTextDelta, SyncTextMarkSpan, SyncTextOp, SyncValue,
    push_sync_doc_changed, push_sync_outbound_ready, push_sync_presence_changed,
};
use crate::wire::{MAX_PRESENCE_FRAME_BYTES, SyncBody, SyncFrame};
use convert::{from_crdt_value, map_op_id, map_reason, map_status, map_sync_error, to_crdt_value};
use entry::RoomEntry;
use random::HostRandom;

/// Maximum single sync frame payload bytes accepted when decoding inbound sync frames (`16 MiB`,
/// matching `nativeview_crdt::MAX_WIRE_BYTES` so default 4 MiB `SnapshotChunk` frames + header
/// envelope are accepted cleanly).
const MAX_INBOUND_SYNC_FRAME_BYTES: usize = nativeview_crdt::MAX_WIRE_BYTES;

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

    /// Runs one local write under `key` and tells listeners about it once the lock is free.
    fn write(
        &self,
        room: SyncRoomHandle,
        key: &str,
        write: impl FnOnce(&mut SyncClient, StateKey) -> Result<OpId, SyncError>,
    ) -> Result<SyncOpId, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let (op, status) = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
            let state_key = entry.record_key_name(key);
            let op = write(&mut entry.client, state_key).map_err(map_sync_error)?;
            entry
                .client
                .doc_mut()
                .drain_dirty_slots(&mut entry.dirty_scratch);
            (op, map_status(entry.client.status()))
        };
        let _ = push_sync_doc_changed(RoomDirtyEvent {
            room_id: room.raw(),
            changed_keys: vec![key.to_owned()],
            status,
        });
        if matches!(status, RoomStatus::Connected | RoomStatus::Syncing) {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(map_op_id(op))
    }
}

impl SyncHybrid for DirectSyncEngine {
    fn create_room(&mut self, room_name: &str) -> Result<SyncRoomHandle, NvModStatus> {
        if room_name.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let mut st = self.lock_inner();
        let id = st.next_id;
        st.next_id = st
            .next_id
            .checked_add(1)
            .ok_or(NvModStatus::InternalError)?;
        let entry = RoomEntry::new(room_name, &HostRandom).map_err(map_sync_error)?;
        st.rooms.insert(id, entry);
        Ok(SyncRoomHandle(id))
    }

    fn peer_id(&mut self, room: SyncRoomHandle) -> Result<u64, NvModStatus> {
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.client.peer_id().as_u64())
    }

    fn set_aside(&mut self, room: SyncRoomHandle) -> Result<Vec<SetAsideText>, NvModStatus> {
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let texts = entry.client.set_aside_texts().into_iter();
        Ok(texts
            .map(|(key, author, text)| SetAsideText {
                key: entry.key_name(key),
                author: author.as_u64(),
                text,
            })
            .collect())
    }

    fn offer_set_aside(&mut self, room: SyncRoomHandle) -> Result<bool, NvModStatus> {
        let offered = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
            entry.client.offer_set_aside()
        };
        if offered {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(offered)
    }

    fn drop_set_aside(&mut self, room: SyncRoomHandle) -> Result<(), NvModStatus> {
        let mut st = self.lock_inner();
        let entry = st
            .rooms
            .get_mut(&room.raw())
            .ok_or(NvModStatus::NullHandle)?;
        drop(entry.client.take_set_aside());
        Ok(())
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

    fn refusal(&mut self, room: SyncRoomHandle) -> Result<Option<RoomRefusal>, NvModStatus> {
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.client.join_refusal().map(|refusal| RoomRefusal {
            reason: map_reason(refusal.reason),
            detail: refusal.detail.clone(),
        }))
    }

    fn access(&mut self, room: SyncRoomHandle) -> Result<RoomAccess, NvModStatus> {
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.standing().1)
    }

    fn person(
        &mut self,
        room: SyncRoomHandle,
        peer_id: u64,
    ) -> Result<Option<SyncPerson>, NvModStatus> {
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.person(PeerId::new(peer_id)))
    }

    fn connect(&mut self, room: SyncRoomHandle) -> Result<(), NvModStatus> {
        let new_status = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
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
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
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
        let value = to_crdt_value(value);
        self.write(room, key, |client, key| client.set_lww(key, &value, now_ms))
    }

    fn get_lww(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
    ) -> Result<Option<SyncValue>, NvModStatus> {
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
        let value = to_crdt_value(value);
        self.write(room, key, |client, key| client.rga_push(key, &value))
    }

    fn list_delete(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        target: SyncOpId,
    ) -> Result<SyncOpId, NvModStatus> {
        let target = OpId::new(PeerId::new(target.peer_id), target.seq);
        self.write(room, key, |client, key| client.rga_delete(key, target))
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
        self.write(room, key, |client, key| client.pn_increment(key, delta))
    }

    fn counter_decrement(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        delta: u64,
    ) -> Result<SyncOpId, NvModStatus> {
        self.write(room, key, |client, key| client.pn_decrement(key, delta))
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
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
            entry.client.set_cursor(x, y);
        }
        let _ = push_sync_outbound_ready(room.raw(), true);
        Ok(())
    }

    fn set_presence_meta(&mut self, room: SyncRoomHandle, meta: &[u8]) -> Result<(), NvModStatus> {
        {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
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
        let delta = entry.client.doc().full_delta_since(&VersionVector::new());
        let frame = SyncFrame::new(
            entry.client.room_id(),
            SyncBody::SyncDelta {
                room_epoch: entry.client.room_epoch(),
                delta,
            },
        )
        .as_catch_up(VersionVector::new());
        frame.encode().map_err(map_sync_error)
    }

    fn ingest_sync_frame(
        &mut self,
        room: SyncRoomHandle,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<(), NvModStatus> {
        let (res, changed_keys, before, after, has_outbound, peers) = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
            let before = entry.standing();
            let people = entry.client.people().revision();
            let res = entry
                .client
                .handle_sync_bytes(bytes, MAX_INBOUND_SYNC_FRAME_BYTES, now_ms);
            for ids in entry.client.take_refused() {
                entry.text_history.forget(ids);
            }
            let keys = entry.drain_dirty_key_names();
            let after = entry.standing();
            let has_out = !entry.client.sync_outbox.is_empty();
            let peers = (entry.client.people().revision() != people)
                .then(|| entry.snapshot_peers())
                .filter(|peers| !peers.is_empty());
            (res, keys, before, after, has_out, peers)
        };
        if !changed_keys.is_empty() || before != after {
            let _ = push_sync_doc_changed(RoomDirtyEvent {
                room_id: room.raw(),
                changed_keys,
                status: after.0,
            });
        }
        if let Some(peers) = peers {
            let _ = push_sync_presence_changed(room.raw(), peers);
        }
        if has_outbound {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        res.map_err(map_sync_error)
    }

    fn ingest_presence_frame(
        &mut self,
        room: SyncRoomHandle,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<u32, NvModStatus> {
        let (applied, peers) = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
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
        let entry = st
            .rooms
            .get_mut(&room.raw())
            .ok_or(NvModStatus::NullHandle)?;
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
        let (written, has_outbound) = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
            let was_idle = entry.client.sync_outbox.is_empty();
            entry.client.tick(now_ms);
            let has_outbound = was_idle && !entry.client.sync_outbox.is_empty();
            let written = entry
                .client
                .poll_presence_into(now_ms, &mut buf)
                .map_err(map_sync_error)?;
            (written, has_outbound)
        };
        if has_outbound {
            let _ = push_sync_outbound_ready(room.raw(), false);
        }
        Ok(written.map(|len| buf[..len].to_vec()))
    }

    fn live_room_count(&mut self) -> u32 {
        let st = self.lock_inner();
        u32::try_from(st.rooms.len()).unwrap_or(u32::MAX)
    }

    fn text_edit(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        ops: Vec<SyncTextOp>,
        join: bool,
        now_ms: u64,
    ) -> Result<u64, NvModStatus> {
        self.text_edit_impl(room, key, ops, join, now_ms)
    }

    fn text_read(&mut self, room: SyncRoomHandle, key: &str) -> Result<String, NvModStatus> {
        self.text_read_impl(room, key)
    }

    fn text_marks(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        start: u32,
        end: u32,
    ) -> Result<Vec<SyncTextMarkSpan>, NvModStatus> {
        self.text_marks_impl(room, key, start, end)
    }

    fn text_changes_since(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        since_revision: u64,
    ) -> Result<SyncTextDelta, NvModStatus> {
        self.text_changes_since_impl(room, key, since_revision)
    }

    fn text_anchor(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        offset: u32,
        bias: SyncAnchorBias,
    ) -> Result<SyncTextAnchor, NvModStatus> {
        self.text_anchor_impl(room, key, offset, bias)
    }

    fn text_resolve_anchor(
        &mut self,
        room: SyncRoomHandle,
        key: &str,
        anchor: SyncTextAnchor,
    ) -> Result<Option<SyncAnchorPosition>, NvModStatus> {
        self.text_resolve_anchor_impl(room, key, anchor)
    }

    fn text_undo(&mut self, room: SyncRoomHandle, now_ms: u64) -> Result<bool, NvModStatus> {
        self.shift_text_history(room, false, now_ms)
    }

    fn text_redo(&mut self, room: SyncRoomHandle, now_ms: u64) -> Result<bool, NvModStatus> {
        self.shift_text_history(room, true, now_ms)
    }

    fn text_can_undo(&mut self, room: SyncRoomHandle) -> Result<bool, NvModStatus> {
        self.text_can_undo_impl(room)
    }

    fn text_can_redo(&mut self, room: SyncRoomHandle) -> Result<bool, NvModStatus> {
        self.text_can_redo_impl(room)
    }
}
