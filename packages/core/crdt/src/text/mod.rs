//! Replicated text ([`TextSeq`]) that several people can type into at the same time.
//!
//! # Ordering
//!
//! Characters form the tree of **Fugue** (Weidner and Kleppmann, *The Art of the Fugue: Minimizing
//! Interleaving in Collaborative Text Editing*, 2023, arXiv:2305.00583): each character hangs left
//! or right below another one, and the document is the in-order walk of that tree. Siblings on the
//! same side only arise from concurrent inserts and are ordered by id.
//!
//! [`crate::RgaList`] cannot be used for text. It only knows "insert after X", so two people who
//! concurrently type *backwards* at one place (or prepend word by word) get their characters mixed.
//! Fugue keeps every run in one piece in both directions. Of its two equivalent formulations this
//! module uses the tree instead of the left/right-origin scan of Yjs: the order is then a pure
//! function of the set of inserts, so replicas agree by construction, whatever the delivery order,
//! and an insert carries one parent instead of two origins.
//!
//! # Representation
//!
//! - The visible text is one `String`; [`TextSeq::as_str`] is free.
//! - Every `char` has an id `(peer, seq)`. Consecutive characters of one peer share one run, so
//!   typing extends a run in place and allocates nothing.
//! - Deleting hides characters, it does not remove them: their ids, their text, and everything
//!   anchored to them stay. A character is visible while no effective delete covers it, and a
//!   delete is effective until somebody takes it back ([`TextOp::TakeBack`]). Undo therefore never
//!   inserts anything a second time.
//! - Offsets are UTF-8 bytes on `char` boundaries. Grapheme clusters are the editor's concern.
//!
//! Operations may arrive in any order and more than once. One that refers to something that is
//! still missing waits (bounded by [`MAX_WAITING_OPS`]) until it arrives.
//!
//! ```rust
//! use nativeview_crdt::{OpId, PeerId, text::TextSeq};
//!
//! let (ada, ben) = (PeerId(1), PeerId(2));
//! let mut a = TextSeq::new();
//! let hello = a.insert(0, "Hello world", OpId::new(ada, 1))?.into_op("Hello world");
//! let mut b = TextSeq::new();
//! let mut changes = Vec::new();
//! b.apply(&hello, &mut changes)?;
//!
//! // Both edit at the same time.
//! let from_a = a.insert(5, ",", OpId::new(ada, 12))?.into_op(",");
//! let from_b = b.insert(11, "!", OpId::new(ben, 1))?.into_op("!");
//! a.apply(&from_b, &mut changes)?;
//! b.apply(&from_a, &mut changes)?;
//! assert_eq!(a.as_str(), "Hello, world!");
//! assert_eq!(b.as_str(), "Hello, world!");
//! # Ok::<(), nativeview_crdt::text::TextError>(())
//! ```

// Methods hidden from the docs are the interface to `nativeview-sync`: what a room and its clients
// do with refusals, gaps, and text that must not travel. Applications have no use for them.

mod anchor;
mod apply;
mod delta;
mod hidden;
mod history;
mod local;
mod marks;
mod op;
mod order;
mod passage;
mod retract;
mod take_back;
mod votes;
mod waiting;
pub(crate) mod wire;

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Bound;

pub use anchor::{
    AnchorBias, AnchorPosition, AnchorSide, TextAnchor, TextOccurrence, TextPosition,
};
pub use apply::TextApply;
pub use history::{TextEdit, TextHistory, TextUndo};
pub use marks::{MarkExpand, MarkKind, TextMark, TextMarkSpan};
pub use op::{
    DeleteSteps, IdSpan, TextBody, TextChange, TextFill, TextInsert, TextOp, TextReference,
    TextSide,
};
pub use passage::{PassageState, TextPassage};
pub use take_back::TextDeletion;

use crate::hlc::OpId;
use crate::ranges::SeqRanges;
use hidden::HiddenText;
use order::{IdKey, RunBody, RunIx, RunStore};
use take_back::{DeleteEntry, MarkEntry, TakeBack};
use waiting::Waiting;

/// Maximum operations that wait for something they refer to.
pub const MAX_WAITING_OPS: usize = 4_096;
/// Maximum statements of one peer about operations that have not arrived. An honest peer has none
/// open unless its own frames overtook each other.
pub const MAX_EARLY_STATEMENTS: usize = 64;
/// Maximum bytes held by waiting operations: text, values, and id lists (8 MiB).
pub const MAX_WAITING_BYTES: usize = 8 * 1024 * 1024;

/// Why an operation on a [`TextSeq`] was refused. The text is unchanged in every case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextError {
    /// Offset lies behind the end of the text.
    OutOfBounds {
        /// Requested byte offset.
        offset: usize,
        /// Length of the text in bytes.
        len: usize,
    },
    /// Offset lies inside a character.
    NotCharBoundary(usize),
    /// Nothing to insert, delete, or format.
    Empty,
    /// More than `u32::MAX` characters or bytes in one operation.
    TooLong,
    /// The operation contradicts itself or reuses ids.
    InvalidOp(&'static str),
    /// Too many operations wait for data that has not arrived.
    TooManyWaiting,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfBounds { offset, len } => {
                write!(f, "text offset {offset} is behind the end ({len})")
            }
            Self::NotCharBoundary(offset) => write!(f, "text offset {offset} splits a character"),
            Self::Empty => write!(f, "text operation is empty"),
            Self::TooLong => write!(f, "text operation exceeds 2^32 characters or bytes"),
            Self::InvalidOp(why) => write!(f, "invalid text operation: {why}"),
            Self::TooManyWaiting => write!(f, "too many text operations wait for missing data"),
        }
    }
}

impl std::error::Error for TextError {}

#[inline]
pub(crate) const fn id_add(id: OpId, n: u32) -> OpId {
    OpId::new(id.peer, id.seq + n as u64)
}

/// Replicated text with formatting marks. See the [module docs](self).
#[derive(Debug, Clone, Default)]
pub struct TextSeq {
    text: String,
    store: RunStore,
    /// Every delete operation, by its first id.
    deletes: BTreeMap<IdKey, DeleteEntry>,
    marks: BTreeMap<IdKey, MarkEntry>,
    /// Every operation that takes deletes and marks back or lets them count again.
    taken_back: BTreeMap<IdKey, TakeBack>,
    /// Statements about operations that have not arrived: by the peer whose operations they are and
    /// the statement, what is missing.
    early: BTreeMap<(u64, IdKey), Vec<IdSpan>>,
    /// Text of characters that are not visible.
    hidden: HiddenText,
    /// Characters the last operation made visible again.
    returned: Vec<IdSpan>,
    /// Characters some mark sticks to from behind, with the number of such anchors.
    after_anchors: BTreeMap<IdKey, u32>,
    /// Last character typed here, while nothing has changed where text goes behind it.
    typed_end: Option<OpId>,
    /// Operations by the id they wait for.
    waiting: BTreeMap<IdKey, Vec<Waiting>>,
    waiting_ops: usize,
    waiting_bytes: usize,
    /// Refused local characters that are kept as placeholders, per peer.
    retracted: BTreeMap<u64, SeqRanges>,
}

impl PartialEq for TextSeq {
    /// Compares what users see: text, authorship, and formatting.
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.visible_spans().eq(other.visible_spans())
            && self.mark_spans() == other.mark_spans()
    }
}

impl TextSeq {
    /// Creates an empty text.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// The visible text.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Length of the visible text in bytes.
    #[inline]
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Returns `true` when no character is visible.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Reserves room for at least `bytes` more bytes of text.
    #[inline]
    pub fn reserve(&mut self, bytes: usize) {
        self.text.reserve(bytes);
    }

    /// Number of stored runs, tombstones included.
    #[inline]
    pub fn run_count(&self) -> usize {
        self.store.run_count()
    }

    /// Number of operations that wait for something they refer to.
    #[inline]
    pub fn waiting_ops(&self) -> usize {
        self.waiting_ops
    }

    /// Returns `true` when `id` was inserted here, whether or not it is still visible.
    #[inline]
    pub fn contains_id(&self, id: OpId) -> bool {
        self.store.find(id).is_some()
    }

    /// Ids of the visible characters in document order. The peer of a span is its author.
    ///
    /// Consecutive ids are one span even when tombstones lie between them, so equal texts have
    /// equal spans.
    pub fn visible_spans(&self) -> impl Iterator<Item = IdSpan> + '_ {
        let mut runs = self
            .store
            .iter()
            .filter(|(_, run)| run.visible())
            .map(|(_, run)| IdSpan::new(run.id, run.len))
            .peekable();
        core::iter::from_fn(move || {
            let mut span = runs.next()?;
            while let Some(next) = runs.next_if(|next| {
                next.id.peer == span.id.peer
                    && next.id.seq == span.id.seq + u64::from(span.len)
                    && span.len.checked_add(next.len).is_some()
            }) {
                span.len += next.len;
            }
            Some(span)
        })
    }

    /// Author ranges of the visible text: `(byte range, ids)` in document order.
    pub fn authored_ranges(&self) -> impl Iterator<Item = (core::ops::Range<usize>, IdSpan)> + '_ {
        let mut at = 0usize;
        self.store
            .iter()
            .filter(|(_, run)| run.visible())
            .map(move |(_, run)| {
                let start = at;
                at += run.bytes as usize;
                (start..at, IdSpan::new(run.id, run.len))
            })
    }

    fn check_offset(&self, offset: usize) -> Result<(), TextError> {
        if offset > self.text.len() {
            return Err(TextError::OutOfBounds {
                offset,
                len: self.text.len(),
            });
        }
        if !self.text.is_char_boundary(offset) {
            return Err(TextError::NotCharBoundary(offset));
        }
        Ok(())
    }

    fn check_range(&self, range: &core::ops::Range<usize>) -> Result<(), TextError> {
        self.check_offset(range.start)?;
        self.check_offset(range.end)?;
        if range.start >= range.end {
            return Err(TextError::Empty);
        }
        Ok(())
    }

    /// Visible bytes taken by the first `chars` characters of run `ix`, which starts at `start`.
    fn char_bytes(&self, ix: RunIx, start: usize, chars: u32) -> usize {
        let run = self.store.run(ix);
        if !run.visible() || chars == 0 {
            0
        } else if run.bytes == run.len {
            chars as usize
        } else if chars >= run.len {
            run.bytes as usize
        } else {
            self.text[start..start + run.bytes as usize]
                .char_indices()
                .nth(chars as usize)
                .map_or(run.bytes as usize, |(at, _)| at)
        }
    }

    /// Characters in the first `bytes` bytes of the visible run `ix`, which starts at `start`.
    fn chars_in(&self, ix: RunIx, start: usize, bytes: usize) -> u32 {
        let run = self.store.run(ix);
        if run.bytes == run.len {
            bytes as u32
        } else {
            self.text[start..start + bytes].chars().count() as u32
        }
    }

    /// Asserts all internal invariants, for tests.
    #[doc(hidden)]
    pub fn check_invariants(&self) {
        self.store.check();
        let mut at = 0usize;
        let mut prev: Option<order::Run> = None;
        for (_, run) in self.store.iter() {
            if run.visible() {
                let piece = &self.text[at..at + run.bytes as usize];
                assert_eq!(piece.chars().count(), run.len as usize, "run length");
                at += run.bytes as usize;
            }
            if let Some(p) = prev {
                let joinable = p.id.peer == run.id.peer
                    && p.id.seq + u64::from(p.len) == run.id.seq
                    && run.parent == p.last_id()
                    && run.side == TextSide::Right
                    && p.state == run.state;
                assert!(!joinable, "adjacent runs were not joined");
            }
            prev = Some(*run);
        }
        assert_eq!(at, self.text.len(), "text length");
        self.hidden.check();
        // The slow definition of visibility: count the effective deletes of every character.
        let mut edges: BTreeMap<IdKey, i64> = BTreeMap::new();
        for span in self.deletes.values().flat_map(DeleteEntry::effective) {
            *edges.entry(order::key(span.id)).or_default() += 1;
            let end = (span.id.peer.0, span.last().seq + 1);
            *edges.entry(end).or_default() -= 1;
        }
        edges.retain(|_, change| *change != 0);
        let mut total = 0i64;
        for change in edges.values_mut() {
            total += *change;
            *change = total;
        }
        for (_, run) in self.store.iter() {
            let (first, last) = (order::key(run.id), order::key(run.last_id()));
            let count = edges.range(..=first).next_back().map_or(0, |(_, &n)| n);
            assert_eq!(i64::from(run.state.covers), count, "deletes of {first:?}");
            let inside = (Bound::Excluded(first), Bound::Included(last));
            assert_eq!(edges.range(inside).next(), None, "one count per run");
            if run.state.body == RunBody::Text && !run.visible() {
                let span = IdSpan::new(run.id, run.len);
                assert_eq!(self.text_of(&[span]).chars().count(), run.len as usize);
            }
        }
        for (_, run) in self.store.iter().filter(|(_, run)| run.visible()) {
            let mut twice = String::new();
            self.hidden.read(IdSpan::new(run.id, run.len), &mut twice);
            assert!(twice.is_empty(), "visible text is not kept twice");
        }
        assert_eq!(
            self.waiting.values().map(Vec::len).sum::<usize>(),
            self.waiting_ops
        );
    }
}
