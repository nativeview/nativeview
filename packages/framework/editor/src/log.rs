//! The structure log: what happened to the blocks of a document, as entries that are only added.
//!
//! The structure is a function of the set of entries ([`crate::Structure`]). Replicas that have the
//! same entries have the same blocks, whatever the order of arrival.

use std::collections::{HashMap, HashSet};

use minicbor::{Decode, Encode};
use nativeview_crdt::text::IdSpan;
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

/// Part of a passage that lies in one text.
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
    /// The characters that were visible when somebody read it.
    #[n(3)]
    pub chars: Vec<Ids>,
}

impl Stretch {
    pub(crate) fn chars(&self) -> Vec<IdSpan> {
        self.chars.iter().map(|&ids| ids.into()).collect()
    }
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
    /// A passage is replaced by a text of its own, which the entry's id names. If somebody changed
    /// or replaced the passage without knowing this, all versions stand side by side.
    #[n(9)]
    Replace {
        /// The passage, in the order it is read.
        #[n(0)]
        stretches: Vec<Stretch>,
        /// The operations that delete it. Any other delete in it is somebody else's change.
        #[n(1)]
        deletes: Vec<Ids>,
    },
    /// Puts a suggested entry into effect, or a withdrawn [`Self::Replace`] again. It is in effect
    /// while one entry that says so has not been withdrawn, so two people who do the same get it
    /// once.
    #[n(10)]
    Accept {
        /// The entry.
        #[n(0)]
        entry: Id,
        /// The delete operations on the passage its author knew.
        #[n(1)]
        deletes: Vec<Ids>,
        /// The passage stays, and the new text follows it.
        #[n(2)]
        beside: bool,
    },
    /// Withdraws entries that put something into effect, or lets them count again. Everyone has one
    /// say per entry, the last one counts, and an entry that somebody withdraws has no effect.
    #[n(11)]
    Withdraw {
        /// [`Self::Replace`] and [`Self::Accept`] entries.
        #[n(0)]
        voices: Vec<Id>,
        /// `false` takes back what this author said before.
        #[n(1)]
        withdrawn: bool,
    },
    /// A suggested entry is declined.
    #[n(12)]
    Decline {
        /// The entry.
        #[n(0)]
        entry: Id,
    },
    /// A declined entry waits for a decision again.
    #[n(13)]
    Reopen {
        /// The entry.
        #[n(0)]
        entry: Id,
    },
}

/// Marks an entry as a suggestion: it has no effect until somebody accepts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct Suggested {
    /// First entry of the suggestion, or `None` when this is it.
    #[n(0)]
    pub first: Option<Id>,
    /// Which part of the suggestion it belongs to. A part is decided as a whole.
    #[n(1)]
    pub part: u32,
}

/// What a later entry about the same thing replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Aspect {
    Slot(SegmentId),
    Joined(SegmentId),
    Hidden(SegmentId),
    Kind(SegmentId),
    Attribute(SegmentId, u16),
    Declined(Id),
}

impl Change {
    /// Whether the characters and operations it names can exist, and are not too many to look at.
    pub(crate) fn is_sound(&self) -> bool {
        let (stretches, deletes) = match self {
            Self::Replace { stretches, deletes } => (stretches.as_slice(), deletes),
            Self::Accept { deletes, .. } => (&[][..], deletes),
            _ => return true,
        };
        let spans = || stretches.iter().flat_map(|s| &s.chars).chain(deletes);
        let exists = |ids: &Ids| {
            let end = ids.first.seq.checked_add(u64::from(ids.len));
            ids.first.seq > 0 && ids.len > 0 && end.is_some()
        };
        stretches.len() + spans().count() <= MAX_SPANS && spans().all(exists)
    }

    /// The segment it is about, unless it creates one.
    pub(crate) fn segment(&self) -> Option<SegmentId> {
        match self {
            Self::New { .. }
            | Self::Replace { .. }
            | Self::Accept { .. }
            | Self::Withdraw { .. }
            | Self::Decline { .. }
            | Self::Reopen { .. } => None,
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

    /// What this entry decides about a block. `own` is the segment a [`Self::New`] creates.
    pub(crate) fn aspect(&self, own: SegmentId) -> Option<Aspect> {
        Some(match self {
            Self::Replace { .. } | Self::Accept { .. } | Self::Withdraw { .. } => return None,
            Self::Decline { entry } | Self::Reopen { entry } => Aspect::Declined(*entry),
            Self::New { .. } => Aspect::Hidden(own),
            Self::Put { segment, .. } | Self::Return { segment, .. } => Aspect::Slot(*segment),
            Self::Join { segment, .. } | Self::Part { segment } => Aspect::Joined(*segment),
            Self::Hide { segment, .. } | Self::Show { segment } => Aspect::Hidden(*segment),
            Self::Kind { segment, .. } => Aspect::Kind(*segment),
            Self::Attribute { segment, name, .. } => Aspect::Attribute(*segment, *name),
        })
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
    /// Set when it is only suggested.
    #[n(2)]
    pub suggested: Option<Suggested>,
}

/// Runs of characters and operations one entry may name.
pub(crate) const MAX_SPANS: usize = 16_384;
/// How far an entry can be ahead of all others. Whoever writes one has seen another with the rank
/// before it, or a few that were refused since.
const MAX_AHEAD: u64 = 1 << 20;

impl Entry {
    /// Reads an entry. `None` for one this version does not know, and for one that no editor writes:
    /// a room policy should refuse both.
    pub fn from_value(value: &nativeview_crdt::CrdtValue) -> Option<Self> {
        let CborSync(entry): CborSync<Self> = CborSync::from_crdt_value(value).ok()?;
        entry.change.is_sound().then_some(entry)
    }
}

/// Order of entries: by rank, then by id. The later one of an aspect counts.
pub(crate) type Order = (u64, Id);

/// Text of the block that the entry `id` of the document `doc` created.
pub(crate) fn text_of_entry(doc: StateKey, id: Id) -> u64 {
    StateKey::of(&format!("{:016x}/{:x}.{:x}", doc.raw(), id.peer, id.seq)).raw()
}

/// Whether somebody else has written in the text that the entry `id` brought.
pub(crate) fn has_words_of_others(doc: &SyncDoc, key: StateKey, id: Id) -> bool {
    let text = doc.read_text(StateKey(text_of_entry(key, id)));
    text.is_some_and(|text| text.visible_spans().any(|span| span.id.peer.0 != id.peer))
}

/// An entry with its place in the log.
pub(crate) type Logged = (Order, Entry);

/// Entries of the document `key` in their order, and how many are unreadable.
pub(crate) fn read(doc: &SyncDoc, key: StateKey) -> (Vec<Logged>, usize) {
    let mut unknown = 0;
    let mut out = Vec::new();
    for node in doc.read_rga(key).into_iter().flat_map(|l| l.iter_visible()) {
        match Entry::from_value(&node.value) {
            Some(entry) => out.push(((entry.rank, node.id.into()), entry)),
            None => unknown += 1,
        }
    }
    out.sort_unstable_by_key(|(order, _)| *order);
    // An entry from far ahead would be the last word about everything for good.
    let mut last = 0;
    let near = out.iter().take_while(|((rank, _), _)| {
        let is_near = *rank - last <= MAX_AHEAD;
        last = *rank;
        is_near
    });
    let near = near.count();
    unknown += out.len() - near;
    out.truncate(near);
    (out, unknown)
}

/// The entries that put `entry` into effect and have not been withdrawn, by suggestion or
/// replacement.
pub(crate) fn voices(entries: &[Logged]) -> HashMap<Id, Vec<(Order, &Change)>> {
    let mut said: HashSet<(Id, u64)> = HashSet::new();
    for ((_, id), entry) in entries {
        if let Change::Withdraw { voices, withdrawn } = &entry.change {
            for voice in voices {
                if *withdrawn {
                    said.insert((*voice, id.peer));
                } else {
                    said.remove(&(*voice, id.peer));
                }
            }
        }
    }
    let withdrawn: HashSet<Id> = said.into_iter().map(|(voice, _)| voice).collect();
    let mut out: HashMap<Id, Vec<(Order, &Change)>> = HashMap::new();
    for (order, entry) in entries {
        let about = match &entry.change {
            Change::Accept { entry, .. } => *entry,
            Change::Replace { .. } if entry.suggested.is_none() => order.1,
            _ => continue,
        };
        if !withdrawn.contains(&order.1) {
            out.entry(about).or_default().push((*order, &entry.change));
        }
    }
    out
}

/// What is in effect: every entry nobody only suggested, and accepted ones as of the moment they
/// were accepted. A suggested block that is not accepted any more stays while others have written in
/// it.
pub(crate) fn in_effect(
    doc: &SyncDoc,
    key: StateKey,
    entries: &[Logged],
    voices: &HashMap<Id, Vec<(Order, &Change)>>,
) -> Vec<(Order, Change)> {
    let mut out: Vec<(Order, Change)> = entries
        .iter()
        .filter_map(|((rank, id), entry)| {
            let rank = match entry.suggested {
                None => *rank,
                Some(_) => match voices.get(id).and_then(|voices| voices.first()) {
                    Some((accepted, _)) => accepted.0,
                    None if matches!(entry.change, Change::New { .. })
                        && has_words_of_others(doc, key, *id) =>
                    {
                        *rank
                    }
                    None => return None,
                },
            };
            Some(((rank, *id), entry.change.clone()))
        })
        .collect();
    out.sort_by_key(|(order, _)| *order);
    out
}
