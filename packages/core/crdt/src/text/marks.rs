//! Formatting: overlapping marks of open-ended kinds, the later one of a kind wins.
//!
//! The model is Peritext (Litt, Lim, Kleppmann, van Hardenberg, *Peritext: A CRDT for
//! Collaborative Rich Text Editing*, 2022): a mark is a range between two anchors, never a property
//! of characters, so text typed into it by someone else at the same time is formatted as well.
//! Whether a mark grows when text is typed at its edge is decided once, by its author, through the
//! edge the anchor sticks to; replicas need no table of kinds to agree.

use core::ops::Range;
use std::collections::{BTreeMap, BinaryHeap};

use super::{AnchorSide, TextAnchor, TextSeq};
use crate::hlc::{HlcTimestamp, OpId};
use crate::records::CrdtValue;

/// Which edges of a mark take in text typed exactly there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MarkExpand {
    /// Neither edge: links, comments.
    #[default]
    None,
    /// The end: bold, italic, colors.
    After,
    /// The start.
    Before,
    /// Both edges.
    Both,
}

impl MarkExpand {
    #[inline]
    pub(super) const fn before(self) -> bool {
        matches!(self, Self::Before | Self::Both)
    }

    #[inline]
    pub(super) const fn after(self) -> bool {
        matches!(self, Self::After | Self::Both)
    }
}

/// Application-defined formatting kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MarkKind {
    /// Identifier on the wire.
    pub id: u16,
    /// Growth rule for marks this replica creates.
    pub expand: MarkExpand,
}

impl MarkKind {
    /// Creates a kind.
    #[inline]
    pub const fn new(id: u16, expand: MarkExpand) -> Self {
        Self { id, expand }
    }
}

/// One stored mark operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMark {
    /// Operation id. Its peer is the author.
    pub op: OpId,
    /// Orders marks of the same kind.
    pub timestamp: HlcTimestamp,
    /// Kind identifier.
    pub kind: u16,
    /// Value, or `None` when this mark clears the kind.
    pub value: Option<CrdtValue>,
    /// Start of the range.
    pub start: TextAnchor,
    /// End of the range.
    pub end: TextAnchor,
}

impl TextMark {
    /// Position in the total order of marks; the greatest covering one wins.
    #[inline]
    pub(super) fn priority(&self) -> (HlcTimestamp, OpId) {
        (self.timestamp, self.op)
    }
}

/// Effective formatting of a byte range. Spans of one kind never overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMarkSpan {
    /// Start byte offset.
    pub start: usize,
    /// End byte offset.
    pub end: usize,
    /// Kind identifier.
    pub kind: u16,
    /// Value.
    pub value: CrdtValue,
}

impl TextSeq {
    /// All mark operations in effect, by author and sequence number.
    pub fn marks(&self) -> impl Iterator<Item = &TextMark> {
        self.marks.values().filter(|m| m.active).map(|m| &m.mark)
    }

    /// Effective formatting, ordered by start and kind. Adjacent spans with equal values are
    /// joined.
    pub fn mark_spans(&self) -> Vec<TextMarkSpan> {
        self.mark_spans_in(0..self.len())
    }

    /// Effective formatting inside a byte range, cut at its edges.
    pub fn mark_spans_in(&self, within: Range<usize>) -> Vec<TextMarkSpan> {
        self.mark_spans_with_expand(within)
            .into_iter()
            .map(|(span, _)| span)
            .collect()
    }

    /// Effective formatting inside a byte range together with each winning mark's [`MarkExpand`]
    /// rule, derived directly from the winning [`TextMark`]'s boundary anchors.
    pub fn mark_spans_with_expand(&self, within: Range<usize>) -> Vec<(TextMarkSpan, MarkExpand)> {
        let mut kinds: BTreeMap<u16, Vec<&TextMark>> = BTreeMap::new();
        for mark in self.marks() {
            kinds.entry(mark.kind).or_default().push(mark);
        }
        let mut out: Vec<(TextMarkSpan, MarkExpand)> = Vec::new();
        for (kind, marks) in kinds {
            let first = out.len();
            for (range, mark) in self.winners(within.clone(), marks.into_iter()) {
                let Some(value) = &mark.value else {
                    continue;
                };
                let before = mark.start.is_edge() || mark.start.side == AnchorSide::After;
                let after = mark.end.is_edge() || mark.end.side == AnchorSide::Before;
                let expand = match (before, after) {
                    (false, false) => MarkExpand::None,
                    (true, false) => MarkExpand::Before,
                    (false, true) => MarkExpand::After,
                    (true, true) => MarkExpand::Both,
                };
                match out[first..].last_mut() {
                    Some((last, last_exp))
                        if last.end == range.start
                            && last.value == *value
                            && *last_exp == expand =>
                    {
                        last.end = range.end;
                    }
                    _ => out.push((
                        TextMarkSpan {
                            start: range.start,
                            end: range.end,
                            kind,
                            value: value.clone(),
                        },
                        expand,
                    )),
                }
            }
        }
        out.sort_by_key(|(span, _)| (span.start, span.kind));
        out
    }

    /// Where the formatting `kind` covers characters its author had written before, inside a byte
    /// range. For a kind that says where text comes from: what somebody else typed into the middle
    /// of it is not their text, although it is formatted like it.
    pub fn marks_on_own_text(&self, kind: u16, within: Range<usize>) -> Vec<TextMarkSpan> {
        let marks = self.marks().filter(|mark| mark.kind == kind);
        let covered = self.winners(within, marks);
        let mut out: Vec<TextMarkSpan> = Vec::new();
        let mut runs = self.authored_ranges().peekable();
        for (range, mark) in covered {
            let Some(value) = &mark.value else {
                continue;
            };
            while let Some((run, ids)) = runs.peek() {
                let (start, end) = (run.start.max(range.start), run.end.min(range.end));
                let own = ids.id.peer == mark.op.peer && ids.id.seq < mark.op.seq;
                if start < end && own {
                    match out.last_mut() {
                        Some(last) if last.end == start && last.value == *value => last.end = end,
                        _ => out.push(TextMarkSpan {
                            start,
                            end,
                            kind,
                            value: value.clone(),
                        }),
                    }
                }
                if run.end > range.end {
                    break;
                }
                runs.next();
            }
        }
        out
    }

    /// Splits `range` into maximal pieces with one winning mark. Pieces without a mark are left
    /// out. All `marks` must be of one kind.
    fn winners<'a>(
        &self,
        range: Range<usize>,
        marks: impl Iterator<Item = &'a TextMark>,
    ) -> Placed<'a> {
        sweep(
            marks
                .filter_map(|mark| {
                    let r = self.resolve_range(&mark.start, &mark.end)?;
                    Some((r.start.max(range.start)..r.end.min(range.end), mark))
                })
                .collect(),
        )
    }
}

/// Marks of one kind with the ranges they cover.
type Placed<'a> = Vec<(Range<usize>, &'a TextMark)>;

/// Resolves overlapping marks of one kind: maximal pieces with the mark that wins there.
fn sweep(mut placed: Placed<'_>) -> Placed<'_> {
    placed.retain(|(range, _)| range.start < range.end);
    placed.sort_unstable_by_key(|(range, _)| range.start);
    let mut cuts: Vec<usize> = placed.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();

    let mut out: Placed<'_> = Vec::new();
    let mut open: BinaryHeap<((HlcTimestamp, OpId), usize)> = BinaryHeap::new();
    let mut next = 0usize;
    for cut in cuts.windows(2) {
        while let Some((range, mark)) = placed.get(next)
            && range.start <= cut[0]
        {
            open.push((mark.priority(), next));
            next += 1;
        }
        while let Some(&(_, ix)) = open.peek()
            && placed[ix].0.end <= cut[0]
        {
            open.pop();
        }
        let Some(&(_, ix)) = open.peek() else {
            continue;
        };
        let mark = placed[ix].1;
        match out.last_mut() {
            Some((r, last)) if r.end == cut[0] && last.op == mark.op => r.end = cut[1],
            _ => out.push((cut[0]..cut[1], mark)),
        }
    }
    out
}
