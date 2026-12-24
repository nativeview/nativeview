//! The structure log: what happened to the blocks of a document, as entries that are only added.
//!
//! The structure is a function of the set of entries ([`crate::Structure`]). Replicas that have the
//! same entries have the same blocks, whatever the order of arrival.

use minicbor::{Decode, Encode};
use nativeview_crdt::{OpId, PeerId};
use nativeview_sync::{CborSync, StateKey, SyncDoc, SyncValue};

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
    /// The separator, or `None` for the start of the text.
    #[n(1)]
    pub separator: Option<Id>,
}

impl SegmentId {
    /// Key of the text this segment is in.
    pub const fn text_key(&self) -> StateKey {
        StateKey(self.text)
    }
}

/// A place behind a character, or at the start of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
pub struct Behind {
    /// Key of the text.
    #[n(0)]
    pub text: u64,
    /// The character.
    #[n(1)]
    pub char: Option<Id>,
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
    /// A segment returns to a slot it had: undo of a move.
    #[n(2)]
    Return {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// The slot.
        #[n(1)]
        slot: Id,
    },
    /// A segment continues another block.
    #[n(3)]
    Join {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// Last character of that block, or `None` for whatever stands before the segment in its
        /// own text: undo of a split.
        #[n(1)]
        onto: Option<Behind>,
    },
    /// A segment starts a block.
    #[n(4)]
    Part {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
    },
    /// A segment is gone as soon as it has no visible text.
    #[n(5)]
    Hide {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// Its last character. What someone else split off in between at the same time is gone too.
        #[n(1)]
        through: Behind,
    },
    /// A hidden segment is back.
    #[n(6)]
    Show {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
    },
    /// The block that begins with a segment gets another kind.
    #[n(7)]
    Kind {
        /// The segment.
        #[n(0)]
        segment: SegmentId,
        /// The kind.
        #[n(1)]
        kind: String,
    },
    /// An attribute of the block that begins with a segment.
    #[n(8)]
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
}

/// What a later entry about the same thing replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Aspect {
    Slot(SegmentId),
    Joined(SegmentId),
    Hidden(SegmentId),
    Kind(SegmentId),
    Attribute(SegmentId, u16),
}

impl Change {
    /// The segment it is about, unless it creates one.
    pub(crate) fn segment(&self) -> Option<SegmentId> {
        match self {
            Self::New { .. } => None,
            Self::Put { segment, .. }
            | Self::Return { segment, .. }
            | Self::Join { segment, .. }
            | Self::Part { segment }
            | Self::Hide { segment, .. }
            | Self::Show { segment }
            | Self::Kind { segment, .. }
            | Self::Attribute { segment, .. } => Some(*segment),
        }
    }

    /// What this entry decides. `own` is the segment a [`Self::New`] creates.
    pub(crate) fn aspect(&self, own: SegmentId) -> Aspect {
        match self {
            Self::New { .. } => Aspect::Hidden(own),
            Self::Put { segment, .. } | Self::Return { segment, .. } => Aspect::Slot(*segment),
            Self::Join { segment, .. } | Self::Part { segment } => Aspect::Joined(*segment),
            Self::Hide { segment, .. } | Self::Show { segment } => Aspect::Hidden(*segment),
            Self::Kind { segment, .. } => Aspect::Kind(*segment),
            Self::Attribute { segment, name, .. } => Aspect::Attribute(*segment, *name),
        }
    }
}

/// One entry of the log as it is stored in a [`nativeview_sync`] list.
///
/// A room policy gets it with [`Self::from_value`] from a `CrdtRecord::RgaInsert`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct Entry {
    /// Higher than every rank its author had seen, so later entries win over earlier ones.
    #[n(0)]
    pub rank: u64,
    /// What it says.
    #[n(1)]
    pub change: Change,
}

impl Entry {
    /// Reads an entry. `None` for one this version does not know.
    pub fn from_value(value: &nativeview_crdt::CrdtValue) -> Option<Self> {
        CborSync::from_crdt_value(value)
            .ok()
            .map(|CborSync(entry)| entry)
    }
}

/// Order of entries: by rank, then by id. The later one of an aspect counts.
pub(crate) type Order = (u64, Id);

/// Text of the block that the entry `id` of the document `doc` created.
pub(crate) fn text_of_entry(doc: StateKey, id: Id) -> u64 {
    StateKey::of(&format!("{:016x}/{:x}.{:x}", doc.raw(), id.peer, id.seq)).raw()
}

/// Entries of the document `key` in their order, and how many are unreadable.
pub(crate) fn read(doc: &SyncDoc, key: StateKey) -> (Vec<(Order, Change)>, usize) {
    let mut unknown = 0;
    let mut out = Vec::new();
    for node in doc.read_rga(key).into_iter().flat_map(|l| l.iter_visible()) {
        match Entry::from_value(&node.value) {
            Some(entry) => out.push(((entry.rank, node.id.into()), entry.change)),
            None => unknown += 1,
        }
    }
    out.sort_unstable_by_key(|(order, _)| *order);
    (out, unknown)
}
