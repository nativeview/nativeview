//! Edits by byte offset, as made by the local user.

use core::ops::Range;

use super::op::IdSpan;
use super::order::{RunBody, RunIx, RunState, key};
use super::switch::DeleteEntry;
use super::{
    DeleteSteps, MarkExpand, MarkKind, TextAnchor, TextApply, TextChange, TextError, TextInsert,
    TextMark, TextOp, TextSeq, TextSide, id_add,
};
use crate::hlc::{HlcTimestamp, OpId};
use crate::records::CrdtValue;
use crate::says::Effects;

/// Known part of a span: ids, state, and place in the visible text.
pub(super) struct Piece {
    pub(super) span: IdSpan,
    pub(super) state: RunState,
    pub(super) bytes: Range<usize>,
}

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
        let (parent, side) = self.origin_after(self.insertion_point(offset));
        self.integrate(span, parent, side, text, RunState::new(RunBody::Text));
        self.typed_end = Some(span.last());
        Ok(TextInsert { span, parent, side })
    }

    /// Character directly in front of text inserted at byte `offset` (`None` = document start).
    fn insertion_point(&self, offset: usize) -> Option<(RunIx, u32)> {
        let mut left: Option<(RunIx, u32)> = None;
        let mut at_end = true;
        if let Some((ix, start)) = self.store.run_ending_at_or_over(offset) {
            let chars = self.chars_in(ix, start, offset - start);
            let run = self.store.run(ix);
            left = Some((ix, chars - 1));
            at_end = chars == run.len;
            // Typing on: the character before found the right place, and searching again would cost
            // every keystroke a walk over all deleted text behind it.
            if self.typed_end == Some(id_add(run.id, chars - 1)) {
                return left;
            }
        }
        if at_end && !self.after_anchors.is_empty() {
            left = self.last_closed_tombstone(left.map(|(ix, _)| ix)).or(left);
        }
        left
    }

    /// Fugue parent for new text directly behind the character `left` (`None` = document start).
    fn origin_after(&self, left: Option<(RunIx, u32)>) -> (Option<OpId>, TextSide) {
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
    pub fn delete(&mut self, range: Range<usize>, op: OpId) -> Result<TextOp, TextError> {
        self.check_range(&range)?;
        self.delete_spans(self.spans_in(range), op, &mut Vec::new())
    }

    /// Deletes the bytes in `range` with operation id `op`, respecting `effects`.
    #[doc(hidden)]
    pub fn delete_in(
        &mut self,
        range: Range<usize>,
        op: OpId,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextOp, TextError> {
        self.check_range(&range)?;
        self.delete_spans_in(self.spans_in(range), op, effects, changes)
    }

    /// Deletes visible characters by id.
    pub(super) fn delete_spans(
        &mut self,
        spans: Vec<IdSpan>,
        op: OpId,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextOp, TextError> {
        self.delete_spans_in(spans, op, Effects::default(), changes)
    }

    /// Deletes visible characters by id in a document with statements/proposed units.
    pub(super) fn delete_spans_in(
        &mut self,
        spans: Vec<IdSpan>,
        op: OpId,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextOp, TextError> {
        IdSpan::new(op, 1).validate()?;
        self.typed_end = None;
        let entry = DeleteEntry::new(DeleteSteps::Once, spans.clone());
        if self.apply_delete(op, &entry, effects, changes) == TextApply::Known {
            return Err(TextError::InvalidOp("id of a local delete is in use"));
        }
        Ok(TextOp::Delete {
            op,
            steps: DeleteSteps::Once,
            spans,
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
    ) -> Result<TextOp, TextError> {
        self.mark_in(range, kind, value, op, timestamp, Effects::default())
    }

    /// Sets `kind` to `value` in a byte range, respecting statements/proposed units in `effects`.
    #[doc(hidden)]
    pub fn mark_in(
        &mut self,
        range: Range<usize>,
        kind: MarkKind,
        value: Option<CrdtValue>,
        op: OpId,
        timestamp: HlcTimestamp,
        effects: Effects<'_>,
    ) -> Result<TextOp, TextError> {
        self.check_range(&range)?;
        IdSpan::new(op, 1).validate()?;
        if self.marks.contains_key(&key(op)) {
            return Err(TextError::InvalidOp("id of a local mark is in use"));
        }
        let (start, end) = self.mark_anchors(range, kind.expand);
        let active = effects.is_on(op);
        self.add_mark(
            TextMark {
                op,
                timestamp,
                kind: kind.id,
                value: value.clone(),
                start,
                end,
            },
            active,
        );
        Ok(TextOp::Mark {
            op,
            timestamp,
            kind: kind.id,
            value,
            start,
            end,
        })
    }

    /// Anchors that give a mark on `range` the growth rule `expand`.
    fn mark_anchors(&self, range: Range<usize>, expand: MarkExpand) -> (TextAnchor, TextAnchor) {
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

    /// Visits the known parts of `span` in order.
    pub(super) fn for_each_piece(&self, span: IdSpan, mut f: impl FnMut(Piece)) {
        let mut off = 0u32;
        while off < span.len {
            let cur = id_add(span.id, off);
            let Some((ix, at)) = self.store.find(cur) else {
                match self.store.next_known(cur) {
                    Some(next) if next - span.id.seq < u64::from(span.len) => {
                        off = (next - span.id.seq) as u32;
                        continue;
                    }
                    _ => return,
                }
            };
            let run = self.store.run(ix);
            let n = (run.len - at).min(span.len - off);
            let start = self.store.start_byte(ix);
            f(Piece {
                span: IdSpan::new(cur, n),
                state: run.state,
                bytes: start + self.char_bytes(ix, start, at)
                    ..start + self.char_bytes(ix, start, at + n),
            });
            off += n;
        }
    }
}
