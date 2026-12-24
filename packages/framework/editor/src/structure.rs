//! From the log and the texts to blocks.
//!
//! Every segment ends up in exactly one place: in one block, or among the removed ones. That does
//! not depend on well-behaved entries: whatever refers to something unknown, or to itself in a
//! circle, gives way, and what cannot be reached from the start of the document comes at its end.

use core::ops::Range;
use std::collections::{BTreeMap, HashMap};

use nativeview_sync::{StateKey, SyncDoc};

use crate::build::{Builder, Part};
use crate::log::{self, Aspect, Change, Id, Order, SegmentId};

/// Visible part of a text that belongs to a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Identity.
    pub id: SegmentId,
    /// Its bytes in the text.
    pub range: Range<usize>,
}

/// One block of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Identity: the segment it begins with. Splitting leaves it with the front part.
    pub id: SegmentId,
    /// Application-defined kind.
    pub kind: String,
    /// Application-defined attributes.
    pub attributes: BTreeMap<u16, String>,
    /// Its text, in order. More than one after blocks were joined.
    pub segments: Vec<Segment>,
    /// The block this one was split off, wherever that is now.
    pub split_from: Option<SegmentId>,
}

impl Block {
    /// Length of its text in bytes.
    pub fn len(&self) -> usize {
        self.segments.iter().map(|s| s.range.len()).sum()
    }

    /// Returns `true` when it has no visible text.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Its text.
    pub fn text(&self, doc: &SyncDoc) -> String {
        let piece = |s: &Segment| {
            let text = doc.read_text(s.id.text_key());
            text.map_or("", |t| &t.as_str()[s.range.clone()])
        };
        self.segments.iter().map(piece).collect()
    }

    /// The segment and the offset in its text for text typed at `offset`. Between two segments that
    /// is the end of the first one, so typing on stays with what it continues.
    pub(crate) fn locate(&self, offset: usize) -> Option<(usize, usize)> {
        let mut before = 0;
        for (ix, segment) in self.segments.iter().enumerate() {
            if offset <= before + segment.range.len() {
                return Some((ix, segment.range.start + offset - before));
            }
            before += segment.range.len();
        }
        None
    }

    /// The parts of its segments that `range` covers: `(segment, bytes in its text)`.
    pub(crate) fn cut(&self, range: Range<usize>) -> Vec<(SegmentId, Range<usize>)> {
        let mut out = Vec::new();
        let mut before = 0;
        for segment in &self.segments {
            let len = segment.range.len();
            let from = range.start.clamp(before, before + len) - before;
            let to = range.end.clamp(before, before + len) - before;
            if from < to {
                let start = segment.range.start;
                out.push((segment.id, start + from..start + to));
            }
            before += len;
        }
        out
    }
}

/// All blocks of a document at one moment.
#[derive(Debug, Clone, Default)]
pub struct Structure {
    /// The blocks in document order.
    pub blocks: Vec<Block>,
    /// Segments of removed blocks.
    pub removed: Vec<SegmentId>,
    /// Entries a newer version wrote and this one cannot read. They stay in the document.
    pub unknown_entries: usize,
    pub(crate) next_rank: u64,
    pub(crate) latest: HashMap<Aspect, (Id, Change)>,
    /// Where each segment stands: an entry of the log.
    pub(crate) slots: HashMap<SegmentId, Id>,
    first_kinds: HashMap<u64, String>,
    /// Block of every segment that is in one.
    homes: HashMap<SegmentId, usize>,
}

impl Structure {
    /// Reads the blocks of the document `key`.
    pub fn read(doc: &SyncDoc, key: StateKey) -> Self {
        let (entries, unknown_entries) = log::read(doc, key);
        let own = |order: &Order| SegmentId {
            text: log::text_of_entry(key, order.1),
            separator: None,
        };
        let mut latest: HashMap<Aspect, (Id, Change)> = HashMap::new();
        let mut first_kinds = HashMap::new();
        for (order, change) in &entries {
            if let Change::New { kind, .. } = change {
                first_kinds.insert(own(order).text, kind.clone());
            }
            latest.insert(change.aspect(own(order)), (order.1, change.clone()));
        }
        let builder = Builder::new(doc, &entries, &latest, own);
        let order = builder.walk();
        let gone = builder.hidden(&latest);
        let mut out = Self {
            unknown_entries,
            next_rank: entries.last().map_or(1, |((rank, _), _)| rank + 1),
            slots: builder.standing(),
            latest,
            first_kinds,
            ..Self::default()
        };
        out.fill(&builder, &order, &gone);
        out
    }

    fn fill(&mut self, builder: &Builder<'_>, order: &[usize], gone: &[bool]) {
        let parts = &builder.parts.all;
        let children = builder.children();
        for &head in order {
            let segments = builder.content(head, &children);
            if segments
                .iter()
                .all(|&s| gone[s] && parts[s].range.is_empty())
            {
                self.removed.extend(segments.iter().map(|&s| parts[s].id));
                continue;
            }
            for &s in &segments {
                self.homes.insert(parts[s].id, self.blocks.len());
            }
            let id = parts[head].id;
            let attributes =
                self.latest
                    .iter()
                    .filter_map(|(aspect, (_, change))| match (aspect, change) {
                        (
                            Aspect::Attribute(of, name),
                            Change::Attribute {
                                value: Some(value), ..
                            },
                        ) if *of == id => Some((*name, value.clone())),
                        _ => None,
                    });
            self.blocks.push(Block {
                id,
                kind: self.kind_of(parts, head),
                attributes: attributes.collect(),
                segments: segments
                    .iter()
                    .map(|&s| Segment {
                        id: parts[s].id,
                        range: parts[s].range.clone(),
                    })
                    .collect(),
                split_from: parts[head].before.map(|b| parts[b].id),
            });
        }
    }

    /// Kind of the block that begins with `head`. One that was split off and got none has the kind
    /// of the text before it.
    fn kind_of(&self, parts: &[Part], mut head: usize) -> String {
        loop {
            let id = parts[head].id;
            if let Some((_, Change::Kind { kind, .. })) = self.latest.get(&Aspect::Kind(id)) {
                return kind.clone();
            }
            match parts[head].before {
                Some(before) => head = before,
                None => return self.first_kind(id),
            }
        }
    }

    fn first_kind(&self, id: SegmentId) -> String {
        self.first_kinds.get(&id.text).cloned().unwrap_or_default()
    }

    /// Index of the block that has the segment `id`, wherever that is now.
    ///
    /// This is how a reference to a block survives: after a join, the id of the rear block leads to
    /// the block that has its text.
    pub fn block_of(&self, id: SegmentId) -> Option<usize> {
        self.homes.get(&id).copied()
    }
}
