//! The structure log: what happened to the blocks of a document, as entries that are only added.
//!
//! The structure is a function of the log and the statements about it ([`crate::Structure`]).
//! Replicas that have the same operations have the same blocks, whatever the order of arrival.

mod read;

use minicbor::{Decode, Encode};
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{OpId, PeerId};
use nativeview_sync::StateKey;

pub(crate) use read::{Effect, Latest, Logged, effects, has_words_of_others, read, text_of_entry};

/// Id of a character or of a log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
pub struct Id {
    /// Whose.
    #[n(0)]
    pub peer: u64,
    /// Sequence number.
    #[n(1)]
    pub seq: u64,
}

impl From<OpId> for Id {
    fn from(id: OpId) -> Self {
        Self {
            peer: id.peer.0,
            seq: id.seq,
        }
    }
}

impl From<Id> for OpId {
    fn from(id: Id) -> Self {
        Self::new(PeerId(id.peer), id.seq)
    }
}

/// A stretch of a text: from its start, or from a separator in it, to the next separator.
///
/// The segment a block begins with is also the identity of the block ([`crate::Block::id`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
pub struct SegmentId {
    /// Key of the text.
    #[n(0)]
    pub text: u64,
    /// The separator, or `None` for the start of the text. With `cut`, the entry that replaced a
    /// passage.
    #[n(1)]
    pub separator: Option<Id>,
    /// 0, or for the stretch `n` of a replaced passage: `2n + 1` is the stretch, `2n + 2` what
    /// follows it.
    #[n(2)]
    pub cut: u32,
}

impl SegmentId {
    /// The segment at the start of a text.
    pub const fn start(text: u64) -> Self {
        Self {
            text,
            separator: None,
            cut: 0,
        }
    }

    /// Key of the text this segment is in.
    pub const fn text_key(&self) -> StateKey {
        StateKey(self.text)
    }
}

/// A place behind a character, or at the start of a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
pub struct Behind {
    /// The segment. A character in its text finds its way without it.
    #[n(0)]
    pub segment: SegmentId,
    /// The character, or `None` for the start of the segment.
    #[n(1)]
    pub char: Option<Id>,
}

/// Characters or operations of one author with consecutive numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
pub struct Ids {
    /// The first one.
    #[n(0)]
    pub first: Id,
    /// How many.
    #[n(1)]
    pub len: u32,
}

impl From<IdSpan> for Ids {
    fn from(span: IdSpan) -> Self {
        Self {
            first: span.id.into(),
            len: span.len,
        }
    }
}

impl From<Ids> for IdSpan {
    fn from(ids: Ids) -> Self {
        Self::new(ids.first.into(), ids.len)
    }
}

/// Where a stretch of a passage begins or ends. What somebody types there without knowing that the
/// passage is replaced belongs to the passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
pub enum Edge {
    /// Right next to a character outside.
    #[n(0)]
    Char(#[n(0)] Id),
    /// Where a segment begins.
    #[n(1)]
    Segment(#[n(0)] SegmentId),
    /// The end of the text.
    #[n(2)]
    End,
}

/// Part of a passage that lies in one text. Named characters come from the delete operations in the
/// same unit rather than being repeated here.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Stretch {
    /// Key of the text.
    #[n(0)]
    pub text: u64,
    /// Where it begins.
    #[n(1)]
    pub from: Edge,
    /// Where it ends.
    #[n(2)]
    pub to: Edge,
}

/// A place between blocks: behind what stands at a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
pub struct Place {
    /// The entry that made the slot.
    #[n(0)]
    pub slot: Id,
    /// Last character of the block that stood there. If the block has been split since, the
    /// character knows which half is meant.
    #[n(1)]
    pub behind: Behind,
}

/// Which side of the old passage a keep-both rewrite stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
pub enum BesideOrder {
    /// The new text stands in front of the old passage.
    #[n(0)]
    Before,
    /// The new text stands behind the old passage.
    #[n(1)]
    After,
}

/// What an entry says.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub enum Change {
    /// A new block with a text of its own. The entry's id is its slot and names its text.
    #[n(0)]
    New {
        /// `None` = start of the document.
        #[n(0)]
        place: Option<Place>,
        /// Kind of the block.
        #[n(1)]
        kind: String,
    },
    /// A segment gets a new slot: it was split off, or its block was moved.
    #[n(1)]
    Put {
        /// First segment of the block.
        #[n(0)]
        segment: SegmentId,
        /// `None` = start of the document.
        #[n(1)]
        place: Option<Place>,
        /// Last character of a moved block; `None` for a segment that was split off. What someone
        /// else split off in between at the same time moves along.
        #[n(2)]
        through: Option<Behind>,
    },
    /// A segment continues another block.
    #[n(2)]
    Join {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// Last character of that block, or `None` for whatever stands before the segment in its
        /// own text.
        #[n(1)]
        onto: Option<Behind>,
    },
    /// A segment starts a block.
    #[n(3)]
    Part {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
    },
    /// A segment is gone as soon as it has no visible text.
    #[n(4)]
    Hide {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// Its last character. What someone else split off in between at the same time is gone too.
        #[n(1)]
        through: Behind,
    },
    /// The block that begins with a segment gets another kind.
    #[n(5)]
    Kind {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// The kind.
        #[n(1)]
        kind: String,
        /// Kind observed when suggesting this change, for stale-state checks.
        #[n(2)]
        was: Option<String>,
    },
    /// An attribute of the block that begins with a segment.
    #[n(6)]
    Attribute {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// Application-defined identifier.
        #[n(1)]
        name: u16,
        /// Value, or `None` to clear it.
        #[n(2)]
        value: Option<String>,
    },
    /// A passage is replaced by a text of its own, which the entry's id names. The old characters
    /// are named by the delete operations in the same unit.
    #[n(7)]
    Replace {
        /// The passage, in the order it is read.
        #[n(0)]
        stretches: Vec<Stretch>,
        /// Local (non-crossing) formatting operations active in the passage when read.
        #[n(1)]
        seen_marks: Vec<Id>,
    },
    /// Decides for one version of an open passage (`None` = the old passage).
    #[n(8)]
    Choose {
        /// Entry id identifying the open passage.
        #[n(0)]
        place: Id,
        /// Chosen version id, or `None` for the old passage.
        #[n(1)]
        version: Option<Id>,
        /// Operations in the place that the author saw when choosing. Anything arriving later that
        /// is not covered here opens the passage again.
        #[n(2)]
        seen: Vec<Ids>,
    },
    /// Keeps a suggested rewrite next to the old passage. The joint text (a space or empty) is a
    /// text of its own named by this entry's id.
    #[n(9)]
    Beside {
        /// The suggested [`Self::Replace`] entry.
        #[n(0)]
        entry: Id,
        /// Whether the new text stands before or after the old passage.
        #[n(1)]
        order: BesideOrder,
    },
}

/// Runs of characters and operations one entry may name.
pub(crate) const MAX_SPANS: usize = 16_384;

impl Change {
    /// Whether the operations it names can exist, and are not too many to look at.
    pub(crate) fn is_sound(&self) -> bool {
        let valid_id = |id: &Id| id.seq > 0;
        let valid_span = |ids: &Ids| {
            let end = ids.first.seq.checked_add(u64::from(ids.len));
            ids.first.seq > 0 && ids.len > 0 && end.is_some()
        };
        match self {
            Self::Replace {
                stretches,
                seen_marks,
            } => {
                stretches.len().saturating_add(seen_marks.len()) <= MAX_SPANS
                    && seen_marks.iter().all(valid_id)
            }
            Self::Choose {
                place,
                version,
                seen,
            } => {
                valid_id(place)
                    && version.as_ref().is_none_or(valid_id)
                    && seen.len() <= MAX_SPANS
                    && seen.iter().all(valid_span)
            }
            Self::Beside { entry, .. } => valid_id(entry),
            _ => true,
        }
    }

    /// The segment it is about, unless it creates one.
    pub(crate) fn segment(&self) -> Option<SegmentId> {
        match self {
            Self::New { .. }
            | Self::Replace { .. }
            | Self::Choose { .. }
            | Self::Beside { .. } => None,
            Self::Put { segment, .. }
            | Self::Join { segment, .. }
            | Self::Part { segment }
            | Self::Hide { segment, .. }
            | Self::Kind { segment, .. }
            | Self::Attribute { segment, .. } => Some(*segment),
        }
    }
}

/// One entry of the log as it is stored in a [`nativeview_sync`] list.
///
/// Its author puts it behind the last one they see, so the order of the list is an order in which
/// every entry comes after all its author knew, for everybody. Where two are about the same thing,
/// the later one counts. Whether an entry is in effect comes from statements
/// ([`nativeview_sync::says`]) and whether its unit is proposed.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct Entry {
    /// What it says.
    #[n(0)]
    pub change: Change,
    /// First part's unit id for later parts of a multi-part suggestion; `None` otherwise.
    #[n(1)]
    pub group: Option<Id>,
}

impl Entry {
    /// Reads an entry. `None` for one this version does not know, and for one that no editor writes:
    /// a room policy should refuse both.
    pub fn from_value(value: &nativeview_crdt::CrdtValue) -> Option<Self> {
        let nativeview_crdt::CrdtValue::Bytes(bytes) = value else {
            return None;
        };
        if bytes.len() > 2 * 1024 * 1024 {
            return None;
        }
        let mut decoder = minicbor::Decoder::new(bytes);
        let entry: Self = decoder.decode().ok()?;
        (decoder.position() == bytes.len() && entry.change.is_sound()).then_some(entry)
    }
}

/// Order of entries: the place in the log and the entry. Of two about the same thing, the later one
/// counts.
pub(crate) type Order = (u64, Id);
