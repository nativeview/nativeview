//! A passage as someone saw it, to find out later whether it still says the same.

use core::ops::Range;

use super::{AnchorBias, IdSpan, TextAnchor, TextError, TextSeq};
use crate::records::CrdtValue;

/// What a passage said at one moment: which characters were visible and how they were formatted.
///
/// This is the base of an edit that replaces text as a whole. A version vector would not do: it
/// says what has arrived, not what was visible. An operation that waits, a refused one, and a
/// delete that was taken back all make the two differ.
///
/// Costs one entry per run of characters, not the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPassage {
    /// Start of the passage.
    pub start: TextAnchor,
    /// End of the passage.
    pub end: TextAnchor,
    /// Visible characters in document order.
    pub chars: Vec<IdSpan>,
    /// Effective formatting: kind, value, and the characters that have it.
    pub formats: Vec<(u16, CrdtValue, Vec<IdSpan>)>,
    /// Characters right before and right behind it, as anchors.
    pub neighbors: (TextAnchor, TextAnchor),
}

/// What became of a [`TextPassage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassageState {
    /// It says the same, between the same neighbors.
    Same,
    /// It says the same, but what stands directly next to it is new or gone. That can change what
    /// it means: "14" with a "0" typed behind it is no longer "14". Whoever replaces the passage
    /// has to treat this like [`Self::Changed`].
    EdgeChanged,
    /// Its characters or their formatting are different.
    Changed,
}

impl TextSeq {
    /// Describes the passage at a byte range as it is now.
    ///
    /// Text typed directly outside does not belong to it, but changes its neighbors. An empty range stands for the place
    /// between its neighbours: text typed exactly there does.
    pub fn passage(&self, range: Range<usize>) -> Result<TextPassage, TextError> {
        let (start, end) = if range.is_empty() {
            (AnchorBias::Left, AnchorBias::Right)
        } else {
            (AnchorBias::Right, AnchorBias::Left)
        };
        let (start, end) = (
            self.anchor(range.start, start)?,
            self.anchor(range.end, end)?,
        );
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
            Some(now) if now.chars == passage.chars && now.formats == passage.formats => {
                PassageState::EdgeChanged
            }
            _ => PassageState::Changed,
        }
    }

    fn describe(&self, start: TextAnchor, end: TextAnchor, range: Range<usize>) -> TextPassage {
        let chars_in = |range: Range<usize>| {
            if range.is_empty() {
                Vec::new()
            } else {
                self.spans_in(range)
            }
        };
        let formats = self.mark_spans_in(range.clone()).into_iter();
        let before = self.char_before(range.start);
        let after = self.char_after(range.end);
        TextPassage {
            start,
            end,
            neighbors: (
                before.map_or(TextAnchor::START, TextAnchor::after),
                after.map_or(TextAnchor::END, TextAnchor::before),
            ),
            chars: chars_in(range),
            formats: formats
                .map(|m| (m.kind, m.value, chars_in(m.start..m.end)))
                .collect(),
        }
    }
}
