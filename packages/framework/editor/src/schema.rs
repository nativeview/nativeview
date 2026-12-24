//! Which kinds of blocks an application knows.

use std::collections::BTreeMap;

use nativeview_crdt::text::MarkKind;

/// What a block of some kind holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockContent {
    /// Text.
    Text,
    /// Nothing to type into: an image, a divider.
    Atom,
}

/// The kinds of blocks an application knows. A block of another kind, from a newer version of the
/// application, is kept and shown as locked.
#[derive(Debug, Clone, Default)]
pub struct Schema {
    kinds: BTreeMap<String, BlockContent>,
    marks: Vec<(MarkKind, bool)>,
}

impl Schema {
    /// Creates a schema without kinds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a kind.
    #[must_use]
    pub fn with(mut self, kind: impl Into<String>, content: BlockContent) -> Self {
        self.kinds.insert(kind.into(), content);
        self
    }

    /// Adds a kind of formatting that is copied along with text. Others stay behind: a comment
    /// belongs to one place.
    #[must_use]
    pub fn with_mark(mut self, kind: MarkKind) -> Self {
        self.marks.push((kind, false));
        self
    }

    /// Adds a kind of formatting that says where text comes from, for example "written by a program
    /// and not checked yet". It holds only for characters its author wrote, and a copy keeps it.
    #[must_use]
    pub fn with_origin(mut self, kind: MarkKind) -> Self {
        self.marks.push((kind, true));
        self
    }

    /// Kinds of formatting that are copied, and whether they say where text comes from.
    pub(crate) fn marks(&self) -> &[(MarkKind, bool)] {
        &self.marks
    }

    /// What a kind holds, or `None` when it is unknown.
    pub fn content(&self, kind: &str) -> Option<BlockContent> {
        self.kinds.get(kind).copied()
    }
}
