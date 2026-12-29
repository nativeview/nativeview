//! A passage as someone saw it, to find out later whether it still says the same.

use core::ops::Range;

use super::{AnchorBias, IdSpan, TextAnchor, TextError, TextSeq};
use crate::records::CrdtValue;

/// What a passage said at one moment: its outer edges, its visible characters, and the local
/// formatting (marks that begin or end inside/at the place rather than crossing both edges).
///
/// This is the base of an edit that replaces text as a whole. A version vector would not do: it
/// says what has arrived, not what was visible. An operation that waits, a refused one, and a
/// delete that was taken back all make the two differ.
///
/// Costs one entry per run of characters, not the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPassage {
    /// Outer start edge: behind the character before the passage, or [`TextAnchor::START`].
    pub start: TextAnchor,
    /// Outer end edge: in front of the character behind the passage, or [`TextAnchor::END`].
    pub end: TextAnchor,
    /// Visible characters in document order.
    pub chars: Vec<IdSpan>,
    /// Effective local formatting (from marks that do not strictly cross both edges):
    /// kind, value (`None` when locally cleared over an enclosing mark), and characters.
    pub formats: Vec<(u16, Option<CrdtValue>, Vec<IdSpan>)>,
}

/// What became of a [`TextPassage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassageState {
    /// It says the same.
    Same,
    /// Characters, deletes, or formatting beginning or ending in the place changed.
    Changed,
}

impl TextSeq {
    /// Describes the passage at a byte range as it is now.
    ///
    /// Uses outer-edge anchors (`AnchorBias::Left` at `start`, `AnchorBias::Right` at `end`) so
    /// typing directly next to the passage enters it (a change), whereas deleting or replacing a
    /// neighboring word outside does not change it. Formatting that reaches strictly beyond both
    /// edges covers the place from outside and is not a local change; formatting or a comment that
    /// begins or ends in the place is.
    pub fn passage(&self, range: Range<usize>) -> Result<TextPassage, TextError> {
        if range.start > range.end {
            return Err(TextError::InvalidOp("passage range start exceeds end"));
        }
        let start = self.anchor(range.start, AnchorBias::Left)?;
        let end = self.anchor(range.end, AnchorBias::Right)?;
        Ok(self.describe(start, end, range))
    }

    /// Describes what is between two anchors now. `None` while an anchor is unknown here.
    pub fn passage_between(&self, start: TextAnchor, end: TextAnchor) -> Option<TextPassage> {
        let range = self.resolve_range(&start, &end)?;
        Some(self.describe(start, end, range))
    }

    /// Whether `passage` still says what it said, whatever happened in between.
    pub fn passage_state(&self, passage: &TextPassage) -> PassageState {
        match self.passage_between(passage.start, passage.end) {
            Some(now) if now == *passage => PassageState::Same,
            _ => PassageState::Changed,
        }
    }

    fn describe(&self, start: TextAnchor, end: TextAnchor, range: Range<usize>) -> TextPassage {
        let chars_in = |r: Range<usize>| {
            if r.is_empty() {
                Vec::new()
            } else {
                self.spans_in(r)
            }
        };
        if self.marks.is_empty() {
            return TextPassage {
                start,
                end,
                chars: chars_in(range),
                formats: Vec::new(),
            };
        }
        let ps = self.anchor_position(&start);
        let pe = self.anchor_position(&end);
        let mut crossing_some: Vec<u16> = Vec::new();
        if let (Some(ps), Some(pe)) = (ps, pe) {
            for mark in self.marks() {
                if mark.value.is_some()
                    && let (Some(ms), Some(me)) = (
                        self.anchor_position(&mark.start),
                        self.anchor_position(&mark.end),
                    )
                    && ms < ps
                    && me > pe
                    && !crossing_some.contains(&mark.kind)
                {
                    crossing_some.push(mark.kind);
                }
            }
        }
        let mut formats: Vec<(u16, Option<CrdtValue>, Vec<IdSpan>)> = Vec::new();
        for (kind, sub, mark) in self.all_winners(range.clone()) {
            let crosses_both = match (
                ps,
                pe,
                self.anchor_position(&mark.start),
                self.anchor_position(&mark.end),
            ) {
                (Some(ps), Some(pe), Some(ms), Some(me)) => ms < ps && me > pe,
                _ => false,
            };
            if crosses_both || (mark.value.is_none() && !crossing_some.contains(&kind)) {
                continue;
            }
            let spans = chars_in(sub);
            if spans.is_empty() {
                continue;
            }
            if let Some((last_kind, last_val, last_spans)) = formats.last_mut()
                && *last_kind == kind
                && *last_val == mark.value
            {
                for span in spans {
                    super::push_span(last_spans, span);
                }
            } else {
                formats.push((kind, mark.value.clone(), spans));
            }
        }
        TextPassage {
            start,
            end,
            chars: chars_in(range),
            formats,
        }
    }
}
