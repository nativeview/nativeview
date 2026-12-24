//! From the log and the texts to blocks.
//!
//! Every segment ends up in exactly one place: in one block, or among the removed ones. That does
//! not depend on well-behaved entries: whatever refers to something unknown, or to itself in a
//! circle, gives way, and what cannot be reached from the start of the document comes at its end.

use core::ops::Range;
use std::collections::{BTreeMap, HashMap, HashSet};

use nativeview_crdt::text::{PassageState, TextMarkSpan};
use nativeview_crdt::{CrdtValue, TextSeq};
use nativeview_sync::{StateKey, SyncDoc};

use crate::build::Builder;
use crate::log::{self, Aspect, Change, Id, Logged, Order, SegmentId};
use crate::parts::{Part, Parts, Source};
use crate::replace::{self, OpenPassage, Replacement};
use crate::suggest::{SuggestedEdit, SuggestedPart, Suggestion, SuggestionStatus};

/// Visible part of a text that belongs to a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Identity.
    pub id: SegmentId,
    /// Its bytes in the text.
    pub range: Range<usize>,
    /// Text typed at its start belongs to it, not to what stands before.
    pub(crate) replaces: bool,
    /// The segment behind it in its own text.
    pub(crate) next: Option<SegmentId>,
}

impl Segment {
    fn text<'a>(&self, doc: &'a SyncDoc) -> &'a str {
        let text = doc.read_text(self.id.text_key());
        text.map_or("", |t| &t.as_str()[self.range.clone()])
    }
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
    /// Places where several versions of a passage stand side by side. Their text is not part of the
    /// text of the block.
    pub open: Vec<OpenPassage>,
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

    /// Its text. Passages that are open ([`Self::open`]) are missing in it: offsets in a block count
    /// only what is settled. To show or export the block, use [`Self::text_with_versions`].
    pub fn text(&self, doc: &SyncDoc) -> String {
        self.segments.iter().map(|s| s.text(doc)).collect()
    }

    /// Its text with all versions of every open passage, `within {30|7 working} days`, and whether
    /// that is all of it ([`crate::Version::text`]).
    pub fn text_with_versions(&self, doc: &SyncDoc) -> (String, bool) {
        let (mut out, mut complete) = (String::new(), true);
        for ix in 0..=self.segments.len() {
            for open in self.open.iter().filter(|open| open.at == ix) {
                let texts = open.versions.iter().map(|v| v.text(doc));
                let (versions, known): (Vec<String>, Vec<bool>) = texts.unzip();
                complete &= !known.contains(&false);
                out.push('{');
                out.push_str(&versions.join("|"));
                out.push('}');
            }
            if let Some(segment) = self.segments.get(ix) {
                out.push_str(segment.text(doc));
            }
        }
        (out, complete)
    }

    /// Where the formatting `kind` covers characters its author wrote, in offsets of the block.
    /// Meant for kinds that say where text comes from ([`crate::Schema::with_origin`]).
    pub fn marked(&self, doc: &SyncDoc, kind: u16) -> Vec<(Range<usize>, CrdtValue)> {
        let whole = |text: &TextSeq, range| text.marks_on_own_text(kind, range);
        self.marks_in(doc, 0..self.len(), whole)
    }

    /// Marks that `find` returns for the segments in a range, in offsets from its start.
    pub(crate) fn marks_in(
        &self,
        doc: &SyncDoc,
        range: Range<usize>,
        find: impl Fn(&TextSeq, Range<usize>) -> Vec<TextMarkSpan>,
    ) -> Vec<(Range<usize>, CrdtValue)> {
        let mut out: Vec<(Range<usize>, CrdtValue)> = Vec::new();
        let mut before = 0;
        for (segment, bytes) in self.cut(range) {
            if let Some(text) = doc.read_text(segment.text_key()) {
                for mark in find(text, bytes.clone()) {
                    let at = |offset: usize| before + offset - bytes.start;
                    let (start, end) = (at(mark.start), at(mark.end));
                    match out.last_mut() {
                        Some((last, value)) if last.end == start && *value == mark.value => {
                            last.end = end;
                        }
                        _ => out.push((start..end, mark.value)),
                    }
                }
            }
            before += bytes.len();
        }
        out
    }

    /// Offsets of the open passages.
    pub(crate) fn open_at(&self) -> impl Iterator<Item = usize> + '_ {
        let start = |ix: usize| self.segments[..ix].iter().map(|s| s.range.len()).sum();
        self.open.iter().map(move |open| start(open.at))
    }

    /// The segment and the offset in its text for text typed at `offset`. Between two segments that
    /// is the end of the first one, so typing on stays with what it continues. Text that replaces a
    /// passage takes what is typed at both its ends: next to it, the old passage still has its
    /// place.
    pub(crate) fn locate(&self, offset: usize) -> Option<(usize, usize)> {
        let mut before = 0;
        let mut found = None;
        for (ix, segment) in self.segments.iter().enumerate() {
            if offset <= before + segment.range.len() && (found.is_none() || segment.replaces) {
                found = Some((ix, segment.range.start + offset - before));
            }
            before += segment.range.len();
            if before > offset {
                break;
            }
        }
        found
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
    /// Segments that are not shown: passages somebody replaced, and versions of open ones.
    pub replaced: Vec<SegmentId>,
    /// What people have suggested, decided or not, oldest first.
    pub suggestions: Vec<Suggestion>,
    /// Entries a newer version wrote and this one cannot read. They stay in the document.
    pub unknown_entries: usize,
    pub(crate) next_rank: u64,
    pub(crate) latest: HashMap<Aspect, (Id, Change)>,
    /// Where each segment stands: an entry of the log.
    pub(crate) slots: HashMap<SegmentId, Id>,
    pub(crate) replacements: Vec<Replacement>,
    /// Replacements and suggested entries in effect.
    voiced: HashSet<Id>,
    /// Segments of replaced passages, with the replacements that cover them.
    covered: Vec<(Segment, Vec<Id>)>,
    first_kinds: HashMap<u64, String>,
    /// Block of every segment that is in one.
    homes: HashMap<SegmentId, usize>,
}

impl Structure {
    /// Reads the blocks of the document `key`.
    pub fn read(doc: &SyncDoc, key: StateKey) -> Self {
        let (logged, unknown_entries) = log::read(doc, key);
        let voices = log::voices(&logged);
        let entries = log::in_effect(doc, key, &logged, &voices);
        let own = |order: &Order| SegmentId::start(log::text_of_entry(key, order.1));
        let mut latest: HashMap<Aspect, (Id, Change)> = HashMap::new();
        let mut first_kinds = HashMap::new();
        for (order, change) in &entries {
            if let Change::New { kind, .. } = change {
                first_kinds.insert(own(order).text, kind.clone());
            }
            if let Some(aspect) = change.aspect(own(order)) {
                latest.insert(aspect, (order.1, change.clone()));
            }
        }
        for ((_, id), entry) in &logged {
            if entry.suggested.is_some() {
                // Nobody has decided yet.
                let waits = Change::Reopen { entry: *id };
                let none = latest.get(&Aspect::Declined(*id)).is_none();
                if none {
                    latest.insert(Aspect::Declined(*id), (*id, waits));
                }
            }
        }
        let replacements = replace::read(doc, key, &logged, &voices);
        let source = Source {
            doc,
            key,
            replacements: &replacements,
            empty: TextSeq::new(),
        };
        let is_joined = |id| {
            let last = latest.get(&Aspect::Joined(id));
            matches!(last, Some((_, Change::Join { .. })))
        };
        let parts = Parts::read(&source, &entries, is_joined);
        let builder = Builder::new(doc, parts, &entries, &latest, own);
        let order = builder.walk();
        let gone = builder.hidden(&latest);
        let mut out = Self {
            unknown_entries,
            next_rank: logged.last().map_or(1, |((rank, _), _)| rank + 1),
            slots: builder.standing(),
            latest,
            first_kinds,
            voiced: voices.keys().copied().collect(),
            ..Self::default()
        };
        out.replacements.clone_from(&replacements);
        out.fill(&builder, &order, &gone);
        out.read_suggestions(&source, &builder.parts, &logged, &voices);
        out
    }

    fn fill(&mut self, builder: &Builder<'_>, order: &[usize], gone: &[bool]) {
        let parts = &builder.parts.all;
        let children = builder.children();
        for &head in order {
            let segments = builder.content(head, &children);
            let open: Vec<OpenPassage> = builder
                .parts
                .open
                .iter()
                .filter_map(|(behind, open)| {
                    let at = segments.iter().position(|s| s == behind)? + 1;
                    Some(OpenPassage { at, ..open.clone() })
                })
                .collect();
            let is_gone = |&s: &usize| gone[s] && parts[s].range.is_empty();
            if open.is_empty() && segments.iter().all(is_gone) {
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
                segments: segments.iter().map(|&s| segment(&parts[s])).collect(),
                split_from: parts[head].before.map(|b| parts[b].id),
                open,
            });
        }
        for (ix, part) in parts.iter().enumerate().filter(|(_, p)| p.dropped) {
            self.replaced.push(part.id);
            let covers = part.covers.iter().map(|&r| self.replacements[r].id);
            self.covered.push((segment(part), covers.collect()));
            // What named the old passage leads to what stands there now.
            if let Some(&home) = self.homes.get(&parts[builder.parts.shown(ix)].id) {
                self.homes.insert(part.id, home);
            }
        }
    }

    /// The segments of the passage that `replacement` replaces.
    pub(crate) fn inside(&self, replacement: Id) -> Vec<Segment> {
        let covered = self.covered.iter();
        let own = covered.filter(|(_, covers)| covers.contains(&replacement));
        own.map(|(segment, _)| segment.clone()).collect()
    }

    /// Whether the entry `id`, a replacement or a suggestion, is in effect.
    pub(crate) fn is_in_effect(&self, id: Id) -> bool {
        self.voiced.contains(&id)
    }

    fn read_suggestions(
        &mut self,
        source: &Source<'_>,
        parts: &Parts,
        logged: &[Logged],
        voices: &HashMap<Id, Vec<(Order, &Change)>>,
    ) {
        let mut at: HashMap<Id, usize> = HashMap::new();
        let mut at_part: HashMap<Id, u32> = HashMap::new();
        for ((_, id), entry) in logged {
            let Some(suggested) = entry.suggested else {
                continue;
            };
            let first = suggested.first.unwrap_or(*id);
            let ix = *at.entry(first).or_insert_with(|| {
                self.suggestions.push(Suggestion {
                    id: first,
                    parts: Vec::new(),
                });
                self.suggestions.len() - 1
            });
            let text = StateKey(log::text_of_entry(source.key, *id));
            // The entries of a part follow each other. An earlier part can be missing.
            let part = self.suggestions[ix].parts.last_mut();
            if let Some(part) = part.filter(|_| at_part.get(&first) == Some(&suggested.part)) {
                part.entries.push(*id);
                match (&mut part.edit, &entry.change) {
                    (SuggestedEdit::Insert { blocks }, Change::New { kind, .. }) => {
                        blocks.push((kind.clone(), text));
                    }
                    (edit, Change::Hide { segment, .. }) => {
                        *edit = SuggestedEdit::Remove { block: *segment };
                    }
                    _ => {}
                }
                continue;
            }
            let mut passage = PassageState::Same;
            let edit = match &entry.change {
                Change::New { kind, .. } => SuggestedEdit::Insert {
                    blocks: vec![(kind.clone(), text)],
                },
                Change::Kind { segment, kind } => SuggestedEdit::SetKind {
                    block: *segment,
                    kind: kind.clone(),
                },
                Change::Replace { .. } => {
                    let own = source.replacements.iter().position(|r| r.id == *id);
                    let is_joined = |id| {
                        let last = self.latest.get(&Aspect::Joined(id));
                        matches!(last, Some((_, Change::Join { .. })))
                    };
                    passage =
                        own.map_or(PassageState::Changed, |r| parts.state(source, r, is_joined));
                    let place = own.and_then(|r| parts.place_of(source, r));
                    let place = place.and_then(|p| self.block_of(parts.all[p].id));
                    SuggestedEdit::Rewrite {
                        block: place.map(|ix| self.blocks[ix].id),
                        text,
                    }
                }
                _ => continue,
            };
            at_part.insert(first, suggested.part);
            let declined = self.latest.get(&Aspect::Declined(*id));
            let status = if voices.contains_key(id) {
                SuggestionStatus::Accepted
            } else if matches!(declined, Some((_, Change::Decline { .. }))) {
                SuggestionStatus::Declined
            } else {
                SuggestionStatus::Open
            };
            self.suggestions[ix].parts.push(SuggestedPart {
                edit,
                status,
                passage,
                entries: vec![*id],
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

fn segment(part: &Part) -> Segment {
    Segment {
        id: part.id,
        range: part.range.clone(),
        replaces: part.replaces,
        next: part.next,
    }
}
