//! Text slots of a [`SyncDoc`]: local edits, remote operations, and the ranges they changed.

use core::ops::Range;
use std::collections::VecDeque;

use nativeview_crdt::text::{
    AnchorBias, AnchorPosition, IdSpan, MarkKind, TextAnchor, TextApply, TextChange, TextInsert,
    TextOp, TextSeq, TextStep, TextUndo,
};
use nativeview_crdt::{CrdtRecord, CrdtValue, OpId};

use super::{SyncDoc, SyncSlotData, SyncSlotKind};
use crate::error::SyncError;
use crate::handles::{StateKey, SyncSlotId};

/// Changes a text slot remembers for its observers. One that falls further behind reads the whole
/// text again.
pub const MAX_TEXT_CHANGES: usize = 256;

/// One visible change of a synced text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncedTextChange {
    /// Changed range, in the text as it was right before this change.
    pub change: TextChange,
    /// `true` for edits made through this replica, including undo.
    pub local: bool,
}

/// Position of an observer in the changes of one text slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextRevision(u64);

/// What happened to a text since a [`TextRevision`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextUpdate {
    /// Nothing.
    Unchanged,
    /// The changes in the output list, in order.
    Changed,
    /// More than the slot remembers: read the text again.
    Reset,
}

/// Text of one slot with its recent changes.
#[derive(Debug, Clone, Default)]
pub struct TextSlot {
    pub(crate) seq: TextSeq,
    changes: VecDeque<SyncedTextChange>,
    /// Revision behind the last entry of `changes`.
    revision: u64,
    scratch: Vec<TextChange>,
}

impl TextSlot {
    /// The text.
    #[inline]
    pub const fn text(&self) -> &TextSeq {
        &self.seq
    }

    fn publish(&mut self, local: bool) {
        for change in self.scratch.drain(..) {
            if self.changes.len() == MAX_TEXT_CHANGES {
                self.changes.pop_front();
            }
            self.changes.push_back(SyncedTextChange { change, local });
            self.revision += 1;
        }
    }

    /// Drops the text. Observers are told to read it again.
    pub(super) fn reset(&mut self) {
        self.seq = TextSeq::new();
        self.changes.clear();
        // Skips one revision, so no observer finds its own in the emptied list.
        self.revision += 1;
    }

    fn changes_since(&self, seen: TextRevision, out: &mut Vec<SyncedTextChange>) -> TextUpdate {
        let behind = self.revision.saturating_sub(seen.0) as usize;
        if behind == 0 {
            return TextUpdate::Unchanged;
        }
        let Some(from) = self.changes.len().checked_sub(behind) else {
            return TextUpdate::Reset;
        };
        out.extend(self.changes.range(from..));
        TextUpdate::Changed
    }
}

/// One local edit of a synced text. Offsets are UTF-8 bytes on character boundaries.
#[derive(Debug, Clone, PartialEq)]
pub enum TextCommand<'a> {
    /// Insert text.
    Insert {
        /// Byte offset.
        at: usize,
        /// Text to insert.
        text: &'a str,
    },
    /// Delete a range.
    Delete(Range<usize>),
    /// Set a kind of formatting on a range, or clear it with `None`.
    Mark {
        /// Byte range.
        range: Range<usize>,
        /// Formatting kind.
        kind: MarkKind,
        /// New value.
        value: Option<CrdtValue>,
    },
    /// Undo or redo an earlier edit.
    Revert(&'a TextUndo),
}

/// Applies a text operation that came from a record.
pub(super) fn apply_text_op(slot: &mut TextSlot, op: &TextOp) -> Result<bool, SyncError> {
    let outcome = slot.seq.apply(op, &mut slot.scratch);
    slot.publish(false);
    Ok(outcome? != TextApply::Known)
}

impl SyncDoc {
    /// Text stored under `key`, if that slot exists and holds text.
    #[inline]
    pub fn read_text(&self, key: StateKey) -> Option<&TextSeq> {
        self.read_text_slot(self.slot_for_key(key)?)
    }

    /// Text stored in `slot`.
    #[inline]
    pub fn read_text_slot(&self, slot: SyncSlotId) -> Option<&TextSeq> {
        self.text_slot(slot).map(TextSlot::text)
    }

    fn text_slot(&self, slot: SyncSlotId) -> Option<&TextSlot> {
        match &self.payloads.get(slot.index())?.data {
            SyncSlotData::Text(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn text_slot_mut(&mut self, key: StateKey) -> Option<(SyncSlotId, &mut TextSlot)> {
        let slot = self.slot_for_key(key)?;
        match &mut self.payloads.get_mut(slot.index())?.data {
            SyncSlotData::Text(text) => Some((slot, text)),
            _ => None,
        }
    }

    /// Current revision of the text in `slot`, for [`Self::text_changes_since`].
    pub fn text_revision(&self, slot: SyncSlotId) -> TextRevision {
        TextRevision(self.text_slot(slot).map_or(0, |t| t.revision))
    }

    /// Appends the changes since `seen` to `out` and moves `seen` to the current revision.
    pub fn text_changes_since(
        &self,
        slot: SyncSlotId,
        seen: &mut TextRevision,
        out: &mut Vec<SyncedTextChange>,
    ) -> TextUpdate {
        let Some(text) = self.text_slot(slot) else {
            return TextUpdate::Unchanged;
        };
        let update = text.changes_since(*seen, out);
        *seen = TextRevision(text.revision);
        update
    }

    /// Applies a local edit and returns its operations with what reverts them.
    pub fn edit_text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
        now_ms: u64,
    ) -> Result<Vec<TextStep>, SyncError> {
        let slot = self.ensure_slot(key, SyncSlotKind::Text, 0, key.raw(), 0)?;
        let first = OpId::new(self.local_peer, self.next_seq);
        // Every step of a revert that sets formatting shares this timestamp.
        let timestamp = match command {
            TextCommand::Insert { .. } | TextCommand::Delete(_) => self.hlc.last_timestamp(),
            TextCommand::Mark { .. } | TextCommand::Revert(_) => self.hlc.tick(now_ms),
        };
        let SyncSlotData::Text(text) = &mut self.payloads[slot.index()].data else {
            return Err(SyncError::SlotKindMismatch {
                key,
                expected: SyncSlotKind::Text,
                actual: self.meta[slot.index()].kind,
            });
        };
        let step = |edit: nativeview_crdt::text::TextEdit| TextStep {
            op: edit.op,
            undo: Some(edit.undo),
            moved: None,
        };
        let steps = match command {
            TextCommand::Insert { at, text: piece } => {
                let insert: TextInsert = text.seq.insert(*at, piece, first)?;
                text.scratch.push(TextChange::Splice {
                    at: *at,
                    removed: 0,
                    inserted: piece.len(),
                });
                vec![TextStep {
                    undo: Some(insert.undo()),
                    op: insert.into_op(*piece),
                    moved: None,
                }]
            }
            TextCommand::Delete(range) => {
                let edit = text.seq.delete(range.clone(), first)?;
                text.scratch.push(TextChange::Splice {
                    at: range.start,
                    removed: range.len(),
                    inserted: 0,
                });
                vec![step(edit)]
            }
            TextCommand::Mark { range, kind, value } => {
                let edit = text
                    .seq
                    .mark(range.clone(), *kind, value.clone(), first, timestamp)?;
                text.scratch.push(TextChange::Format {
                    start: range.start,
                    end: range.end,
                });
                vec![step(edit)]
            }
            TextCommand::Revert(undo) => {
                text.seq.revert(undo, first, timestamp, &mut text.scratch)?
            }
        };
        text.publish(true);
        let taken: u64 = steps.iter().map(|s| u64::from(s.op.op_ids().len)).sum();
        if let Ok(len) = u32::try_from(taken)
            && len > 0
        {
            self.next_seq += taken;
            self.observe_ops(IdSpan::new(first, len));
            self.finish_slot_op(slot, OpId::new(first.peer, self.next_seq - 1));
        }
        Ok(steps)
    }

    /// Takes back a local text operation the room refused.
    pub(crate) fn retract_text(&mut self, key: StateKey, op: &TextOp, undo: Option<&TextUndo>) {
        if let Some((slot, text)) = self.text_slot_mut(key) {
            text.seq.retract(op, undo, &mut text.scratch);
            text.publish(false);
            self.mark_slot_dirty(slot);
        }
    }

    /// Creates a stable position in the text under `key`.
    pub fn text_anchor(
        &self,
        key: StateKey,
        offset: usize,
        bias: AnchorBias,
    ) -> Result<TextAnchor, SyncError> {
        match self.read_text(key) {
            Some(text) => Ok(text.anchor(offset, bias)?),
            None => Ok(TextSeq::new().anchor(offset, bias)?),
        }
    }

    /// Current place of a stable position in the text under `key`.
    pub fn resolve_text_anchor(
        &self,
        key: StateKey,
        anchor: &TextAnchor,
    ) -> Option<AnchorPosition> {
        self.read_text(key)?.resolve(anchor)
    }
}

/// Wraps the operation of a local edit into the record that is sent.
pub(crate) fn text_record(key: StateKey, op: TextOp) -> CrdtRecord {
    CrdtRecord::Text {
        namespace: 0,
        text_id: key.raw(),
        op,
    }
}
