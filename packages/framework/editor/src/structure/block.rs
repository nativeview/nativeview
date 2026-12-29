//! [`Block`], [`Segment`], and helpers for reading block text, formatting, and open-new passages.

use core::ops::Range;
use std::collections::BTreeMap;

use nativeview_crdt::text::{IdSpan, TextMark, TextMarkSpan};
use nativeview_crdt::{CrdtValue, PeerId, TextSeq};
use nativeview_sync::SyncDoc;

use crate::log::{Id, Latest, SegmentId};
use crate::parts::Part;
use crate::replace::{
    ChoiceIndex, OpenPassage, Version, VersionPart, author_withdraw_deletes, push_unique_peer,
    without,
};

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
    /// Crossing formatting inherited from enclosing text(s) across replaced passages.
    pub(crate) inherited_marks: Vec<TextMark>,
}

impl Segment {
    pub(super) fn text<'a>(&self, doc: &'a SyncDoc) -> &'a str {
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

    /// Effective formatting spans across the settled text of this block, including crossing
    /// formatting inherited from enclosing texts over replaced passages.
    pub fn marks(&self, doc: &SyncDoc) -> Vec<TextMarkSpan> {
        let mut by_kind: BTreeMap<u16, Vec<TextMarkSpan>> = BTreeMap::new();
        let mut before = 0usize;
        for seg in &self.segments {
            let len = seg.range.len();
            if len > 0
                && let Some(text) = doc.read_text(seg.id.text_key())
            {
                let extra: Vec<&TextMark> = seg.inherited_marks.iter().collect();
                for span in text.mark_spans_with_extra(seg.range.clone(), &extra) {
                    let start = before + span.start - seg.range.start;
                    let end = before + span.end - seg.range.start;
                    let list = by_kind.entry(span.kind).or_default();
                    if let Some(last) = list.last_mut()
                        && last.end == start
                        && last.value == span.value
                    {
                        last.end = end;
                    } else {
                        list.push(TextMarkSpan {
                            start,
                            end,
                            kind: span.kind,
                            value: span.value,
                        });
                    }
                }
            }
            before += len;
        }
        let mut out: Vec<TextMarkSpan> = by_kind.into_values().flatten().collect();
        out.sort_by_key(|s| (s.start, s.kind));
        out
    }

    /// Where the formatting `kind` covers characters its author wrote, in offsets of the block.
    /// Meant for kinds that say where text comes from ([`crate::Schema::with_origin`]).
    pub fn marked(&self, doc: &SyncDoc, kind: u16) -> Vec<(Range<usize>, CrdtValue)> {
        let whole = |text: &TextSeq, range, _: &[&TextMark]| text.marks_on_own_text(kind, range);
        self.marks_in(doc, 0..self.len(), whole)
    }

    /// Marks that `find` returns for the segments in a range, in offsets from its start.
    pub(crate) fn marks_in(
        &self,
        doc: &SyncDoc,
        range: Range<usize>,
        find: impl Fn(&TextSeq, Range<usize>, &[&TextMark]) -> Vec<TextMarkSpan>,
    ) -> Vec<(Range<usize>, CrdtValue)> {
        let mut out: Vec<(Range<usize>, CrdtValue)> = Vec::new();
        let mut before = 0;
        for seg in &self.segments {
            let len = seg.range.len();
            let from = range.start.clamp(before, before + len) - before;
            let to = range.end.clamp(before, before + len) - before;
            if from < to {
                let bytes = seg.range.start + from..seg.range.start + to;
                if let Some(text) = doc.read_text(seg.id.text_key()) {
                    let extra: Vec<&TextMark> = seg.inherited_marks.iter().collect();
                    let seg_offset = before + from - range.start;
                    for mark in find(text, bytes.clone(), &extra) {
                        let start = seg_offset + mark.start - bytes.start;
                        let end = seg_offset + mark.end - bytes.start;
                        match out.last_mut() {
                            Some((last, value)) if last.end == start && *value == mark.value => {
                                last.end = end;
                            }
                            _ => out.push((start..end, mark.value)),
                        }
                    }
                }
            }
            before += len;
        }
        out
    }

    /// Offsets of the open passages.
    pub(crate) fn open_at(&self) -> impl Iterator<Item = usize> + '_ {
        let start = |ix: usize| self.segments[..ix].iter().map(|s| s.range.len()).sum();
        self.open.iter().map(move |open| start(open.at))
    }

    /// The segment and the offset in its text for text typed at `offset`.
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

pub(super) fn build_open_new_passage(
    doc: &SyncDoc,
    log_slot: nativeview_crdt::says::Slot,
    birth_id: Id,
    segments: &[usize],
    parts: &[Part],
    choices: &ChoiceIndex,
) -> OpenPassage {
    let mut vparts = Vec::new();
    let mut authors = Vec::new();
    for &s in segments {
        let p = &parts[s];
        let undo_deletes = author_withdraw_deletes(doc, log_slot, birth_id, p.id.text_key());
        let chars: Vec<IdSpan> = doc
            .read_text(p.id.text_key())
            .map_or_else(Vec::new, |seq| {
                let all = seq.chars_between(&p.start, &p.end);
                let gone: Vec<IdSpan> = seq
                    .deletes_on(&all)
                    .into_iter()
                    .filter(|d| !without(&[d.ops], &undo_deletes).is_empty())
                    .flat_map(|d| d.chars)
                    .collect();
                without(&all, &gone)
            });
        for span in &chars {
            push_unique_peer(&mut authors, span.id.peer);
        }
        vparts.push(VersionPart {
            text: p.id.text,
            chars,
            breaks: false,
            inherited: p.inherited_marks.clone(),
        });
    }
    if authors.is_empty() {
        authors.push(PeerId(birth_id.peer));
    }
    let mut keep_chosen = Vec::new();
    let mut drop_chosen = Vec::new();
    for say in doc.says().standing(log_slot, birth_id.into()) {
        if say.on {
            push_unique_peer(&mut keep_chosen, say.op.peer);
        } else {
            push_unique_peer(&mut drop_chosen, say.op.peer);
        }
    }
    for &(_, author, place, version, _) in &choices.active {
        if place == birth_id {
            if version == Some(birth_id) {
                push_unique_peer(&mut keep_chosen, author);
            } else if version.is_none() {
                push_unique_peer(&mut drop_chosen, author);
            }
        }
    }
    OpenPassage {
        id: birth_id,
        at: 0,
        versions: vec![
            Version {
                id: Some(birth_id),
                authors,
                chosen_by: keep_chosen,
                parts: vparts,
                is_open: false,
            },
            Version {
                id: None,
                authors: Vec::new(),
                chosen_by: drop_chosen,
                parts: Vec::new(),
                is_open: false,
            },
        ],
    }
}

pub(super) fn segment(part: &Part) -> Segment {
    Segment {
        id: part.id,
        range: part.range.clone(),
        replaces: part.replaces,
        next: part.next,
        inherited_marks: part.inherited_marks.clone(),
    }
}

/// Kind of the block that begins with `head`.
pub(super) fn kind_of<'a>(latest: &Latest<'a>, parts: &[Part], mut head: usize) -> &'a str {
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
