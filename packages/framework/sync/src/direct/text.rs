//! Collaborative text operations (`text_edit`, range diffs, anchors, marks, undo/redo) for
//! [`DirectSyncEngine`].

use nativeview_abi::NvModStatus;
use nativeview_crdt::text::{
    AnchorBias, AnchorSide, MarkExpand, MarkKind, TextAnchor, TextChange,
};
use nativeview_crdt::{OpId, PeerId, Step};

use super::DirectSyncEngine;
use super::convert::{from_crdt_value, map_status, map_sync_error, to_crdt_value};
use crate::doc::{TextCommand, TextRevision, TextUpdate};
use crate::error::SyncError;
use crate::handles::StateKey;
use crate::spec::{
    RoomDirtyEvent, RoomStatus, SyncAnchorBias, SyncAnchorPosition, SyncMarkExpand, SyncRoomHandle,
    SyncTextAnchor, SyncTextChange, SyncTextDelta, SyncTextMarkSpan, SyncTextOp,
    push_sync_doc_changed, push_sync_outbound_ready,
};

impl DirectSyncEngine {
    pub(super) fn text_edit_impl(
        &self,
        room: SyncRoomHandle,
        key: &str,
        ops: Vec<SyncTextOp>,
        join: bool,
        now_ms: u64,
    ) -> Result<u64, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let (rev, status, mutated) = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
            for ids in entry.client.take_refused() {
                entry.text_history.forget(ids);
            }
            let state_key = entry.record_key_name(key);
            if ops.is_empty() {
                let rev = entry
                    .client
                    .doc()
                    .slot_for_key(state_key)
                    .map_or(0, |slot| entry.client.doc().text_revision(slot).raw());
                return Ok(rev);
            }
            let mut step = Step::default();
            entry
                .client
                .unit(now_ms, |client| {
                    for op in &ops {
                        let cmd = match op {
                            SyncTextOp::Insert { at, text } => TextCommand::Insert {
                                at: *at as usize,
                                text: text.as_str(),
                            },
                            SyncTextOp::Delete { start, end } => {
                                TextCommand::Delete((*start as usize)..(*end as usize))
                            }
                            SyncTextOp::Mark {
                                start,
                                end,
                                kind,
                                expand,
                                value,
                            } => TextCommand::Mark {
                                range: (*start as usize)..(*end as usize),
                                kind: MarkKind::new(*kind, from_sync_expand(*expand)),
                                value: value.clone().map(to_crdt_value),
                            },
                        };
                        let rec = client.edit_text(state_key, &cmd, now_ms)?;
                        step.add(&rec);
                    }
                    Ok::<(), SyncError>(())
                })
                .map_err(map_sync_error)?;
            entry.text_history.record(step, join);
            entry
                .client
                .doc_mut()
                .drain_dirty_slots(&mut entry.dirty_scratch);
            let rev = entry
                .client
                .doc()
                .slot_for_key(state_key)
                .map_or(0, |slot| entry.client.doc().text_revision(slot).raw());
            (rev, map_status(entry.client.status()), true)
        };
        if mutated {
            let _ = push_sync_doc_changed(RoomDirtyEvent {
                room_id: room.raw(),
                changed_keys: vec![key.to_owned()],
                status,
            });
            if matches!(status, RoomStatus::Connected | RoomStatus::Syncing) {
                let _ = push_sync_outbound_ready(room.raw(), false);
            }
        }
        Ok(rev)
    }

    pub(super) fn text_read_impl(
        &self,
        room: SyncRoomHandle,
        key: &str,
    ) -> Result<String, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry
            .client
            .doc()
            .read_text(StateKey::of(key))
            .map_or_else(String::new, |t| t.as_str().to_owned()))
    }

    pub(super) fn text_marks_impl(
        &self,
        room: SyncRoomHandle,
        key: &str,
        start: u32,
        end: u32,
    ) -> Result<Vec<SyncTextMarkSpan>, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let Some(text) = entry.client.doc().read_text(StateKey::of(key)) else {
            return Ok(Vec::new());
        };
        let s = (start as usize).min(text.len());
        let e = (end as usize).min(text.len());
        if s >= e {
            return Ok(Vec::new());
        }
        Ok(text
            .mark_spans_with_expand(s..e)
            .into_iter()
            .map(|(m, expand)| SyncTextMarkSpan {
                start: u32::try_from(m.start).unwrap_or(u32::MAX),
                end: u32::try_from(m.end).unwrap_or(u32::MAX),
                kind: m.kind,
                expand: to_sync_expand(expand),
                value: from_crdt_value(&m.value),
            })
            .collect())
    }

    pub(super) fn text_changes_since_impl(
        &self,
        room: SyncRoomHandle,
        key: &str,
        since_revision: u64,
    ) -> Result<SyncTextDelta, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let Some(slot) = entry.client.doc().slot_for_key(StateKey::of(key)) else {
            return Ok(SyncTextDelta {
                revision: 0,
                changes: Vec::new(),
            });
        };
        let mut rev = TextRevision::from_raw(since_revision);
        let mut raw = Vec::new();
        let update = entry.client.doc().text_changes_since(slot, &mut rev, &mut raw);
        let changes = match update {
            TextUpdate::Unchanged => Vec::new(),
            TextUpdate::Reset => vec![SyncTextChange::Reset],
            TextUpdate::Changed => raw
                .into_iter()
                .map(|c| match c.change {
                    TextChange::Splice {
                        at,
                        removed,
                        inserted,
                    } => SyncTextChange::Splice {
                        at: u32::try_from(at).unwrap_or(u32::MAX),
                        removed: u32::try_from(removed).unwrap_or(u32::MAX),
                        inserted: u32::try_from(inserted).unwrap_or(u32::MAX),
                        local: c.local,
                    },
                    TextChange::Format { start, end } => SyncTextChange::Format {
                        start: u32::try_from(start).unwrap_or(u32::MAX),
                        end: u32::try_from(end).unwrap_or(u32::MAX),
                        local: c.local,
                    },
                })
                .collect(),
        };
        Ok(SyncTextDelta {
            revision: rev.raw(),
            changes,
        })
    }

    pub(super) fn text_anchor_impl(
        &self,
        room: SyncRoomHandle,
        key: &str,
        offset: u32,
        bias: SyncAnchorBias,
    ) -> Result<SyncTextAnchor, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let bias = match bias {
            SyncAnchorBias::Before => AnchorBias::Left,
            SyncAnchorBias::After => AnchorBias::Right,
        };
        let anchor = entry
            .client
            .doc()
            .text_anchor(StateKey::of(key), offset as usize, bias)
            .map_err(map_sync_error)?;
        Ok(to_sync_anchor(anchor))
    }

    pub(super) fn text_resolve_anchor_impl(
        &self,
        room: SyncRoomHandle,
        key: &str,
        anchor: SyncTextAnchor,
    ) -> Result<Option<SyncAnchorPosition>, NvModStatus> {
        if key.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let st = self.lock_inner();
        let entry = st.rooms.get(&room.raw()).ok_or(NvModStatus::NullHandle)?;
        let Some(text) = entry.client.doc().read_text(StateKey::of(key)) else {
            return Ok(None);
        };
        let core_anchor = from_sync_anchor(anchor).ok_or(NvModStatus::InvalidArg)?;
        Ok(text.resolve(&core_anchor).map(|pos| SyncAnchorPosition {
            offset: u32::try_from(pos.offset).unwrap_or(u32::MAX),
            gone: pos.gone,
        }))
    }

    pub(super) fn shift_text_history(
        &self,
        room: SyncRoomHandle,
        redo: bool,
        now_ms: u64,
    ) -> Result<bool, NvModStatus> {
        let (acted, keys, status) = {
            let mut st = self.lock_inner();
            let entry = st
                .rooms
                .get_mut(&room.raw())
                .ok_or(NvModStatus::NullHandle)?;
            for ids in entry.client.take_refused() {
                entry.text_history.forget(ids);
            }
            let acted = if redo {
                entry.client.redo(&mut entry.text_history, now_ms)
            } else {
                entry.client.undo(&mut entry.text_history, now_ms)
            }
            .map_err(map_sync_error)?;
            let keys = entry.drain_dirty_key_names();
            (acted, keys, map_status(entry.client.status()))
        };
        if acted {
            let _ = push_sync_doc_changed(RoomDirtyEvent {
                room_id: room.raw(),
                changed_keys: keys,
                status,
            });
            if matches!(status, RoomStatus::Connected | RoomStatus::Syncing) {
                let _ = push_sync_outbound_ready(room.raw(), false);
            }
        }
        Ok(acted)
    }

    pub(super) fn text_can_undo_impl(&self, room: SyncRoomHandle) -> Result<bool, NvModStatus> {
        let mut st = self.lock_inner();
        let entry = st
            .rooms
            .get_mut(&room.raw())
            .ok_or(NvModStatus::NullHandle)?;
        for ids in entry.client.take_refused() {
            entry.text_history.forget(ids);
        }
        Ok(entry.text_history.can_undo())
    }

    pub(super) fn text_can_redo_impl(&self, room: SyncRoomHandle) -> Result<bool, NvModStatus> {
        let mut st = self.lock_inner();
        let entry = st
            .rooms
            .get_mut(&room.raw())
            .ok_or(NvModStatus::NullHandle)?;
        for ids in entry.client.take_refused() {
            entry.text_history.forget(ids);
        }
        Ok(entry.text_history.can_redo())
    }
}

fn from_sync_expand(e: SyncMarkExpand) -> MarkExpand {
    match e {
        SyncMarkExpand::None => MarkExpand::None,
        SyncMarkExpand::Before => MarkExpand::Before,
        SyncMarkExpand::After => MarkExpand::After,
        SyncMarkExpand::Both => MarkExpand::Both,
    }
}

fn to_sync_expand(e: MarkExpand) -> SyncMarkExpand {
    match e {
        MarkExpand::None => SyncMarkExpand::None,
        MarkExpand::Before => SyncMarkExpand::Before,
        MarkExpand::After => SyncMarkExpand::After,
        MarkExpand::Both => SyncMarkExpand::Both,
    }
}

fn to_sync_anchor(a: TextAnchor) -> SyncTextAnchor {
    let side = if a.is_edge() {
        match a.side {
            AnchorSide::Before => 0,
            AnchorSide::After => 3,
        }
    } else {
        match a.side {
            AnchorSide::Before => 1,
            AnchorSide::After => 2,
        }
    };
    SyncTextAnchor {
        peer_id: a.id.peer.0,
        seq: a.id.seq,
        side,
    }
}

fn from_sync_anchor(a: SyncTextAnchor) -> Option<TextAnchor> {
    match a.side {
        0 => Some(TextAnchor::START),
        1 => Some(TextAnchor::before(OpId::new(PeerId::new(a.peer_id), a.seq))),
        2 => Some(TextAnchor::after(OpId::new(PeerId::new(a.peer_id), a.seq))),
        3 => Some(TextAnchor::END),
        _ => None,
    }
}
