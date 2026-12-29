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
    /// of it is not their text, and a mark of an origin kind set on foreign characters has no
    /// effect while clearing it (`None`) does.
    pub fn marks_on_own_text(&self, kind: u16, within: Range<usize>) -> Vec<TextMarkSpan> {
        let placed: Vec<(Range<usize>, &TextMark)> = self
            .marks()
            .filter(|mark| mark.kind == kind)
            .filter_map(|mark| {
                let r = self.resolve_range(&mark.start, &mark.end)?;
                let clamped = r.start.max(within.start)..r.end.min(within.end);
                (clamped.start < clamped.end).then_some((clamped, mark))
            })
            .collect();
        if placed.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<TextMarkSpan> = Vec::new();
        for (run_range, ids) in self.authored_ranges() {
            if run_range.end <= within.start {
                continue;
            }
            if run_range.start >= within.end {
                break;
            }
            let slice = run_range.start.max(within.start)..run_range.end.min(within.end);
            let eligible: Placed<'_> = placed
                .iter()
                .filter(|(mr, mark)| {
                    mr.start < slice.end
                        && mr.end > slice.start
                        && (mark.value.is_none()
                            || (mark.op.peer == ids.id.peer && ids.last().seq < mark.op.seq))
                })
                .map(|(mr, mark)| (mr.start.max(slice.start)..mr.end.min(slice.end), *mark))
                .collect();
            for (range, mark) in sweep(eligible) {
                let Some(value) = &mark.value else {
                    continue;
                };
                match out.last_mut() {
                    Some(last) if last.end == range.start && last.value == *value => {
                        last.end = range.end;
                    }
                    _ => out.push(TextMarkSpan {
                        start: range.start,
                        end: range.end,
                        kind,
                        value: value.clone(),
                    }),
                }
            }
        }
        out
    }

    /// Active marks that strictly reach beyond `[start, end]` on both sides (crossing the place).
    pub fn marks_crossing(&self, start: &TextAnchor, end: &TextAnchor) -> Vec<&TextMark> {
        let (Some(ps), Some(pe)) = (self.anchor_position(start), self.anchor_position(end)) else {
            return Vec::new();
        };
        self.marks()
            .filter(|mark| {
                let (Some(ms), Some(me)) = (
                    self.anchor_position(&mark.start),
                    self.anchor_position(&mark.end),
                ) else {
                    return false;
                };
                ms < ps && me > pe
            })
            .collect()
    }

    /// Active mark operation ids that begin or end inside/at `[start, end]` (touching the place
    /// without reaching strictly beyond both sides), sorted in ascending order.
    pub fn local_mark_ops(&self, start: &TextAnchor, end: &TextAnchor) -> Vec<OpId> {
        let (Some(ps), Some(pe)) = (self.anchor_position(start), self.anchor_position(end)) else {
            return Vec::new();
        };
        let mut out: Vec<OpId> = self
            .marks()
            .filter(|mark| {
                let (Some(ms), Some(me)) = (
                    self.anchor_position(&mark.start),
                    self.anchor_position(&mark.end),
                ) else {
                    return false;
                };
                if ms >= me || me <= ps || ms >= pe {
                    return false;
                }
                !(ms < ps && me > pe)
            })
            .map(|mark| mark.op)
            .collect();
        out.sort_unstable();
        out
    }

    /// Effective formatting inside `within`, combining this text's marks with `extra` enclosing
    /// marks (treated as spanning all of `within` with their original `(timestamp, op)` priority).
    pub fn mark_spans_with_extra(
        &self,
        within: Range<usize>,
        extra: &[&TextMark],
    ) -> Vec<TextMarkSpan> {
        if extra.is_empty() {
            return self.mark_spans_in(within);
        }
        let mut kinds: BTreeMap<u16, Vec<(Range<usize>, &TextMark)>> = BTreeMap::new();
        for mark in self.marks() {
            if let Some(r) = self.resolve_range(&mark.start, &mark.end) {
                let clamped = r.start.max(within.start)..r.end.min(within.end);
                if clamped.start < clamped.end {
                    kinds.entry(mark.kind).or_default().push((clamped, mark));
                }
            }
        }
        if within.start < within.end {
            for &mark in extra {
                kinds
                    .entry(mark.kind)
                    .or_default()
                    .push((within.clone(), mark));
            }
        }
        collect_swept_spans(kinds)
    }

    /// Effective formatting over `chars` (visible or deleted), in byte offsets of `text_of(chars)`,
    /// combined with any `extra` enclosing marks.
    pub fn mark_spans_of_chars(
        &self,
        chars: &[super::IdSpan],
        extra: &[&TextMark],
    ) -> Vec<TextMarkSpan> {
        let mut units: Vec<(super::TextPosition, Range<usize>)> = Vec::new();
        let mut byte_at = 0usize;
        for &span in chars {
            self.for_each_piece(span, |piece| {
                let text = self.text_of(&[piece.span]);
                if text.is_empty() {
                    return;
                }
                for (char_ix, (local_byte, ch)) in text.char_indices().enumerate() {
                    let id = super::id_add(piece.span.id, char_ix as u32);
                    if let Some(pos) = self.position(id) {
                        let start = byte_at + local_byte;
                        units.push((pos, start..start + ch.len_utf8()));
                    }
                }
                byte_at += text.len();
            });
        }
        if byte_at == 0 {
            return Vec::new();
        }
        let mut kinds: BTreeMap<u16, Vec<(Range<usize>, &TextMark)>> = BTreeMap::new();
        for mark in self.marks() {
            let (Some(ms), Some(me)) = (
                self.anchor_position(&mark.start),
                self.anchor_position(&mark.end),
            ) else {
                continue;
            };
            if ms >= me {
                continue;
            }
            let mut active: Option<Range<usize>> = None;
            for (pos, bytes) in &units {
                if ms <= *pos && *pos < me {
                    match &mut active {
                        Some(r) if r.end == bytes.start => r.end = bytes.end,
                        Some(r) => {
                            kinds.entry(mark.kind).or_default().push((r.clone(), mark));
                            active = Some(bytes.clone());
                        }
                        None => active = Some(bytes.clone()),
                    }
                } else if let Some(r) = active.take() {
                    kinds.entry(mark.kind).or_default().push((r, mark));
                }
            }
            if let Some(r) = active {
                kinds.entry(mark.kind).or_default().push((r, mark));
            }
        }
        for &mark in extra {
            kinds.entry(mark.kind).or_default().push((0..byte_at, mark));
        }
        collect_swept_spans(kinds)
    }

    /// Compares visible text, formatting, and non-expanding (origin) mark authorship so two
    /// rewrites count as identical only when their words, formatting, and origin match.
    pub fn same_appearance(&self, other: &Self) -> bool {
        if self.as_str() != other.as_str() {
            return false;
        }
        let profile = |seq: &Self| {
            let spans = seq.mark_spans_with_expand(0..seq.len());
            let mut out = Vec::with_capacity(spans.len());
            for (span, expand) in spans {
                let own_ranges = if expand == MarkExpand::None {
                    seq.marks_on_own_text(span.kind, span.start..span.end)
                } else {
                    Vec::new()
                };
                out.push((span, own_ranges));
            }
            out
        };
        profile(self) == profile(other)
    }

    /// Winning marks of every kind inside `within`, ordered by kind and start.
    pub(super) fn all_winners(&self, within: Range<usize>) -> Vec<(u16, Range<usize>, &TextMark)> {
        let mut kinds: BTreeMap<u16, Vec<&TextMark>> = BTreeMap::new();
        for mark in self.marks() {
            kinds.entry(mark.kind).or_default().push(mark);
        }
        let mut out = Vec::new();
        for (kind, marks) in kinds {
            for (range, mark) in self.winners(within.clone(), marks.into_iter()) {
                out.push((kind, range, mark));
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

fn collect_swept_spans(kinds: BTreeMap<u16, Placed<'_>>) -> Vec<TextMarkSpan> {
    let mut out: Vec<TextMarkSpan> = Vec::new();
    for (kind, placed) in kinds {
        let first = out.len();
        for (range, mark) in sweep(placed) {
            let Some(value) = &mark.value else {
                continue;
            };
            match out[first..].last_mut() {
                Some(last) if last.end == range.start && last.value == *value => {
                    last.end = range.end;
                }
                _ => out.push(TextMarkSpan {
                    start: range.start,
                    end: range.end,
                    kind,
                    value: value.clone(),
                }),
            }
        }
    }
    out.sort_by_key(|span| (span.start, span.kind));
    out
}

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
