//! Edits by byte offset, as made by the local user.

use core::ops::Range;

use super::op::{DeleteEntry, IdSpan};
use super::order::{RunIx, RunState, key};
use super::{
    DeleteSteps, MarkExpand, MarkKind, TextAnchor, TextChange, TextEdit, TextError, TextInsert,
    TextMark, TextOp, TextSeq, TextSide, TextUndo, id_add,
};
use crate::hlc::{HlcTimestamp, OpId};
use crate::records::CrdtValue;

impl TextSeq {
    /// Inserts `text` at byte `offset`. Its characters take the ids `id`, `id + 1`, ….
    ///
    /// Typing on at the caret extends the current run in place and performs no heap allocation
    /// beyond the growth of the text buffer.
    pub fn insert(&mut self, offset: usize, text: &str, id: OpId) -> Result<TextInsert, TextError> {
        self.check_offset(offset)?;
        if text.is_empty() {
            return Err(TextError::Empty);
        }
        if u32::try_from(text.len()).is_err() {
            return Err(TextError::TooLong);
        }
        let span = IdSpan::new(id, text.chars().count() as u32);
        span.validate()?;
        if self
            .store
            .next_known(id)
            .is_some_and(|next| next < id.seq + u64::from(span.len))
            || self.store.find(id).is_some()
        {
            return Err(TextError::InvalidOp("ids of a local insert are in use"));
        }
        let (parent, side) = self.origin_at(offset);
        self.integrate(span, parent, side, text, RunState::Visible);
        Ok(TextInsert { span, parent, side })
    }

    /// Fugue parent for new text at byte `offset`.
    fn origin_at(&self, offset: usize) -> (Option<OpId>, TextSide) {
        self.origin_after(self.insertion_point(offset))
    }

    /// Character directly in front of text inserted at byte `offset` (`None` = document start).
    fn insertion_point(&self, offset: usize) -> Option<(RunIx, u32)> {
        let mut left: Option<(RunIx, u32)> = None;
        let mut at_end = true;
        if let Some((ix, start)) = self.store.run_ending_at_or_over(offset) {
            let chars = self.chars_in(ix, start, offset - start);
            left = Some((ix, chars - 1));
            at_end = chars == self.store.run(ix).len;
        }
        if at_end && !self.after_anchors.is_empty() {
            left = self.last_closed_tombstone(left.map(|(ix, _)| ix)).or(left);
        }
        left
    }

    /// Fugue parent for new text directly behind the character `left` (`None` = document start).
    pub(super) fn origin_after(&self, left: Option<(RunIx, u32)>) -> (Option<OpId>, TextSide) {
        let Some((ix, off)) = left else {
            return match self.store.first() {
                Some(first) => (Some(self.store.run(first).id), TextSide::Left),
                None => (None, TextSide::Right),
            };
        };
        let run = self.store.run(ix);
        let id = id_add(run.id, off);
        if off + 1 < run.len {
            return (Some(id_add(id, 1)), TextSide::Left);
        }
        if self.store.has_right_run(id)
            && let Some(next) = self.store.next(ix)
        {
            return (Some(self.store.run(next).id), TextSide::Left);
        }
        (Some(id), TextSide::Right)
    }

    /// Last tombstone between the visible run `left` and the next visible one that closes a mark
    /// from behind. New text goes after it: a link whose last character was deleted must not grow
    /// when someone types at its end (Peritext, Litt et al. 2022, section 3.3).
    fn last_closed_tombstone(&self, left: Option<RunIx>) -> Option<(RunIx, u32)> {
        let mut found = None;
        let mut next = self.store.after(left);
        while let Some(ix) = next {
            let run = self.store.run(ix);
            if run.visible() {
                break;
            }
            if let Some((&(_, seq), _)) = self
                .after_anchors
                .range(key(run.id)..=key(run.last_id()))
                .next_back()
            {
                found = Some((ix, (seq - run.id.seq) as u32));
            }
            next = self.store.next(ix);
        }
        found
    }

    /// Deletes the bytes in `range` with operation id `op`.
    pub fn delete(&mut self, range: Range<usize>, op: OpId) -> Result<TextEdit, TextError> {
        self.check_range(&range)?;
        self.delete_spans(self.spans_in(range), op, &mut Vec::new())
    }

    /// Deletes visible characters by id.
    pub(super) fn delete_spans(
        &mut self,
        spans: Vec<IdSpan>,
        op: OpId,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextEdit, TextError> {
        IdSpan::new(op, 1).validate()?;
        let undo = TextUndo::Restore(self.save_text(&spans));
        let entry = DeleteEntry {
            steps: DeleteSteps::Once,
            spans: spans.clone(),
        };
        self.apply_delete(op, entry, changes)?;
        Ok(TextEdit {
            op: TextOp::Delete {
                op,
                steps: DeleteSteps::Once,
                spans,
            },
            undo,
        })
    }

    /// Ids of the visible characters in a non-empty byte range, in document order.
    pub(super) fn spans_in(&self, range: Range<usize>) -> Vec<IdSpan> {
        let mut spans: Vec<IdSpan> = Vec::new();
        let Some((ix, mut start)) = self.store.run_ending_at_or_over(range.start + 1) else {
            return spans;
        };
        let mut next = Some(ix);
        while let Some(ix) = next {
            if start >= range.end {
                break;
            }
            let run = self.store.run(ix);
            let bytes = run.bytes as usize;
            if bytes > 0 {
                let from = self.chars_in(ix, start, range.start.saturating_sub(start));
                let to = self.chars_in(ix, start, bytes.min(range.end - start));
                let id = id_add(run.id, from);
                match spans.last_mut() {
                    Some(last)
                        if last.id.peer == id.peer
                            && last.id.seq + u64::from(last.len) == id.seq
                            && last.len.checked_add(to - from).is_some() =>
                    {
                        last.len += to - from;
                    }
                    _ => spans.push(IdSpan::new(id, to - from)),
                }
            }
            start += bytes;
            next = self.store.next(ix);
        }
        spans
    }

    /// Sets `kind` to `value` in a byte range, or clears it with `None`.
    pub fn mark(
        &mut self,
        range: Range<usize>,
        kind: MarkKind,
        value: Option<CrdtValue>,
        op: OpId,
        timestamp: HlcTimestamp,
    ) -> Result<TextEdit, TextError> {
        self.check_range(&range)?;
        let (start, end) = self.mark_anchors(range.clone(), kind.expand);
        let before = self.save_kind(range, kind.id);
        let op = self.mark_anchored(start, end, kind.id, value, op, timestamp)?;
        Ok(TextEdit {
            undo: TextUndo::Reformat {
                kind: kind.id,
                start,
                end,
                since: (timestamp, op.op_ids().id),
                before,
            },
            op,
        })
    }

    /// Anchors that give a mark on `range` the growth rule `expand`.
    pub(super) fn mark_anchors(
        &self,
        range: Range<usize>,
        expand: MarkExpand,
    ) -> (TextAnchor, TextAnchor) {
        // A growing edge sits where text typed there is inserted, and no further: tombstones
        // behind that point belong to someone else's text, which may come back.
        let start = if expand.before() {
            self.insertion_point(range.start)
                .map_or(TextAnchor::START, |(ix, off)| {
                    TextAnchor::after(id_add(self.store.run(ix).id, off))
                })
        } else {
            self.char_after(range.start)
                .map_or(TextAnchor::START, TextAnchor::before)
        };
        let end = if expand.after() {
            let left = self.insertion_point(range.end);
            match left {
                Some((ix, off)) if off + 1 < self.store.run(ix).len => {
                    TextAnchor::before(id_add(self.store.run(ix).id, off + 1))
                }
                _ => self
                    .store
                    .after(left.map(|(ix, _)| ix))
                    .map_or(TextAnchor::END, |next| {
                        TextAnchor::before(self.store.run(next).id)
                    }),
            }
        } else {
            self.char_before(range.end)
                .map_or(TextAnchor::END, TextAnchor::after)
        };
        (start, end)
    }

    pub(super) fn mark_anchored(
        &mut self,
        start: TextAnchor,
        end: TextAnchor,
        kind: u16,
        value: Option<CrdtValue>,
        op: OpId,
        timestamp: HlcTimestamp,
    ) -> Result<TextOp, TextError> {
        IdSpan::new(op, 1).validate()?;
        if self.marks.contains_key(&key(op)) {
            return Err(TextError::InvalidOp("id of a local mark is in use"));
        }
        self.add_mark(TextMark {
            op,
            timestamp,
            kind,
            value: value.clone(),
            start,
            end,
        });
        Ok(TextOp::Mark {
            op,
            timestamp,
            kind,
            value,
            start,
            end,
        })
    }
}
