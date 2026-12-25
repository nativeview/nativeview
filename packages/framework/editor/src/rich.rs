//! Text with formatting, on its way into a document.

use core::ops::Range;

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::MarkKind;
use nativeview_sync::{StateKey, TextCommand};

use crate::error::EditorError;
use crate::steps::{clean, insert_raw};
use crate::transaction::Transaction;

/// Text to put into a block, with formatting. A paragraph separator in it becomes a line break: it
/// would split the block.
///
/// Where text comes from is formatting, too. A program marks what it writes with a kind of its own
/// ([`nativeview_crdt::text::MarkExpand::None`]), and [`crate::Block::marked`] finds the characters
/// that are still its words.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RichText {
    pub(crate) text: String,
    pub(crate) marks: Vec<(Range<usize>, MarkKind, CrdtValue)>,
}

impl RichText {
    /// Text without formatting.
    pub fn new(text: &str) -> Self {
        Self {
            text: clean(text).into_owned(),
            marks: Vec::new(),
        }
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Its formatting: byte ranges of [`Self::as_str`], in no order. They may cross.
    pub fn marks(&self) -> impl Iterator<Item = (Range<usize>, MarkKind, &CrdtValue)> {
        let marks = self.marks.iter();
        marks.map(|(range, kind, value)| (range.clone(), *kind, value))
    }

    /// Formats a byte range of [`Self::as_str`]. It is cut to the text and to whole characters.
    #[must_use]
    pub fn with_mark(mut self, range: Range<usize>, kind: MarkKind, value: CrdtValue) -> Self {
        let start = self.text.floor_char_boundary(range.start);
        let end = self.text.floor_char_boundary(range.end);
        if start < end {
            self.marks.push((start..end, kind, value));
        }
        self
    }

    /// Formats all of it.
    #[must_use]
    pub fn with_mark_everywhere(self, kind: MarkKind, value: CrdtValue) -> Self {
        let all = 0..self.text.len();
        self.with_mark(all, kind, value)
    }

    /// Writes it into the text `key`.
    pub(crate) fn write(
        &self,
        tx: &mut Transaction<'_>,
        key: StateKey,
        at: usize,
    ) -> Result<(), EditorError> {
        insert_raw(tx, key, at, &self.text)?;
        for (range, kind, value) in &self.marks {
            let command = TextCommand::Mark {
                range: at + range.start..at + range.end,
                kind: *kind,
                value: Some(value.clone()),
            };
            tx.text(key, &command)?;
        }
        Ok(())
    }
}

impl From<&str> for RichText {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl From<&Self> for RichText {
    fn from(text: &Self) -> Self {
        text.clone()
    }
}
