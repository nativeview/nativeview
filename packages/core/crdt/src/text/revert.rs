//! Bringing back deleted text and earlier formatting for [`TextSeq::revert`].

use core::ops::Range;
use std::collections::{BTreeMap, BTreeSet};

use super::history::{Ids, RestoredText};
use super::marks::sweep;
use super::op::push_splice;
use super::order::{RunIx, RunState};
use super::{
    AnchorSide, IdSpan, MarkExpand, MarkKind, TextAnchor, TextChange, TextError, TextInsert,
    TextMark, TextSeq, TextStep, TextUndo, id_add,
};
use crate::hlc::{HlcTimestamp, OpId};
use crate::records::CrdtValue;

/// Formatting of some characters at the moment they were deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFormat {
    /// Kind identifier.
    pub kind: u16,
    /// Characters of the deleted span.
    pub chars: Range<u32>,
    /// Value; `None` when the kind had been cleared.
    pub value: Option<CrdtValue>,
    /// Order of the mark that set it. A later mark of someone else wins.
    pub priority: (HlcTimestamp, OpId),
    /// Whether text typed at the end was formatted as well.
    pub grows: bool,
}

/// Known part of a span: ids, state, and place in the visible text.
pub(super) struct Piece {
    run: RunIx,
    pub(super) span: IdSpan,
    pub(super) state: RunState,
    pub(super) bytes: Range<usize>,
}

impl TextSeq {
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
                run: ix,
                span: IdSpan::new(cur, n),
                state: run.state,
                bytes: start + self.char_bytes(ix, start, at)
                    ..start + self.char_bytes(ix, start, at + n),
            });
            off += n;
        }
    }

    /// Values of `kind` in a visible range, for [`TextUndo::Reformat`].
    pub(super) fn save_kind(
        &self,
        range: Range<usize>,
        kind: u16,
    ) -> Vec<(IdSpan, Option<CrdtValue>)> {
        let mut out = Vec::new();
        let mut save = |range: Range<usize>, value: Option<&CrdtValue>| {
            if !range.is_empty() {
                let spans = self.spans_in(range);
                out.extend(spans.into_iter().map(|span| (span, value.cloned())));
            }
        };
        let mut at = range.start;
        for (piece, mark) in self.winners(range.clone(), self.marks_of(kind)) {
            save(at..piece.start, None);
            at = piece.end;
            save(piece, mark.value.as_ref());
        }
        save(at..range.end, None);
        out
    }

    /// Text and formatting of visible characters, for [`TextUndo::Restore`].
    pub(super) fn save_text(&self, spans: &[IdSpan]) -> Vec<RestoredText> {
        let mut kinds: BTreeMap<u16, Vec<&TextMark>> = BTreeMap::new();
        for mark in self.marks() {
            kinds.entry(mark.kind).or_default().push(mark);
        }
        spans
            .iter()
            .map(|&span| {
                let mut text = String::new();
                self.for_each_piece(span, |piece| text.push_str(&self.text[piece.bytes]));
                let formats = kinds
                    .iter()
                    .flat_map(|(&kind, marks)| {
                        self.winners_on(span, marks.iter().copied())
                            .into_iter()
                            .map(move |(chars, mark)| SavedFormat {
                                kind,
                                chars: chars.start as u32..chars.end as u32,
                                value: mark.value.clone(),
                                priority: mark.priority(),
                                grows: mark.grows_at_end(),
                            })
                    })
                    .collect();
                RestoredText {
                    span,
                    text,
                    formats,
                }
            })
            .collect()
    }

    fn marks_of(&self, kind: u16) -> impl Iterator<Item = &TextMark> {
        self.marks().filter(move |m| m.kind == kind)
    }

    /// Winning marks on the characters of `span`, by their position in it.
    fn winners_on<'a>(
        &self,
        span: IdSpan,
        marks: impl Iterator<Item = &'a TextMark>,
    ) -> Vec<(Range<usize>, &'a TextMark)> {
        sweep(
            marks
                .filter_map(|m| Some((self.covered(span, m)?, m)))
                .collect(),
        )
    }

    pub(super) fn restore(
        &mut self,
        saved: &RestoredText,
        ids: &mut Ids,
        timestamp: HlcTimestamp,
        steps: &mut Vec<TextStep>,
        changes: &mut Vec<TextChange>,
    ) -> Result<(), TextError> {
        // Neighbouring tombstones come back as one insert. Anything in between splits it, other
        // tombstones too: their text may return as well and belongs there.
        let mut chunks: Vec<(IdSpan, RunIx)> = Vec::new();
        self.for_each_piece(saved.span, |piece| {
            if piece.state != RunState::Deleted {
                return;
            }
            match chunks.last_mut() {
                Some((last, run))
                    if last.id.seq + u64::from(last.len) == piece.span.id.seq
                        && self.store.next(*run) == Some(piece.run) =>
                {
                    last.len += piece.span.len;
                    *run = piece.run;
                }
                _ => chunks.push((piece.span, piece.run)),
            }
        });
        for (old, _) in chunks {
            let skip = (old.id.seq - saved.span.id.seq) as u32;
            let text: String = saved
                .text
                .chars()
                .skip(skip as usize)
                .take(old.len as usize)
                .collect();
            if text.is_empty() {
                continue;
            }
            let new = IdSpan::new(ids.take(old.len), old.len);
            let (parent, side) = self.origin_after(self.store.find(old.id));
            let at = self.integrate(new, parent, side, &text, RunState::Visible);
            push_splice(changes, at, 0, text.len());
            steps.push(TextStep {
                op: TextInsert {
                    span: new,
                    parent,
                    side,
                }
                .into_op(text),
                undo: Some(TextUndo::Remove(vec![new])),
                moved: Some((old, new.id)),
            });
            self.restore_formats(saved, skip, old, new, ids, timestamp, steps, changes)?;
        }
        Ok(())
    }

    /// Gives the text `new`, which stands for `old`, the formatting it had.
    #[allow(clippy::too_many_arguments)]
    fn restore_formats(
        &mut self,
        saved: &RestoredText,
        skip: u32,
        old: IdSpan,
        new: IdSpan,
        ids: &mut Ids,
        timestamp: HlcTimestamp,
        steps: &mut Vec<TextStep>,
        changes: &mut Vec<TextChange>,
    ) -> Result<(), TextError> {
        let kinds: BTreeSet<u16> = self.marks().map(|m| m.kind).collect();
        for kind in kinds {
            let have = self.winners_on(new, self.marks_of(kind));
            let foreign = self.winners_on(
                old,
                self.marks_of(kind).filter(|m| m.op.peer != new.id.peer),
            );
            let saved: Vec<(Range<usize>, &SavedFormat)> = saved
                .formats
                .iter()
                .filter(|f| f.kind == kind)
                .map(|f| {
                    let at = |c: u32| c.saturating_sub(skip).min(old.len) as usize;
                    (at(f.chars.start)..at(f.chars.end), f)
                })
                .collect();
            let mut cuts = Cuts::new(0..new.len as usize);
            cuts.add(&have);
            cuts.add(&foreign);
            cuts.add(&saved);
            let mut todo: Vec<(Range<usize>, Option<CrdtValue>, bool)> = Vec::new();
            for piece in cuts.pieces() {
                let saved = at(&saved, piece.start);
                let foreign = at(&foreign, piece.start)
                    .filter(|m| saved.is_none_or(|s| m.priority() > s.priority));
                let (value, grows) = match (foreign, saved) {
                    (Some(m), _) => (m.value.clone(), m.grows_at_end()),
                    (None, Some(s)) => (s.value.clone(), s.grows),
                    (None, None) => (None, false),
                };
                if value != at(&have, piece.start).and_then(|m| m.value.clone()) {
                    todo.push((piece, value, grows));
                }
            }
            for (piece, value, grows) in todo {
                let first = id_add(new.id, piece.start as u32);
                let last = id_add(new.id, piece.end as u32 - 1);
                let expand = if grows {
                    MarkExpand::After
                } else {
                    MarkExpand::None
                };
                if let Some(range) =
                    self.resolve_range(&TextAnchor::before(first), &TextAnchor::after(last))
                {
                    changes.push(TextChange::Format {
                        start: range.start,
                        end: range.end,
                    });
                    let kind = MarkKind::new(kind, expand);
                    let edit = self.mark(range, kind, value, ids.take(1), timestamp)?;
                    steps.push(TextStep {
                        op: edit.op,
                        undo: None,
                        moved: None,
                    });
                }
            }
        }
        Ok(())
    }

    /// Gives a range the values in `before`, except where a mark someone else made after `since`
    /// decides what it looks like now.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reformat(
        &mut self,
        kind: u16,
        (start, end): (TextAnchor, TextAnchor),
        since: (HlcTimestamp, OpId),
        before: &[(IdSpan, Option<CrdtValue>)],
        ids: &mut Ids,
        timestamp: HlcTimestamp,
        changes: &mut Vec<TextChange>,
    ) -> Result<Vec<TextStep>, TextError> {
        let Some(range) = self.resolve_range(&start, &end).filter(|r| !r.is_empty()) else {
            return Ok(Vec::new());
        };
        let me = ids.next_peer();
        let mine = |m: &TextMark| m.op.peer == me && m.priority() >= since;
        let now = self.winners(range.clone(), self.marks_of(kind));
        // Text that was typed into the mark later has no value from before.
        let below = self.winners(range.clone(), self.marks_of(kind).filter(|m| !mine(m)));
        let mut known: Vec<(Range<usize>, &Option<CrdtValue>)> = Vec::new();
        for (span, value) in before {
            self.for_each_piece(*span, |piece| {
                if !piece.bytes.is_empty() {
                    known.push((piece.bytes, value));
                }
            });
        }
        known.sort_unstable_by_key(|(r, _)| r.start);
        let mut cuts = Cuts::new(range.clone());
        cuts.add(&now);
        cuts.add(&below);
        cuts.add(&known);

        let mut todo: Vec<(Range<usize>, Option<CrdtValue>)> = Vec::new();
        for piece in cuts.pieces() {
            let current = at(&now, piece.start);
            let theirs = current.is_some_and(|m| !mine(m) && m.priority() >= since);
            let value = match at(&known, piece.start) {
                _ if theirs => continue,
                Some(value) => value.clone(),
                None if current.is_some_and(mine) => {
                    at(&below, piece.start).and_then(|m| m.value.clone())
                }
                None => continue,
            };
            if value == current.and_then(|m| m.value.clone()) {
                continue;
            }
            match todo.last_mut() {
                Some((last, v)) if last.end == piece.start && *v == value => last.end = piece.end,
                _ => todo.push((piece, value)),
            }
        }

        let mut now = Some(self.save_kind(range.clone(), kind));
        let mut steps: Vec<TextStep> = Vec::with_capacity(todo.len());
        for (piece, value) in todo {
            changes.push(TextChange::Format {
                start: piece.start,
                end: piece.end,
            });
            // At its edges the range keeps the growth rule of the mark it reverts.
            let (mut from, mut to) = self.mark_anchors(piece.clone(), MarkExpand::None);
            if piece.start == range.start {
                from = start;
            }
            if piece.end == range.end {
                to = end;
            }
            let op = self.mark_anchored(from, to, kind, value, ids.take(1), timestamp)?;
            // All pieces are one step for the user: the first one carries the way back.
            let undo = now.take().map(|before| TextUndo::Reformat {
                kind,
                start,
                end,
                since: (timestamp, op.op_ids().id),
                before,
            });
            steps.push(TextStep {
                op,
                undo,
                moved: None,
            });
        }
        Ok(steps)
    }
}

impl TextMark {
    fn grows_at_end(&self) -> bool {
        self.end.side == AnchorSide::Before || self.end == TextAnchor::END
    }
}

/// Common refinement of several lists of ranges.
struct Cuts(BTreeSet<usize>, Range<usize>);

impl Cuts {
    fn new(range: Range<usize>) -> Self {
        Self([range.start, range.end].into(), range)
    }

    fn add<T>(&mut self, ranges: &[(Range<usize>, T)]) {
        let all = &self.1;
        self.0.extend(
            ranges
                .iter()
                .flat_map(|(r, _)| [r.start, r.end])
                .filter(|at| all.contains(at)),
        );
    }

    fn pieces(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.0
            .iter()
            .zip(self.0.iter().skip(1))
            .map(|(&a, &b)| a..b)
    }
}

/// Entry of sorted, disjoint `ranges` that holds `pos`.
fn at<T: Copy>(ranges: &[(Range<usize>, T)], pos: usize) -> Option<T> {
    let ix = ranges.partition_point(|(r, _)| r.end <= pos);
    ranges
        .get(ix)
        .filter(|(r, _)| r.start <= pos)
        .map(|&(_, value)| value)
}
