//! Bounded linear Undo / Redo history ([`MarkdownEditorHistory`]) for
//! [`super::MarkdownInput`], with typing-run coalescing.

use nativeview_text_input::TextSelection;

use super::edit::{MarkdownEdit, to_u32};

/// Default maximum Undo/Redo snapshots retained by [`MarkdownEditorHistory`].
pub const DEFAULT_MAX_HISTORY: usize = 128;

/// How an edit entered the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownEditKind {
    /// Native typing; consecutive typing edits coalesce into one Undo step until a word
    /// boundary (whitespace before the caret) or a command edit.
    Typing,
    /// A discrete command (formatting, smart Enter, indent, mention completion, external value
    /// change, preview task toggle): always its own Undo step.
    Command,
}

/// Bounded linear Undo/Redo history of [`MarkdownEdit`] snapshots.
#[derive(Debug, Clone)]
pub struct MarkdownEditorHistory {
    entries: Vec<MarkdownEdit>,
    cursor: usize,
    max_entries: usize,
    /// The current entry was produced by an open typing run that the next typing edit extends.
    typing_open: bool,
}

impl MarkdownEditorHistory {
    /// Creates a history initialized with `initial_text` and [`DEFAULT_MAX_HISTORY`] capacity.
    #[must_use]
    pub fn new(initial_text: String) -> Self {
        Self::with_limit(initial_text, DEFAULT_MAX_HISTORY)
    }

    /// Creates a history with an explicit maximum snapshot count (`>= 2`), with the caret at
    /// the end of `initial_text`.
    #[must_use]
    pub fn with_limit(initial_text: String, max_entries: usize) -> Self {
        let caret = to_u32(initial_text.len());
        Self {
            entries: vec![MarkdownEdit::new(
                initial_text,
                TextSelection::collapsed(caret),
            )],
            cursor: 0,
            max_entries: max_entries.max(2),
            typing_open: false,
        }
    }

    /// Current active snapshot.
    #[must_use]
    pub fn current(&self) -> &MarkdownEdit {
        &self.entries[self.cursor]
    }

    /// Records a snapshot, discarding any redo branch. A [`MarkdownEditKind::Typing`] edit
    /// replaces the current entry while its typing run is open; whitespace typed before the
    /// caret closes the run so Undo steps back word by word. An unchanged text only updates the
    /// stored selection.
    pub fn push(&mut self, edit: MarkdownEdit, kind: MarkdownEditKind) {
        if self.entries[self.cursor].text == edit.text {
            self.entries[self.cursor].selection = edit.selection;
            return;
        }
        let typing = kind == MarkdownEditKind::Typing;
        let boundary = typing && {
            let caret = edit.text.floor_char_boundary(edit.selection.focus as usize);
            edit.text[..caret]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
        };
        if typing && self.typing_open && self.cursor + 1 == self.entries.len() {
            self.entries[self.cursor] = edit;
        } else {
            self.entries.truncate(self.cursor + 1);
            self.entries.push(edit);
            if self.entries.len() > self.max_entries {
                let excess = self.entries.len() - self.max_entries;
                self.entries.drain(0..excess);
            }
            self.cursor = self.entries.len() - 1;
        }
        self.typing_open = typing && !boundary;
    }

    /// Returns `true` when an earlier snapshot is available.
    #[must_use]
    #[inline]
    pub const fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// Returns `true` when a redo snapshot is available.
    #[must_use]
    #[inline]
    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    /// The snapshot [`Self::undo`] (`redo == false`) or [`Self::redo`] would step to, without
    /// stepping.
    pub(crate) fn peek_step(&self, redo: bool) -> Option<&MarkdownEdit> {
        if redo {
            self.entries.get(self.cursor + 1)
        } else {
            self.cursor.checked_sub(1).map(|i| &self.entries[i])
        }
    }

    /// Steps backward one snapshot, returning it if available.
    pub fn undo(&mut self) -> Option<&MarkdownEdit> {
        self.typing_open = false;
        if self.cursor == 0 {
            return None;
        }
        self.cursor -= 1;
        Some(&self.entries[self.cursor])
    }

    /// Steps forward one snapshot, returning it if available.
    pub fn redo(&mut self) -> Option<&MarkdownEdit> {
        self.typing_open = false;
        if self.cursor + 1 >= self.entries.len() {
            return None;
        }
        self.cursor += 1;
        Some(&self.entries[self.cursor])
    }
}
