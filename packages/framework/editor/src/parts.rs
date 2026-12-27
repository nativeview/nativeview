//! Texts cut into segments, and the order in which they are read: where a passage was replaced, the
//! text that replaces it stands in its place.

use core::ops::Range;
use std::collections::{HashMap, HashSet};

use nativeview_crdt::text::{IdSpan, PassageState, TextAnchor, TextSeq};
use nativeview_sync::{StateKey, SyncDoc};

use crate::log::{Behind, Change, Effect, Id, SegmentId, Stretch, text_of_entry};
use crate::parts_cut::{Begin, Key, deletes_of, points, unsplit};
use crate::replace::{OpenPassage, Replacement, Version, VersionPart, holds, joined, without};

pub(crate) struct Part {
    pub(crate) id: SegmentId,
    pub(crate) range: Range<usize>,
    /// What is read before it.
    pub(crate) before: Option<usize>,
    /// The segment behind it in its own text.
    pub(crate) next: Option<SegmentId>,
    /// It begins a text that replaces a passage: what is typed right in front belongs to it.
    pub(crate) replaces: bool,
    /// It begins a text that was put behind a passage.
    follows: bool,
    /// Not shown where it stands: replaced, or a version of an open passage.
    pub(crate) dropped: bool,
    begin: Begin,
    /// The split that made it was undone.
    is_undone: bool,
    start: TextAnchor,
    end: TextAnchor,
    /// Replacements that stand and cover it.
    pub(crate) covers: Vec<usize>,
}

impl Part {
    /// Continues what stands before it unless an entry says otherwise.
    pub(crate) fn continues(&self) -> bool {
        self.replaces
            || self.follows
            || self.is_undone
            || matches!(self.begin, Begin::Passage(..) | Begin::Behind(_))
    }

    /// Somebody split the text in front of it.
    fn is_split(&self) -> bool {
        self.begin == Begin::Separator && !self.is_undone
    }
}

/// All segments, and which one has a given character.
#[derive(Default)]
pub(crate) struct Parts {
    pub(crate) all: Vec<Part>,
    pub(crate) by_id: HashMap<SegmentId, usize>,
    /// First segment and points of each text.
    texts: HashMap<u64, (usize, Vec<Key>)>,
    /// Segments whose every place has been taken back.
    unsplit: HashSet<SegmentId>,
    /// All segments as they are read, replaced ones included.
    pub(crate) flow: Vec<usize>,
    /// Part of `flow` that each replacement brought.
    brought: HashMap<usize, Range<usize>>,
    /// Open passages with the segment they stand behind.
    pub(crate) open: Vec<(usize, OpenPassage)>,
}

pub(crate) struct Source<'a> {
    pub(crate) doc: &'a SyncDoc,
    pub(crate) key: StateKey,
    pub(crate) replacements: &'a [Replacement],
    /// What a text says that this replica does not have.
    pub(crate) empty: TextSeq,
}

impl Source<'_> {
    /// A text nobody has typed in is an empty one. Whether this replica has made it yet depends on
    /// what it did itself, and nothing may depend on that.
    pub(super) fn text(&self, text: u64) -> &TextSeq {
        self.doc.read_text(StateKey(text)).unwrap_or(&self.empty)
    }

    fn text_of(&self, replacement: usize) -> u64 {
        text_of_entry(self.key, self.replacements[replacement].id)
    }
}

impl Parts {
    pub(crate) fn read(
        source: &Source<'_>,
        effects: &[Effect<'_>],
        is_joined: impl Fn(SegmentId) -> bool,
    ) -> Self {
        let mut named: HashMap<u64, Vec<Id>> = HashMap::new();
        for segment in effects.iter().filter_map(|effect| effect.change.segment()) {
            if segment.cut == 0 {
                named
                    .entry(segment.text)
                    .or_default()
                    .extend(segment.separator);
            }
        }
        let mut replacements_by_text: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
        for (r, replacement) in source.replacements.iter().enumerate() {
            for (k, stretch) in replacement.stretches.iter().enumerate() {
                replacements_by_text
                    .entry(stretch.text)
                    .or_default()
                    .push((r, k));
            }
        }
        let mut out = Self {
            unsplit: unsplit(effects),
            ..Self::default()
        };
        let mut roots: Vec<usize> = Vec::new();
        for effect in effects {
            if let Change::New { .. } = effect.change {
                roots.push(out.flow.len());
                out.add_text(
                    source,
                    &named,
                    &replacements_by_text,
                    text_of_entry(source.key, effect.order.1),
                );
            }
        }
        // A replacement whose passage is nowhere keeps its text as a block.
        for ix in 0..source.replacements.len() {
            if source.replacements[ix].stands() {
                roots.push(out.flow.len());
                out.add_text(source, &named, &replacements_by_text, source.text_of(ix));
            }
        }
        out.settle(source, &is_joined);
        out.connect(&roots);
        out
    }

    fn add_text(
        &mut self,
        source: &Source<'_>,
        named: &HashMap<u64, Vec<Id>>,
        replacements_by_text: &HashMap<u64, Vec<(usize, usize)>>,
        text: u64,
    ) {
        if self.texts.contains_key(&text) {
            return;
        }
        let points = points(
            source,
            named.get(&text).map_or(&[], Vec::as_slice),
            replacements_by_text.get(&text).map_or(&[], Vec::as_slice),
            text,
        );
        let len = source.text(text).len();
        let first = self.all.len();
        for (ix, point) in points.iter().enumerate() {
            let next = points.get(ix + 1);
            self.by_id.insert(point.id, first + ix);
            self.all.push(Part {
                id: point.id,
                range: point.bytes.end..next.map_or(len, |n| n.bytes.start),
                before: None,
                next: next.map(|n| n.id),
                replaces: false,
                follows: false,
                dropped: false,
                begin: point.begin,
                is_undone: point.bytes.is_empty() && self.unsplit.contains(&point.id),
                start: point.begins,
                end: next.map_or(TextAnchor::END, |n| n.ends),
                covers: Vec::new(),
            });
        }
        let keys = points.iter().map(|p| p.key).collect();
        self.texts.insert(text, (first, keys));
        let mut open: Vec<usize> = Vec::new();
        for ix in first..first + points.len() {
            match self.all[ix].begin {
                Begin::Passage(r, stretch)
                    if source.replacements[r].stands() && !source.replacements[r].is_beside =>
                {
                    let from = self.flow.len();
                    if stretch == 0 {
                        self.add_text(
                            source,
                            named,
                            replacements_by_text,
                            source.text_of(r),
                        );
                        if let Some(&start) = self.flow.get(from) {
                            self.all[start].replaces = true;
                            self.brought.insert(r, from..self.flow.len());
                        }
                    }
                    open.push(r);
                }
                Begin::Behind(r) => {
                    open.retain(|&o| o != r);
                    let own = &source.replacements[r];
                    let last = 2 * own.stretches.len() as u32;
                    if own.stands() && own.is_beside && self.all[ix].id.cut == last {
                        let from = self.flow.len();
                        self.add_text(
                            source,
                            named,
                            replacements_by_text,
                            source.text_of(r),
                        );
                        if let Some(&start) = self.flow.get(from) {
                            self.all[start].follows = true;
                        }
                    }
                }
                _ => {}
            }
            self.flow.push(ix);
            self.all[ix].covers.clone_from(&open);
        }
    }

    fn chars(&self, source: &Source<'_>, ix: usize) -> Vec<IdSpan> {
        let part = &self.all[ix];
        let text = source.text(part.id.text);
        text.chars_between(&part.start, &part.end)
    }

    /// Whether the passage of a replacement still says what it said. `None` for a passage whose
    /// place is unknown.
    pub(crate) fn state(
        &self,
        source: &Source<'_>,
        replacement: usize,
        is_joined: impl Fn(SegmentId) -> bool,
    ) -> PassageState {
        let mut now: Vec<IdSpan> = Vec::new();
        let mut same = true;
        let own = &source.replacements[replacement];
        for (k, stretch) in own.stretches.iter().enumerate() {
            let mut now_here: Vec<IdSpan> = Vec::new();
            for ix in self.between(own.id, stretch.text, k) {
                let part = &self.all[ix];
                if part.is_split() && !is_joined(part.id) {
                    return PassageState::Changed;
                }
                if !part.range.is_empty() {
                    let seen = source.text(stretch.text).passage(part.range.clone());
                    now_here.extend(seen.into_iter().flat_map(|p| p.chars));
                }
            }
            same &= joined(now_here.iter().copied()) == joined(stretch.chars());
            now.extend(now_here);
        }
        if same {
            return PassageState::Same;
        }
        let then = joined(own.stretches.iter().flat_map(Stretch::chars));
        if holds(&joined(now), &then) {
            PassageState::EdgeChanged
        } else {
            PassageState::Changed
        }
    }

    /// Segments of the stretch `k` of the passage that the entry `id` replaces.
    fn between(&self, id: Id, text: u64, k: usize) -> core::ops::Range<usize> {
        let cut = |cut: u32| {
            let segment = SegmentId {
                separator: Some(id),
                cut,
                ..SegmentId::start(text)
            };
            self.by_id.get(&segment).copied()
        };
        match (cut(2 * k as u32 + 1), cut(2 * k as u32 + 2)) {
            (Some(from), Some(to)) => from..to,
            _ => 0..0,
        }
    }

    /// The segment where the passage of a replacement stands.
    pub(crate) fn place_of(&self, source: &Source<'_>, replacement: usize) -> Option<usize> {
        let own = &source.replacements[replacement];
        let text = own.stretches.first()?.text;
        self.between(own.id, text, 0).next()
    }

    /// Decides for every replaced passage what is shown: the new text, or all versions.
    fn settle(&mut self, source: &Source<'_>, is_joined: &impl Fn(SegmentId) -> bool) {
        let covered: Vec<usize> = (0..self.all.len())
            .filter(|&ix| !self.all[ix].covers.is_empty())
            .collect();
        if covered.is_empty() {
            return;
        }
        let chars: HashMap<usize, Vec<IdSpan>> = covered
            .iter()
            .map(|&ix| (ix, self.chars(source, ix)))
            .collect();
        for &ix in &covered {
            self.all[ix].dropped = true;
        }
        // Index covered flow positions by replacement in one O(flow) pass instead of scanning
        // `self.flow` for every group (avoids O(groups * flow)).
        let mut flow_by_rep: Vec<Vec<(usize, usize)>> = vec![Vec::new(); source.replacements.len()];
        for (pos, &ix) in self.flow.iter().enumerate() {
            for &r in &self.all[ix].covers {
                flow_by_rep[r].push((pos, ix));
            }
        }
        for group in self.groups(source, &covered, &chars) {
            let mut passage_pairs: Vec<(usize, usize)> = group
                .iter()
                .flat_map(|&r| flow_by_rep[r].iter().copied())
                .collect();
            passage_pairs.sort_unstable_by_key(|&(pos, _)| pos);
            passage_pairs.dedup_by_key(|&mut (pos, _)| pos);
            let passage: Vec<usize> = passage_pairs.into_iter().map(|(_, ix)| ix).collect();
            let left = group.iter().all(|&r| source.replacements[r].is_left);
            let changed = left || self.is_changed(source, &group, &passage, is_joined);
            let first = &source.replacements[group[0]];
            let text = |r: usize| source.text(source.text_of(r)).as_str();
            // Something in it that was replaced in turn makes it more than its text.
            let is_plain = |r: usize| {
                let brought = self
                    .brought
                    .get(&r)
                    .map_or(&[][..], |b| &self.flow[b.clone()]);
                let own = source.text_of(r);
                brought.iter().all(|&ix| self.all[ix].id.text == own)
            };
            let same = |&r: &usize| {
                let own = &source.replacements[r];
                own.in_effect()
                    && is_plain(r)
                    && own.same_passage(first)
                    && text(r) == text(group[0])
            };
            if !changed && (group.len() == 1 || group.iter().all(same)) {
                // Everybody wrote the same: once is enough.
                for &r in &group[1..] {
                    self.drop_text(r);
                }
                continue;
            }
            let mut versions: Vec<Version> = group
                .iter()
                .map(|&r| self.version(source, &group, &passage, &chars, Some(r)))
                .collect();
            if changed {
                versions.push(self.version(source, &group, &passage, &chars, None));
            }
            for &r in &group {
                self.drop_text(r);
            }
            let open = OpenPassage {
                id: first.id,
                at: 0,
                versions,
            };
            if let Some(&at) = passage.first() {
                self.open.push((at, open));
            }
        }
    }

    fn drop_text(&mut self, replacement: usize) {
        if let Some(range) = self.brought.get(&replacement) {
            for &ix in &self.flow[range.clone()] {
                self.all[ix].dropped = true;
            }
        }
    }

    /// Replacements that stand and whose passages share characters, first to last.
    fn groups(
        &self,
        source: &Source<'_>,
        covered: &[usize],
        chars: &HashMap<usize, Vec<IdSpan>>,
    ) -> Vec<Vec<usize>> {
        let mut group: Vec<usize> = (0..source.replacements.len()).collect();
        for ix in covered {
            let holds = |r: &usize| source.replacements[*r].has_any(&chars[ix]);
            let covers = &self.all[*ix].covers;
            for (at, a) in covers.iter().enumerate() {
                for b in &covers[at + 1..] {
                    let (x, y) = (group[*a].min(group[*b]), group[*a].max(group[*b]));
                    if x != y && (holds(a) || holds(b)) {
                        group.iter_mut().filter(|g| **g == y).for_each(|g| *g = x);
                    }
                }
            }
        }
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); group.len()];
        let active: HashSet<usize> = covered
            .iter()
            .flat_map(|&ix| self.all[ix].covers.iter().copied())
            .collect();
        for (r, &g) in group.iter().enumerate() {
            if active.contains(&r) {
                out[g].push(r);
            }
        }
        out.retain(|g| !g.is_empty());
        out
    }

    /// Whether somebody has done something to the passage that the replacements did not know.
    fn is_changed(
        &self,
        source: &Source<'_>,
        group: &[usize],
        passage: &[usize],
        is_joined: &impl Fn(SegmentId) -> bool,
    ) -> bool {
        passage.iter().any(|&ix| {
            let part = &self.all[ix];
            !part.range.is_empty() || (part.is_split() && !is_joined(part.id))
        }) || group.iter().any(|&r| {
            let known: Vec<IdSpan> = deletes_of(source, group);
            let texts = source.replacements[r].stretches.iter();
            texts
                .map(|s| source.text(s.text).deletes_on(&s.chars()))
                .any(|on| on.iter().any(|d| !without(&[d.ops], &known).is_empty()))
        })
    }

    /// What the passage says with one replacement alone, or with none.
    fn version(
        &self,
        source: &Source<'_>,
        group: &[usize],
        passage: &[usize],
        chars: &HashMap<usize, Vec<IdSpan>>,
        only: Option<usize>,
    ) -> Version {
        let known = deletes_of(source, group);
        let mut parts = Vec::new();
        let mut add = |ix: usize, chars: &[IdSpan], known: &[IdSpan]| {
            let gone = source
                .text(self.all[ix].id.text)
                .deletes_on(chars)
                .into_iter();
            let gone = gone.filter(|d| !without(&[d.ops], known).is_empty());
            let gone: Vec<IdSpan> = gone.flat_map(|d| d.chars).collect();
            parts.push(VersionPart {
                text: self.all[ix].id.text,
                chars: without(chars, &gone),
                breaks: self.all[ix].is_split(),
            });
        };
        let brought = only.and_then(|r| self.brought.get(&r));
        let inside = |ix: &usize| brought.is_some_and(|b| self.flow[b.clone()].contains(ix));
        let is_open = self.open.iter().any(|(ix, _)| inside(ix));
        let mut written = false;
        for &ix in passage {
            match only {
                Some(r) if self.all[ix].covers.contains(&r) => {
                    let text = brought.filter(|_| !written);
                    for &ix in text.into_iter().flat_map(|range| &self.flow[range.clone()]) {
                        if !self.all[ix].dropped {
                            add(ix, &self.chars(source, ix), &[]);
                        }
                    }
                    written = true;
                }
                _ => add(ix, &chars[&ix], &known),
            }
        }
        Version {
            replacement: only.map(|r| source.replacements[r].id),
            parts,
            is_open,
        }
    }

    /// Finds out what is read before each segment.
    fn connect(&mut self, roots: &[usize]) {
        let mut before = None;
        let mut root_ix = 0usize;
        for (at, &ix) in self.flow.iter().enumerate() {
            while root_ix < roots.len() && roots[root_ix] < at {
                root_ix += 1;
            }
            if roots.get(root_ix) == Some(&at) {
                before = None;
            }
            self.all[ix].before = before;
            if !self.all[ix].dropped {
                before = Some(ix);
            }
        }
        for (ix, _) in &mut self.open {
            *ix = self.all[*ix].before.unwrap_or(*ix);
        }
    }

    /// The segment shown where `ix` stands or stood.
    pub(crate) fn shown(&self, ix: usize) -> usize {
        let part = &self.all[ix];
        part.before.filter(|_| part.dropped).unwrap_or(ix)
    }

    pub(crate) fn holding(&self, doc: &SyncDoc, at: Behind) -> Option<usize> {
        let begin = self.by_id.get(&at.segment).copied();
        let by_char = |char: Id| {
            let (first, keys) = self.texts.get(&at.segment.text)?;
            let text = doc.read_text(at.segment.text_key())?;
            let key: Key = (1, Some(text.position(char.into())?), 1);
            Some(first + keys.partition_point(|k| *k <= key) - 1)
        };
        let ix = match at.char {
            Some(char) => by_char(char),
            None => begin,
        };
        Some(self.shown(ix?))
    }
}
