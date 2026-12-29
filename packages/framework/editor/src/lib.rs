//! Headless model of a collaborative block editor (`nativeview-editor`).
//!
//! A document is a list of blocks: paragraphs, headings, list items, images. Several people edit it
//! at once in a [`nativeview_sync`] room. This crate has the blocks, the commands, and undo; it draws
//! nothing.
//!
//! # Blocks are cut out of texts
//!
//! A block does not own its text. It shows one or more [`Segment`]s of shared texts, and text never
//! moves from one place to another:
//!
//! - **Splitting** inserts one separator character. Somebody who types in the rear part at the same
//!   moment types in the rear block.
//! - **Joining** says that a segment continues the block before it.
//! - **Moving** gives a block a new slot. The old one stays as a gap, so what followed the block
//!   stays where it was.
//!
//! All of that is written to a log ([`Entry`]) that only grows. [`Structure`] is computed from the
//! log and the texts, so everybody who has the same entries sees the same blocks, and every segment
//! is in exactly one of them.
//!
//! # Typing merges, rewriting does not
//!
//! Replacing a passage as a whole ([`Editor::rewrite`]) names the passage as its author saw it
//! ([`Editor::passage`]). If somebody changed it in the meantime, the block has an
//! [`OpenPassage`] with all versions, and a person chooses ([`Editor::choose`]).
//!
//! A [`Suggestion`] is made of proposed units that everybody sees and that wait for a decision
//! ([`Editor::suggest`], [`Editor::accept`], [`Editor::decline`], [`Editor::withdraw`]).
//! [`Schema::with_origin`] keeps track of text that a program wrote and nobody has checked yet.
//!
//! # Example
//!
//! ```rust
//! use nativeview_editor::{BlockContent, Editor, Position, Schema};
//! use nativeview_sync::{RoomId, StateKey, SyncClient, SystemSyncRandom};
//!
//! let schema = Schema::new().with("paragraph", BlockContent::Text);
//! let mut client = SyncClient::new(RoomId::of("notes"), &SystemSyncRandom)?;
//! let mut editor = Editor::new(StateKey::of("notes.body"), schema);
//!
//! let first = editor.insert_block(&mut client, 0, None, "paragraph", "Hello world")?;
//! editor.split(&mut client, 0, Position::new(first, 6), None)?;
//! let texts = |client: &SyncClient, editor: &Editor| -> Vec<String> {
//!     let structure = editor.structure(client.doc());
//!     structure.blocks.iter().map(|b| b.text(client.doc())).collect()
//! };
//! assert_eq!(texts(&client, &editor), ["Hello ", "world"]);
//! editor.undo(&mut client, 0)?;
//! assert_eq!(texts(&client, &editor), ["Hello world"]);
//! # Ok::<(), nativeview_editor::EditorError>(())
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod build;
mod compact;
mod editor;
mod error;
mod fragment;
mod history;
mod html;
mod log;
mod parts;
mod policy;
mod replace;
mod rich;
mod schema;
mod steps;
mod structure;
mod suggest;
mod transaction;

pub use compact::EditorCompactionStats;
pub use editor::{Editor, Position};
pub use error::EditorError;
pub use fragment::{Fragment, FragmentBlock};
pub use history::{
    BlockDiff, HistoryDiff, HistorySnapshot, Revision, Scrubber, SpanDiff, VersionHistory,
};
pub use html::{HtmlBlock, HtmlMark, HtmlRules, Pasted};
pub use log::{BesideOrder, Behind, Change, Edge, Entry, Id, Ids, Place, SegmentId, Stretch};
pub use policy::{is_in_open_passage, names_its_origin};
pub use replace::{OpenPassage, Passage, Version};
pub use rich::RichText;
pub use schema::{BlockContent, Schema};
pub use structure::{Block, Segment, Structure};
pub use suggest::{Edit, Keep, SuggestedEdit, SuggestedPart, Suggestion, SuggestionStatus};

/// Separates two segments of a text (U+2029, paragraph separator).
pub const SEPARATOR: char = '\u{2029}';
const SEPARATOR_STR: &str = "\u{2029}";

/// Fast single-byte SIMD pre-check before UTF-8 matching for U+2029 (`0xE2 0x80 0xA9`).
#[inline]
pub(crate) fn has_separator(text: &str) -> bool {
    text.as_bytes().contains(&0xE2) && text.contains(SEPARATOR)
}

/// Inline-first collection storing 1 element without heap allocation; spills to `Vec` only at 2+.
#[derive(Debug, Clone)]
pub(crate) struct OneOrMore<T> {
    first: T,
    rest: Vec<T>,
}

impl<T: Copy + PartialEq> OneOrMore<T> {
    #[inline]
    pub(crate) const fn new(first: T) -> Self {
        Self {
            first,
            rest: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, value: T) {
        self.rest.push(value);
    }

    #[inline]
    pub(crate) fn push_dedup(&mut self, value: T) {
        let last = self.rest.last().copied().unwrap_or(self.first);
        if last != value {
            self.rest.push(value);
        }
    }

    #[inline]
    pub(crate) const fn first(&self) -> T {
        self.first
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        1 + self.rest.len()
    }

    #[inline]
    pub(crate) fn iter(&self) -> impl Iterator<Item = T> + '_ {
        core::iter::once(self.first).chain(self.rest.iter().copied())
    }
}

pub(crate) type FastMap<K, V> =
    std::collections::HashMap<K, V, nativeview_sync::SeededKeyBuildHasher>;
pub(crate) type FastSet<K> =
    std::collections::HashSet<K, nativeview_sync::SeededKeyBuildHasher>;

#[inline]
pub(crate) fn fast_map_with_capacity<K, V>(cap: usize) -> FastMap<K, V> {
    FastMap::with_capacity_and_hasher(cap, nativeview_sync::SeededKeyBuildHasher::new_random())
}

#[inline]
pub(crate) fn fast_set_with_capacity<K>(cap: usize) -> FastSet<K> {
    FastSet::with_capacity_and_hasher(cap, nativeview_sync::SeededKeyBuildHasher::new_random())
}
