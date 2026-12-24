//! Which kinds of blocks an application knows.

use std::collections::BTreeMap;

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

    /// What a kind holds, or `None` when it is unknown.
    pub fn content(&self, kind: &str) -> Option<BlockContent> {
        self.kinds.get(kind).copied()
    }
}
