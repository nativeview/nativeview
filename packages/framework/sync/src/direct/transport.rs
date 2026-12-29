//! Snapshot export, frame ingestion, and outbound polling helpers for [`DirectSyncEngine`].

use nativeview_abi::NvModStatus;
use nativeview_crdt::VersionVector;

use super::DirectSyncEngine;
use super::convert::map_sync_error;
use crate::spec::{
    RoomDirtyEvent, SyncRoomHandle, push_sync_doc_changed, push_sync_outbound_ready,
    push_sync_presence_changed,
};
use crate::wire::{MAX_PRESENCE_FRAME_BYTES, SyncBody, SyncFrame};

/// Maximum single sync frame payload bytes accepted when decoding inbound sync frames (`16 MiB`,
/// matching `nativeview_crdt::MAX_WIRE_BYTES` so default 4 MiB `SnapshotChunk` frames + header
/// envelope are accepted cleanly).
const MAX_INBOUND_SYNC_FRAME_BYTES: usize = nativeview_crdt::MAX_WIRE_BYTES;

impl DirectSyncEngine {
    pub(super) fn export_snapshot_impl(
        &self,
        room: SyncRoomHandle,
    ) -> Result<Vec<u8>, NvModStatus> {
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

    pub(super) fn ingest_sync_frame_impl(
        &self,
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

    pub(super) fn ingest_presence_frame_impl(
        &self,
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

    pub(super) fn pop_sync_outbound_impl(
        &self,
        room: SyncRoomHandle,
    ) -> Result<Option<Vec<u8>>, NvModStatus> {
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

    pub(super) fn poll_presence_frame_impl(
        &self,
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
}
