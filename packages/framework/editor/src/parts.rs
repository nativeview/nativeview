//! Texts cut into segments, and the order in which they are read: where a passage was replaced, the
//! text that replaces it stands in its place.

use core::ops::Range;
use std::collections::{HashMap, HashSet};

use nativeview_crdt::text::{IdSpan, PassageState, TextAnchor, TextPosition, TextSeq};
use nativeview_sync::{StateKey, SyncDoc};

use crate::SEPARATOR;
use crate::log::{Behind, Change, Edge, Effect, Id, SegmentId, Stretch, text_of_entry};
use crate::replace::{OpenPassage, Replacement, Version, VersionPart, holds, joined, without};

/// What a segment begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begin {
    Text,
    Separator,
    /// The stretch `.1` of the replacement `.0`: the passage itself, or what follows it.
    Passage(usize, usize),
    Behind(usize),
}

/// Place of a point among the characters of a text: class (0 = start, 1 = at a character, 2 = end),
/// the character, and the side (0 = in front of it, 1 = the character itself, 2 = behind it).
type Key = (u8, Option<TextPosition>, u8);

/// Where a segment begins and the one before it ends.
#[derive(Debug, Clone)]
struct Point {
    key: Key,
    ends: TextAnchor,
    begins: TextAnchor,
    bytes: Range<usize>,
    id: SegmentId,
    begin: Begin,
}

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
    fn text(&self, text: u64) -> &TextSeq {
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
        let mut out = Self {
            unsplit: unsplit(effects),
            ..Self::default()
        };
        let mut roots: Vec<usize> = Vec::new();
        for effect in effects {
            if let Change::New { .. } = effect.change {
                roots.push(out.flow.len());
                out.add_text(source, &named, text_of_entry(source.key, effect.order.1));
            }
        }
        // A replacement whose passage is nowhere keeps its text as a block.
        for ix in 0..source.replacements.len() {
            if source.replacements[ix].stands() {
                roots.push(out.flow.len());
                out.add_text(source, &named, source.text_of(ix));
            }
        }
        out.settle(source, &is_joined);
        out.connect(&roots);
        out
    }

    fn add_text(&mut self, source: &Source<'_>, named: &HashMap<u64, Vec<Id>>, text: u64) {
        if self.texts.contains_key(&text) {
            return;
        }
        let points = points(source, named.get(&text).map_or(&[], Vec::as_slice), text);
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
                        self.add_text(source, named, source.text_of(r));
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
                        self.add_text(source, named, source.text_of(r));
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
        for group in self.groups(source, &covered, &chars) {
            let passage: Vec<usize> = self
                .flow
                .iter()
                .copied()
                .filter(|ix| self.all[*ix].covers.iter().any(|r| group.contains(r)))
                .collect();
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
        for (at, &ix) in self.flow.iter().enumerate() {
            if roots.contains(&at) {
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

/// The delete operations that belong to the replacements `group`.
fn deletes_of(source: &Source<'_>, group: &[usize]) -> Vec<IdSpan> {
    let voices = group.iter().flat_map(|&r| &source.replacements[r].voices);
    voices.flat_map(|(_, ops)| ops.iter().copied()).collect()
}

/// Segments that were given a place once and have none now: whoever split them off took it back. A
/// separator that somebody merely deleted still separates.
fn unsplit(effects: &[Effect<'_>]) -> HashSet<SegmentId> {
    let puts = |is_on: bool| {
        let of = effects.iter().filter(move |effect| effect.is_on == is_on);
        of.filter_map(|effect| match effect.change {
            Change::Put { segment, .. } => Some(*segment),
            _ => None,
        })
    };
    let mut out: HashSet<SegmentId> = puts(false).collect();
    for segment in puts(true) {
        out.remove(&segment);
    }
    out
}

/// Where the text is cut, in order. A deleted separator still separates; an entry names it, because
/// what it was is not known to everybody any more.
fn points(source: &Source<'_>, named: &[Id], text: u64) -> Vec<Point> {
    let start = Point {
        key: (0, None, 0),
        ends: TextAnchor::START,
        begins: TextAnchor::START,
        bytes: 0..0,
        id: SegmentId::start(text),
        begin: Begin::Text,
    };
    let seq = source.text(text);
    let mut found = seq.occurrences(SEPARATOR);
    let named = named.iter().filter_map(|&id| seq.occurrence(id.into()));
    found.extend(named.filter(|o| o.bytes.is_empty()));
    found.sort_unstable_by_key(|o| o.position);
    found.dedup_by_key(|o| o.id);
    let mut points = vec![start];
    points.extend(found.into_iter().map(|o| Point {
        key: (1, Some(o.position), 1),
        ends: TextAnchor::before(o.id),
        begins: TextAnchor::after(o.id),
        bytes: o.bytes,
        id: SegmentId {
            separator: Some(o.id.into()),
            ..SegmentId::start(text)
        },
        begin: Begin::Separator,
    }));
    for (r, replacement) in source.replacements.iter().enumerate() {
        for (k, stretch) in replacement.stretches.iter().enumerate() {
            if stretch.text == text {
                cut(&mut points, seq, (r, replacement.id), k, stretch);
            }
        }
    }
    points
}

/// Adds the points of one stretch of a replaced passage.
fn cut(
    points: &mut Vec<Point>,
    seq: &TextSeq,
    (r, entry): (usize, Id),
    k: usize,
    stretch: &Stretch,
) {
    let chars = stretch.chars();
    // An edge that has been refused falls back to the characters of the passage.
    let place = |points: &[Point], edge: &Edge, front: bool| -> Option<(usize, Point)> {
        let named = |id: &SegmentId| points.iter().position(|p| p.id == *id);
        let at_char = |anchor: TextAnchor, side: u8| {
            let found = seq.occurrence(anchor.id)?;
            let key: Key = (1, Some(found.position), side);
            let byte = if side == 0 {
                found.bytes.start
            } else {
                found.bytes.end
            };
            let at = if side == 0 {
                points.partition_point(|p| p.key < key)
            } else {
                points.partition_point(|p| p.key <= key)
            };
            Some((at, key, anchor, byte))
        };
        let (at, key, anchor, byte) = match edge {
            Edge::Segment(id) if front => {
                let ix = named(id)?;
                let p = &points[ix];
                (ix + 1, p.key, p.begins, p.bytes.end)
            }
            Edge::Segment(id) => {
                let ix = named(id)?;
                let p = &points[ix];
                (ix, p.key, p.ends, p.bytes.start)
            }
            Edge::Char(id) if front => at_char(TextAnchor::after((*id).into()), 2)?,
            Edge::Char(id) => at_char(TextAnchor::before((*id).into()), 0)?,
            Edge::End => (points.len(), (2, None, 0), TextAnchor::END, seq.len()),
        };
        let point = Point {
            key,
            ends: anchor,
            begins: anchor,
            bytes: byte..byte,
            id: SegmentId {
                text: stretch.text,
                separator: Some(entry),
                cut: 2 * k as u32 + if front { 1 } else { 2 },
            },
            begin: if front {
                Begin::Passage(r, k)
            } else {
                Begin::Behind(r)
            },
        };
        Some((at, point))
    };
    let first = chars.first().map(|c| Edge::Char(c.id.into()));
    let last = chars.last().map(|c| Edge::Char(c.last().into()));
    let front = place(points, &stretch.from, true).or_else(|| {
        // In front of the first character that is left.
        let (at, mut point) = place(points, &first?, false)?;
        point.id.cut = 2 * k as u32 + 1;
        point.begin = Begin::Passage(r, k);
        Some((at, point))
    });
    let Some((at, point)) = front else {
        return;
    };
    points.insert(at, point.clone());
    let rear = place(points, &stretch.to, false).or_else(|| {
        let (at, mut point) = place(points, &last?, true)?;
        point.id.cut = 2 * k as u32 + 2;
        point.begin = Begin::Behind(r);
        Some((at, point))
    });
    let (end, rear) = match rear {
        Some((end, rear)) if end > at => (end, rear),
        // The edges have changed places, or nothing is left: an empty passage.
        _ => {
            let mut rear = point;
            rear.id.cut += 1;
            rear.begin = Begin::Behind(r);
            (at + 1, rear)
        }
    };
    points.insert(end, rear);
}
