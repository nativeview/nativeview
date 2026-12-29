//! Texts cut into segments, and the order in which they are read: where a passage was replaced, the
//! text that replaces it stands in its place (with crossing formatting propagated onto it).

mod conflict;
mod cut;
mod versions;

use core::ops::Range;

use nativeview_crdt::text::{IdSpan, TextAnchor, TextMark, TextSeq};
use nativeview_sync::{StateKey, SyncDoc};

use crate::log::{BesideOrder, Behind, Change, Effect, Id, SegmentId, text_of_entry};
use crate::replace::{OpenPassage, Rewrite};
use crate::{FastMap, FastSet, fast_map_with_capacity, fast_set_with_capacity};

use self::conflict::crossing_for_segment;
use self::cut::{Begin, EffectiveStretch, Key, effective_stretches, points, unsplit};

pub(crate) struct Part {
    pub(crate) id: SegmentId,
    pub(crate) range: Range<usize>,
    /// What is read before it.
    pub(crate) before: Option<usize>,
    /// The segment behind it in its own text.
    pub(crate) next: Option<SegmentId>,
    /// It begins a text that replaces a passage: what is typed right in front belongs to it.
    pub(crate) replaces: bool,
    /// It begins a text that was put before or behind a passage (`Beside` or its joint).
    follows: bool,
    /// Not shown where it stands: replaced, or a version of an open passage.
    pub(crate) dropped: bool,
    pub(super) begin: Begin,
    /// The split that made it was undone.
    pub(super) is_undone: bool,
    pub(super) start: TextAnchor,
    pub(super) end: TextAnchor,
    /// Rewrites that participate and cover it.
    pub(crate) covers: Vec<usize>,
    /// Crossing formatting inherited from enclosing text(s) across replaced passages.
    pub(crate) inherited_marks: Vec<TextMark>,
    /// 1-based RGA order of the top-level `Change::New` effect that emitted this part.
    pub(crate) root_order: usize,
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
    pub(super) fn is_split(&self) -> bool {
        self.begin == Begin::Separator && !self.is_undone
    }
}

/// All segments, and which one has a given character.
#[derive(Default)]
pub(crate) struct Parts {
    pub(crate) all: Vec<Part>,
    pub(crate) by_id: FastMap<SegmentId, usize>,
    /// First segment and points of each multi-segment text.
    texts: FastMap<u64, (usize, Vec<Key>)>,
    /// Segments whose every place has been taken back.
    unsplit: FastSet<SegmentId>,
    /// All segments as they are read, replaced ones included.
    pub(crate) flow: Vec<usize>,
    /// Part of `flow` that each rewrite brought.
    pub(super) brought: FastMap<usize, Range<usize>>,
    /// Open passages with the segment they stand behind.
    pub(crate) open: Vec<(usize, OpenPassage)>,
    /// Texts that participate in any active rewrite cut or brought replacement text.
    pub(crate) cut_texts: FastSet<u64>,
    /// Texts that contain at least one separator segment.
    split_texts: FastSet<u64>,
}

pub(crate) struct Source<'a> {
    pub(crate) doc: &'a SyncDoc,
    pub(crate) key: StateKey,
    pub(crate) rewrites: &'a [Rewrite],
    /// What a text says that this replica does not have.
    pub(crate) empty: TextSeq,
}

impl Source<'_> {
    /// A text nobody has typed in is an empty one.
    pub(super) fn text(&self, text: u64) -> &TextSeq {
        self.doc.read_text(StateKey(text)).unwrap_or(&self.empty)
    }

    pub(super) fn text_of(&self, rewrite: usize) -> u64 {
        self.rewrites[rewrite].own_text
    }
}

impl Parts {
    pub(crate) fn read(
        source: &Source<'_>,
        effects: &[Effect<'_>],
        is_joined: impl Fn(SegmentId) -> bool,
    ) -> Self {
        let mut named: FastMap<u64, Vec<Id>> = FastMap::default();
        for segment in effects.iter().filter_map(|effect| effect.change.segment()) {
            if segment.cut == 0
                && let Some(sep) = segment.separator
            {
                named.entry(segment.text).or_default().push(sep);
            }
        }
        let (stretches_by_text, detached) = effective_stretches(source, &is_joined);
        let est = effects.len().max(16);
        let mut cut_texts = fast_set_with_capacity(stretches_by_text.len() * 2);
        cut_texts.extend(stretches_by_text.keys().copied());
        let mut out = Self {
            all: Vec::with_capacity(est),
            by_id: fast_map_with_capacity(est),
            texts: FastMap::default(),
            unsplit: unsplit(effects),
            flow: Vec::with_capacity(est),
            brought: FastMap::default(),
            open: Vec::new(),
            cut_texts,
            split_texts: FastSet::default(),
        };
        let mut roots: Vec<usize> = Vec::with_capacity(est);
        for effect in effects {
            if let Change::New { .. } = effect.change {
                roots.push(out.flow.len());
                let start_all = out.all.len();
                out.add_text(source, &named, &stretches_by_text, effect.text_raw, &[]);
                let root_order = effect.order.0 as usize;
                for part in &mut out.all[start_all..] {
                    part.root_order = root_order;
                }
            }
        }
        // Per §3.4 ("A rewrite never becomes a block of its own"): never emit orphaned rewrites as
        // standalone blocks! (Closes P8.)
        out.settle(source, &detached, &is_joined);
        out.connect(&roots);
        out
    }

    fn add_text(
        &mut self,
        source: &Source<'_>,
        named: &FastMap<u64, Vec<Id>>,
        stretches_by_text: &FastMap<u64, Vec<EffectiveStretch>>,
        text: u64,
        inherited: &[TextMark],
    ) {
        let start_id = SegmentId::start(text);
        if self.by_id.contains_key(&start_id) {
            return;
        }
        let text_stretches = stretches_by_text.get(&text).map_or(&[][..], Vec::as_slice);
        let named_here = named.get(&text).map_or(&[][..], Vec::as_slice);
        let seq = source.text(text);
        // Zero-allocation fast path for plain, un-split, un-cut texts (most blocks & replacements).
        if text_stretches.is_empty()
            && named_here.is_empty()
            && !crate::has_separator(seq.as_str())
        {
            let ix = self.all.len();
            self.by_id.insert(start_id, ix);
            self.all.push(Part {
                id: start_id,
                range: 0..seq.len(),
                before: None,
                next: None,
                replaces: false,
                follows: false,
                dropped: false,
                begin: Begin::Text,
                is_undone: false,
                start: TextAnchor::START,
                end: TextAnchor::END,
                covers: Vec::new(),
                inherited_marks: inherited.to_vec(),
                root_order: 0,
            });
            self.flow.push(ix);
            return;
        }
        let points = points(source, named_here, text_stretches, text);
        let len = seq.len();
        let first = self.all.len();
        if points.iter().any(|p| p.begin == Begin::Separator) {
            self.split_texts.insert(text);
        }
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
                inherited_marks: inherited.to_vec(),
                root_order: 0,
            });
        }
        let keys = points.iter().map(|p| p.key).collect();
        self.texts.insert(text, (first, keys));
        let mut open: Vec<usize> = Vec::new();
        for ix in first..first + points.len() {
            match self.all[ix].begin {
                Begin::Passage(r, stretch) => {
                    let rw = &source.rewrites[r];
                    if let Some(beside) = rw.settled_beside() {
                        // Settled `Keep::Before`: insert [new text, joint] right before old passage.
                        if stretch == 0 && beside.order == BesideOrder::Before {
                            let cross = self.passage_crossing(source, first, &points, r, inherited);
                            self.insert_beside_text(
                                source,
                                named,
                                stretches_by_text,
                                r,
                                beside.id,
                                BesideOrder::Before,
                                &cross,
                            );
                        }
                    } else if rw.participates {
                        if stretch == 0 {
                            let cross = self.passage_crossing(source, first, &points, r, inherited);
                            let from = self.flow.len();
                            let rep_text = source.text_of(r);
                            self.cut_texts.insert(rep_text);
                            self.add_text(source, named, stretches_by_text, rep_text, &cross);
                            if let Some(&start) = self.flow.get(from) {
                                self.all[start].replaces = true;
                                self.brought.insert(r, from..self.flow.len());
                            }
                        }
                        open.push(r);
                    }
                }
                Begin::Behind(r) => {
                    open.retain(|&o| o != r);
                    let rw = &source.rewrites[r];
                    if let Some(beside) = rw.settled_beside()
                        && beside.order == BesideOrder::After
                    {
                        // Settled `Keep::After`: insert [joint, new text] after the last stretch.
                        let is_last = text_stretches
                            .iter()
                            .filter(|s| s.rewrite == r)
                            .map(|s| 2 * (s.stretch_ix as u32 + 1))
                            .max()
                            == Some(self.all[ix].id.cut);
                        if is_last {
                            let cross = self.passage_crossing(source, first, &points, r, inherited);
                            self.insert_beside_text(
                                source,
                                named,
                                stretches_by_text,
                                r,
                                beside.id,
                                BesideOrder::After,
                                &cross,
                            );
                        }
                    }
                }
                _ => {}
            }
            self.flow.push(ix);
            self.all[ix].covers.clone_from(&open);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_beside_text(
        &mut self,
        source: &Source<'_>,
        named: &FastMap<u64, Vec<Id>>,
        stretches_by_text: &FastMap<u64, Vec<EffectiveStretch>>,
        r: usize,
        beside_id: Id,
        order: BesideOrder,
        inherited: &[TextMark],
    ) {
        let joint_text = text_of_entry(source.key, beside_id);
        let rep_text = source.text_of(r);
        self.cut_texts.insert(joint_text);
        self.cut_texts.insert(rep_text);
        let first_text = match order {
            BesideOrder::Before => rep_text,
            BesideOrder::After => joint_text,
        };
        let second_text = match order {
            BesideOrder::Before => joint_text,
            BesideOrder::After => rep_text,
        };
        for t in [first_text, second_text] {
            let from = self.flow.len();
            self.add_text(source, named, stretches_by_text, t, inherited);
            if let Some(&start) = self.flow.get(from) {
                self.all[start].follows = true;
            }
        }
    }

    /// Computes crossing marks spanning the entire cut of rewrite `r` within the current text.
    fn passage_crossing(
        &self,
        source: &Source<'_>,
        first: usize,
        points: &[cut::Point],
        r: usize,
        parent_inherited: &[TextMark],
    ) -> Vec<TextMark> {
        let text = self.all[first].id.text;
        let seq = source.text(text);
        if parent_inherited.is_empty() && seq.marks().next().is_none() {
            return Vec::new();
        }
        let mut p_start: Option<TextAnchor> = None;
        let mut p_end: Option<TextAnchor> = None;
        for (off, pt) in points.iter().enumerate() {
            let ix = first + off;
            if matches!(pt.begin, Begin::Passage(rr, _) if rr == r) && p_start.is_none() {
                p_start = Some(self.all[ix].start);
            }
            if matches!(pt.begin, Begin::Behind(rr) if rr == r) {
                p_end = Some(self.all[ix].start);
            }
        }
        match (p_start, p_end) {
            (Some(s), Some(e)) => crossing_for_segment(seq, &s, &e, parent_inherited),
            _ => parent_inherited.to_vec(),
        }
    }

    pub(super) fn chars(&self, source: &Source<'_>, ix: usize) -> Vec<IdSpan> {
        let part = &self.all[ix];
        let text = source.text(part.id.text);
        text.chars_between(&part.start, &part.end)
    }

    pub(super) fn drop_text(&mut self, rewrite: usize) {
        if let Some(range) = self.brought.get(&rewrite) {
            for &ix in &self.flow[range.clone()] {
                self.all[ix].dropped = true;
            }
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

    /// Returns `true` when `text` contains at least one separator segment.
    #[inline]
    pub(crate) fn has_separators(&self, text: u64) -> bool {
        self.split_texts.contains(&text)
    }

    /// The segment shown where `ix` stands or stood.
    pub(crate) fn shown(&self, ix: usize) -> usize {
        let part = &self.all[ix];
        part.before.filter(|_| part.dropped).unwrap_or(ix)
    }

    pub(crate) fn holding(&self, doc: &SyncDoc, at: Behind) -> Option<usize> {
        let begin = self.by_id.get(&at.segment).copied();
        let by_char = |char: Id| {
            let text = doc.read_text(at.segment.text_key())?;
            let pos = text.position(char.into())?;
            if let Some((first, keys)) = self.texts.get(&at.segment.text) {
                let key: Key = (1, Some(pos), 1);
                Some(first + keys.partition_point(|k| *k <= key) - 1)
            } else {
                self.by_id.get(&SegmentId::start(at.segment.text)).copied()
            }
        };
        let ix = match at.char {
            Some(char) => by_char(char),
            None => begin,
        };
        Some(self.shown(ix?))
    }
}
