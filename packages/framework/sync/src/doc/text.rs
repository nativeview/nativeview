//! Text slots of a [`SyncDoc`]: local edits, remote operations, and the ranges they changed.

use core::ops::Range;
use std::collections::VecDeque;

use nativeview_crdt::says::{Effects, Slot};
use nativeview_crdt::text::{
    AnchorBias, AnchorPosition, IdSpan, MarkKind, TextAnchor, TextApply, TextChange, TextOp,
    TextSeq,
};
use nativeview_crdt::{CrdtRecord, CrdtValue, OpId, VersionVector};

use super::{SyncDoc, SyncSlotData, SyncSlotKind, record_state_key};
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

impl TextRevision {
    /// Raw monotonic revision counter.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Reconstructs a [`TextRevision`] from a raw monotonic counter.
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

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

    pub(super) fn switch(&mut self, ops: &[IdSpan], effects: Effects<'_>, local: bool) {
        self.seq.switch(ops, effects, &mut self.scratch);
        self.publish(local);
    }

    pub(super) fn retract(&mut self, op: &TextOp, effects: Effects<'_>) {
        self.seq.retract(op, effects, &mut self.scratch);
        self.publish(false);
    }

    /// Drops the text. Observers are told to read it again.
    pub(super) fn reset(&mut self) {
        self.seq.reset();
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
}

/// Applies a text operation that came from a record.
pub(super) fn apply_text_op(
    slot: &mut TextSlot,
    op: &TextOp,
    effects: Effects<'_>,
) -> Result<bool, SyncError> {
    let outcome = slot.seq.apply_in(op, effects, &mut slot.scratch);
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

    /// Applies a local edit and returns its operation.
    pub fn edit_text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
        now_ms: u64,
    ) -> Result<CrdtRecord, SyncError> {
        let slot = self.ensure_slot(key, SyncSlotKind::Text, 0, key.raw(), 0)?;
        let slot_name = self.slot_name(key);
        let first = OpId::new(self.local_peer, self.next_seq);
        let timestamp = match command {
            TextCommand::Mark { .. } => self.hlc.tick(now_ms),
            _ => self.hlc.last_timestamp(),
        };
        let effects = Effects::new(&self.says, slot_name);
        let SyncSlotData::Text(text) = &mut self.payloads[slot.index()].data else {
            return Err(SyncError::SlotKindMismatch {
                key,
                expected: SyncSlotKind::Text,
                actual: self.meta[slot.index()].kind,
            });
        };
        let op = match command {
            TextCommand::Insert { at, text: piece } => {
                let insert = text.seq.insert(*at, piece, first)?;
                text.scratch.push(TextChange::Splice {
                    at: *at,
                    removed: 0,
                    inserted: piece.len(),
                });
                insert.into_op(*piece)
            }
            TextCommand::Delete(range) => {
                text.seq
                    .delete_in(range.clone(), first, effects, &mut text.scratch)?
            }
            TextCommand::Mark { range, kind, value } => {
                let op = text.seq.mark_in(
                    range.clone(),
                    *kind,
                    value.clone(),
                    first,
                    timestamp,
                    effects,
                )?;
                if self.says.is_on(slot_name, first) {
                    text.scratch.push(TextChange::Format {
                        start: range.start,
                        end: range.end,
                    });
                }
                op
            }
        };
        text.publish(true);
        Ok(self.finish_text_op(key, slot, op))
    }

    /// Notes a local operation that is applied already.
    fn finish_text_op(&mut self, key: StateKey, slot: SyncSlotId, op: TextOp) -> CrdtRecord {
        let ids = op.op_ids();
        self.next_seq += u64::from(ids.len);
        self.observe_ops(ids);
        self.finish_slot_op(slot, ids.last());
        text_record(self.slot_name(key), op)
    }

    /// Deletes the characters of the text `key` among `chars` that exist, also those somebody else
    /// has deleted ([`TextSeq::delete_chars`]).
    pub(crate) fn delete_chars(
        &mut self,
        key: StateKey,
        chars: &[IdSpan],
    ) -> Result<Option<CrdtRecord>, SyncError> {
        let first = OpId::new(self.local_peer, self.next_seq);
        let slot_name = self.slot_name(key);
        let Some(slot) = self.slot_for_key(key) else {
            return Ok(None);
        };
        let effects = Effects::new(&self.says, slot_name);
        let SyncSlotData::Text(text) = &mut self.payloads[slot.index()].data else {
            return Ok(None);
        };
        let op = text
            .seq
            .delete_chars_in(chars, first, effects, &mut text.scratch)?;
        text.publish(true);
        Ok(op.map(|op| self.finish_text_op(key, slot, op)))
    }

    /// Inserts own text again under the ids it had, behind the character `after` or at the start.
    pub(crate) fn insert_text_behind(
        &mut self,
        key: StateKey,
        after: Option<OpId>,
        id: OpId,
        words: &str,
    ) -> Result<CrdtRecord, SyncError> {
        let slot = self.ensure_slot(key, SyncSlotKind::Text, 0, key.raw(), 0)?;
        let anchor = after.map_or(TextAnchor::START, TextAnchor::after);
        let at = self
            .resolve_text_anchor(key, &anchor)
            .map_or(0, |p| p.offset);
        let Some((_, text)) = self.text_slot_mut(key) else {
            return Err(SyncError::InvalidValue("no text to insert into"));
        };
        let op = text.seq.insert(at, words, id)?.into_op(words);
        text.scratch.push(TextChange::Splice {
            at,
            removed: 0,
            inserted: words.len(),
        });
        text.publish(true);
        self.observe_ops(op.op_ids());
        self.finish_slot_op(slot, op.op_ids().last());
        Ok(text_record(self.slot_name(key), op))
    }

    /// The own text record `rec`, which has not been sent yet, as it leaves this client, or `None`
    /// when it goes as it is ([`TextSeq::seal`]).
    pub(crate) fn seal_text(&mut self, rec: &CrdtRecord) -> Option<Vec<CrdtRecord>> {
        let CrdtRecord::Text { op, .. } = rec else {
            return None;
        };
        let (_, text) = self.text_slot_mut(record_state_key(rec)?)?;
        Some(like(rec, text.seq.seal(op)?))
    }

    /// The applied text record `rec` as participants get it, or `None` when it travels as it is
    /// ([`TextSeq::outgoing`]).
    pub(crate) fn outgoing_text(&self, rec: &CrdtRecord) -> Option<Vec<CrdtRecord>> {
        let CrdtRecord::Text { op, .. } = rec else {
            return None;
        };
        let text = self.read_text(record_state_key(rec)?)?;
        Some(like(rec, text.outgoing(op)?))
    }

    /// Whether the text under `key` can take all of `ops`, one after the other ([`TextSeq::check`]).
    pub(crate) fn check_text(&self, key: StateKey, ops: &[&TextOp]) -> Result<(), SyncError> {
        match self.read_text(key) {
            Some(text) => text.check(ops)?,
            None => TextSeq::new().check(ops)?,
        }
        Ok(())
    }

    /// Text that became visible again since the last call and still is, for participants who have
    /// its characters without it.
    pub(crate) fn take_returned_text(&mut self) -> Vec<CrdtRecord> {
        let mut out = Vec::new();
        for (key, span) in core::mem::take(&mut self.returned_text) {
            let mut ops = Vec::new();
            if let Some(text) = self.read_text(key) {
                text.visible_text(span, &mut ops);
            }
            let slot = self.slot_name(key);
            out.extend(ops.into_iter().map(|op| text_record(slot, op)));
        }
        out.dedup();
        out
    }

    /// The version to report to a room: without characters whose text is missing here
    /// ([`TextSeq::missing_text`]).
    pub(crate) fn reported_version(&self) -> VersionVector {
        let mut version = self.version_vector.clone();
        for payload in &self.payloads {
            if let SyncSlotData::Text(text) = &payload.data {
                for span in text.seq.missing_text() {
                    version.lower(span.id.peer, span.id.seq - 1);
                }
            }
        }
        version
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

/// Records of `ops` for the text `rec` belongs to.
fn like(rec: &CrdtRecord, ops: Vec<TextOp>) -> Vec<CrdtRecord> {
    let CrdtRecord::Text {
        namespace, text_id, ..
    } = rec
    else {
        return Vec::new();
    };
    let record = |op| CrdtRecord::Text {
        namespace: *namespace,
        text_id: *text_id,
        op,
    };
    ops.into_iter().map(record).collect()
}

/// The part of a text record that takes the ids `skip..skip + take`. Others have no parts.
pub(crate) fn text_part(rec: &CrdtRecord, skip: u32, take: u32) -> CrdtRecord {
    let mut part = rec.clone();
    if let CrdtRecord::Text { op, .. } = &mut part {
        *op = op.slice(skip, take);
    }
    part
}

/// Wraps an operation of the text `slot` into the record that is sent.
pub(crate) const fn text_record(slot: Slot, op: TextOp) -> CrdtRecord {
    CrdtRecord::Text {
        namespace: slot.namespace,
        text_id: slot.entity,
        op,
    }
}
