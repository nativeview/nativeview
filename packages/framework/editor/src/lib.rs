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
//! A [`Suggestion`] is a change that everybody sees and that waits for a decision
//! ([`Editor::suggest`], [`Editor::accept`]). [`Schema::with_origin`] keeps track of text that a
//! program wrote and nobody has checked yet.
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
mod editor;
mod error;
mod fragment;
mod html;
mod log;
mod parts;
mod parts_cut;
mod replace;
mod rewrite;
mod rich;
mod schema;
mod steps;
mod structure;
mod suggest;
mod transaction;

pub use editor::{Editor, EditorCompactionStats, Position};
pub use error::EditorError;
pub use fragment::{Fragment, FragmentBlock};
pub use html::{HtmlBlock, HtmlMark, HtmlRules, Pasted};
pub use log::{Behind, Change, Edge, Entry, Id, Ids, Place, SegmentId, Stretch, Suggested};
pub use replace::{OpenPassage, Version};
pub use rewrite::Passage;
pub use rich::RichText;
pub use schema::{BlockContent, Schema};
pub use structure::{Block, Segment, Structure};
pub use suggest::{Edit, Keep, SuggestedEdit, SuggestedPart, Suggestion, SuggestionStatus};

/// Separates two segments of a text (U+2029, paragraph separator).
pub const SEPARATOR: char = '\u{2029}';
const SEPARATOR_STR: &str = "\u{2029}";
