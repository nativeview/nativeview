//! From the log and the texts to blocks.
//!
//! Every segment ends up in exactly one place: in one block, or among the removed ones. That does
//! not depend on well-behaved entries: whatever refers to something unknown, or to itself in a
//! circle, gives way, and what cannot be reached from the start of the document comes at its end.

use core::ops::Range;
use std::collections::{BTreeMap, HashMap};

use nativeview_crdt::text::{PassageState, TextMarkSpan};
use nativeview_crdt::{CrdtValue, TextSeq};
use nativeview_sync::{StateKey, SyncDoc};

use crate::build::Builder;
use crate::log::{self, Change, Id, Latest, Logged, Order, SegmentId, Voices};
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
    /// Where each segment stands: an entry of the log.
    pub(crate) slots: HashMap<SegmentId, Id>,
    pub(crate) replacements: Vec<Replacement>,
    /// Segments of replaced passages, with the replacements that cover them.
    covered: Vec<(Segment, Vec<Id>)>,
    /// Block of every segment that is in one.
    homes: HashMap<SegmentId, usize>,
    /// Text keys that participate in any replacement or suggestion (excluded from O(1) text-only
    /// incremental updates).
    replacement_texts: std::collections::HashSet<u64>,
    /// Segments marked hidden (`gone[s]`) that currently remain visible only because they still
    /// contain text; if any such text becomes empty, full rebuild removes the block.
    hidden_segments: std::collections::HashSet<SegmentId>,
}

impl Structure {
    /// Reads the blocks of the document `key`.
    pub fn read(doc: &SyncDoc, key: StateKey) -> Self {
        let (logged, unknown_entries) = log::read(doc, key);
        let voices = log::voices(&logged);
        let effects = log::effects(doc, key, &logged, &voices);
        let own = |order: &Order| SegmentId::start(log::text_of_entry(key, order.1));
        let latest = Latest::read(key, &effects);
        let replacements = replace::read(doc, key, &logged, &voices);
        let source = Source {
            doc,
            key,
            replacements: &replacements,
            empty: TextSeq::new(),
        };
        let parts = Parts::read(&source, &effects, |id| latest.is_joined(id));
        let builder = Builder::new(doc, parts, &effects, &latest, own);
        let order = builder.walk();
        let gone = builder.hidden(&latest);
        let mut replacement_texts = std::collections::HashSet::new();
        for r in &replacements {
            replacement_texts.insert(log::text_of_entry(key, r.id));
            for stretch in &r.stretches {
                replacement_texts.insert(stretch.text);
            }
        }
        let mut out = Self {
            unknown_entries,
            slots: builder.standing(),
            replacement_texts,
            ..Self::default()
        };
        out.replacements.clone_from(&replacements);
        out.fill(&builder, &latest, &order, &gone);
        out.read_suggestions(&source, &builder.parts, &latest, &logged, &voices);
        out
    }

    /// Incrementally updates `self` in place when the structure log and statements are unchanged
    /// and only the text slots in `changed_texts` were mutated. Returns `true` if updated in
    /// O(`changed_texts.len()`), or `false` when a full [`Self::read`] is required (e.g. a
    /// separator, replacement, or hidden/removed block was touched).
    pub(crate) fn try_update_texts(&mut self, doc: &SyncDoc, changed_texts: &[StateKey]) -> bool {
        for &tk in changed_texts {
            let raw = tk.raw();
            if self.replacement_texts.contains(&raw) {
                return false;
            }
            let Some(&block_ix) = self.homes.get(&SegmentId::start(raw)) else {
                // Text might belong to a removed block becoming visible again, or a new block.
                return false;
            };
            let Some(block) = self.blocks.get_mut(block_ix) else {
                return false;
            };
            let Some(seg) = block
                .segments
                .iter_mut()
                .find(|s| s.id == SegmentId::start(raw))
            else {
                return false;
            };
            // Multi-segment (split) texts fall back to full read so separator offsets stay exact.
            if seg.next.is_some() {
                return false;
            }
            let text_str = doc.read_text(tk).map_or("", |t| t.as_str());
            if text_str.contains(crate::SEPARATOR) {
                return false;
            }
            if text_str.is_empty() && self.hidden_segments.contains(&seg.id) {
                return false;
            }
            seg.range = 0..text_str.len();
        }
        true
    }

    fn fill(&mut self, builder: &Builder<'_>, latest: &Latest<'_>, order: &[usize], gone: &[bool]) {
        let parts = &builder.parts.all;
        let children = builder.children();
        let mut open_by_behind: HashMap<usize, Vec<OpenPassage>> = HashMap::new();
        for (behind, open) in &builder.parts.open {
            open_by_behind.entry(*behind).or_default().push(open.clone());
        }
        for &head in order {
            let segments = builder.content(head, &children);
            let mut open: Vec<OpenPassage> = Vec::new();
            if !open_by_behind.is_empty() {
                for (pos, seg_ix) in segments.iter().enumerate() {
                    if let Some(list) = open_by_behind.get(seg_ix) {
                        for p in list {
                            open.push(OpenPassage {
                                at: pos + 1,
                                ..p.clone()
                            });
                        }
                    }
                }
            }
            let is_gone = |&s: &usize| gone[s] && parts[s].range.is_empty();
            if open.is_empty() && segments.iter().all(is_gone) {
                self.removed.extend(segments.iter().map(|&s| parts[s].id));
                continue;
            }
            for &s in &segments {
                self.homes.insert(parts[s].id, self.blocks.len());
                if gone[s] {
                    self.hidden_segments.insert(parts[s].id);
                }
            }
            let id = parts[head].id;
            let attributes = latest.attributes.get(&id).into_iter().flatten();
            self.blocks.push(Block {
                id,
                kind: kind_of(latest, parts, head).to_owned(),
                attributes: attributes
                    .map(|(&name, &value)| (name, value.to_owned()))
                    .collect(),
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

    fn read_suggestions(
        &mut self,
        source: &Source<'_>,
        parts: &Parts,
        latest: &Latest<'_>,
        logged: &[Logged],
        voices: &Voices<'_>,
    ) {
        let mut at: HashMap<Id, usize> = HashMap::new();
        let mut at_part: HashMap<Id, u32> = HashMap::new();
        let replacement_by_id: HashMap<Id, usize> = source
            .replacements
            .iter()
            .enumerate()
            .map(|(ix, r)| (r.id, ix))
            .collect();
        for Logged {
            order: (_, id),
            entry,
            is_on,
        } in logged
        {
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
                    let own = replacement_by_id.get(id).copied();
                    let is_joined = |id| latest.is_joined(id);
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
            let status = if voices.contains_key(id) {
                SuggestionStatus::Accepted
            } else if *is_on {
                SuggestionStatus::Open
            } else {
                SuggestionStatus::Declined
            };
            self.suggestions[ix].parts.push(SuggestedPart {
                edit,
                status,
                passage,
                entries: vec![*id],
            });
        }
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

/// Kind of the block that begins with `head`. One that was split off and got none has the kind of the
/// text before it.
fn kind_of<'a>(latest: &Latest<'a>, parts: &[Part], mut head: usize) -> &'a str {
    loop {
        let id = parts[head].id;
        if let Some(kind) = latest.kinds.get(&id) {
            return kind;
        }
        match parts[head].before {
            Some(before) => head = before,
            None => {
                return latest
                    .first_kinds
                    .get(&id.text)
                    .copied()
                    .unwrap_or_default();
            }
        }
    }
}
