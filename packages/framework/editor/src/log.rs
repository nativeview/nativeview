//! The structure log: what happened to the blocks of a document, as entries that are only added.
//!
//! The structure is a function of the set of entries ([`crate::Structure`]). Replicas that have the
//! same entries have the same blocks, whatever the order of arrival.

use std::collections::{BTreeMap, HashMap};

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
    /// A passage is replaced by a text of its own, which the entry's id names. If somebody changed
    /// or replaced the passage without knowing this, all versions stand side by side.
    #[n(7)]
    Replace {
        /// The passage, in the order it is read.
        #[n(0)]
        stretches: Vec<Stretch>,
        /// The operations that delete it. Any other delete in it is somebody else's change.
        #[n(1)]
        deletes: Vec<Ids>,
    },
    /// Puts a suggested entry into effect, or a [`Self::Replace`] that somebody decided against. It is
    /// in effect while one entry that says so is, so two people who do the same get it once.
    #[n(8)]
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
            Self::New { .. } | Self::Replace { .. } | Self::Accept { .. } => None,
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
/// the later one counts. An entry counts while it is in effect ([`nativeview_sync::says`]): undoing
/// something says that its entries are not.
///
/// A room policy gets it with [`Self::from_value`] from a `CrdtRecord::RgaInsert`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct Entry {
    /// What it says.
    #[n(0)]
    pub change: Change,
    /// Set when it is only suggested.
    #[n(1)]
    pub suggested: Option<Suggested>,
}

/// Runs of characters and operations one entry may name.
pub(crate) const MAX_SPANS: usize = 16_384;
impl Entry {
    /// Reads an entry. `None` for one this version does not know, and for one that no editor writes:
    /// a room policy should refuse both.
    pub fn from_value(value: &nativeview_crdt::CrdtValue) -> Option<Self> {
        let CborSync(entry): CborSync<Self> = CborSync::from_crdt_value(value).ok()?;
        entry.change.is_sound().then_some(entry)
    }
}

/// Order of entries: the place in the log and the entry. Of two about the same thing, the later one
/// counts.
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
pub(crate) struct Logged {
    pub(crate) order: Order,
    pub(crate) entry: Entry,
    /// Nobody has said that it is not in effect, or they have changed their mind.
    pub(crate) is_on: bool,
}

/// Entries of the document `key` in their order, and how many are unreadable.
pub(crate) fn read(doc: &SyncDoc, key: StateKey) -> (Vec<Logged>, usize) {
    let mut unknown = 0;
    let mut out = Vec::new();
    let log = doc.read_rga(key).into_iter().flat_map(|l| l.iter_visible());
    for (at, node) in (1..).zip(log) {
        match Entry::from_value(&node.value) {
            Some(entry) => out.push(Logged {
                order: (at, node.id.into()),
                entry,
                is_on: doc.stand(key, node.id).is_on(),
            }),
            None => unknown += 1,
        }
    }
    (out, unknown)
}

/// The entries that put another one into effect, by suggestion or replacement.
pub(crate) type Voices<'a> = HashMap<Id, Vec<(Order, &'a Change)>>;

pub(crate) fn voices(entries: &[Logged]) -> Voices<'_> {
    let mut out = Voices::new();
    for Logged { order, entry, .. } in entries.iter().filter(|logged| logged.is_on) {
        let about = match &entry.change {
            Change::Accept { entry, .. } => *entry,
            Change::Replace { .. } if entry.suggested.is_none() => order.1,
            _ => continue,
        };
        out.entry(about).or_default().push((*order, &entry.change));
    }
    out
}

/// What an entry does to the document. One that is not in effect does nothing but keep its slot:
/// whatever was put behind it stays there.
pub(crate) struct Effect<'a> {
    pub(crate) order: Order,
    pub(crate) change: &'a Change,
    pub(crate) is_on: bool,
}

/// Every entry nobody only suggested, and accepted ones as of the moment they were accepted. A
/// suggested block that is not accepted any more stays while others have written in it.
pub(crate) fn effects<'a>(
    doc: &SyncDoc,
    key: StateKey,
    entries: &'a [Logged],
    voices: &Voices<'_>,
) -> Vec<Effect<'a>> {
    let mut out: Vec<Effect<'a>> = Vec::with_capacity(entries.len());
    for logged in entries {
        let (at, id) = logged.order;
        let change = &logged.entry.change;
        let (at, is_on) = match logged.entry.suggested {
            None => (at, logged.is_on),
            Some(_) => match voices.get(&id).and_then(|voices| voices.first()) {
                Some((accepted, _)) => (accepted.0, true),
                None if matches!(change, Change::New { .. })
                    && has_words_of_others(doc, key, id) =>
                {
                    (at, true)
                }
                None => continue,
            },
        };
        out.push(Effect {
            order: (at, id),
            change,
            is_on,
        });
    }
    out.sort_by_key(|effect| effect.order);
    out
}

/// The last word about every block.
#[derive(Default)]
pub(crate) struct Latest<'a> {
    /// The entry that makes a segment continue another block, or `None` for one that was parted.
    pub(crate) joined: HashMap<SegmentId, Option<Id>>,
    /// Removed segments with the end of what was removed.
    pub(crate) hidden: HashMap<SegmentId, Behind>,
    pub(crate) kinds: HashMap<SegmentId, &'a str>,
    pub(crate) attributes: HashMap<SegmentId, BTreeMap<u16, &'a str>>,
    /// Kind each text began with.
    pub(crate) first_kinds: HashMap<u64, &'a str>,
}

impl<'a> Latest<'a> {
    pub(crate) fn read(key: StateKey, effects: &[Effect<'a>]) -> Self {
        let mut out = Self::default();
        for effect in effects {
            if let Change::New { kind, .. } = effect.change {
                let own = SegmentId::start(text_of_entry(key, effect.order.1));
                out.first_kinds.insert(own.text, kind);
                if !effect.is_on {
                    // Gone, unless there is text in it.
                    let through = Behind {
                        segment: own,
                        char: None,
                    };
                    out.hidden.insert(own, through);
                }
            }
            if !effect.is_on {
                continue;
            }
            match effect.change {
                Change::Join { segment, .. } => {
                    out.joined.insert(*segment, Some(effect.order.1));
                }
                Change::Part { segment } => {
                    out.joined.insert(*segment, None);
                }
                Change::Hide { segment, through } => {
                    out.hidden.insert(*segment, *through);
                }
                Change::Kind { segment, kind } => {
                    out.kinds.insert(*segment, kind);
                }
                Change::Attribute {
                    segment,
                    name,
                    value,
                } => {
                    let own = out.attributes.entry(*segment).or_default();
                    match value {
                        Some(value) => own.insert(*name, value),
                        None => own.remove(name),
                    };
                }
                Change::New { .. }
                | Change::Put { .. }
                | Change::Replace { .. }
                | Change::Accept { .. } => {}
            }
        }
        out
    }

    pub(crate) fn is_joined(&self, segment: SegmentId) -> bool {
        matches!(self.joined.get(&segment), Some(Some(_)))
    }
}
