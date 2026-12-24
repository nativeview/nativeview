//! Evaluation of the log: which segment continues which, and where every block stands.

use core::ops::Range;
use std::collections::HashMap;

use nativeview_crdt::text::{TextPosition, TextSeq};
use nativeview_sync::{StateKey, SyncDoc};

use crate::SEPARATOR;
use crate::log::{Aspect, Behind, Change, Id, Order, Place, SegmentId};

pub(crate) struct Part {
    pub(crate) id: SegmentId,
    pub(crate) range: Range<usize>,
    /// Segment before it in the same text.
    pub(crate) before: Option<usize>,
}

/// All segments, and which one has a given character.
#[derive(Default)]
pub(crate) struct Parts {
    pub(crate) all: Vec<Part>,
    by_id: HashMap<SegmentId, usize>,
    /// First segment and separators of each text.
    texts: HashMap<u64, (usize, Vec<TextPosition>)>,
}

impl Parts {
    /// Divides a text at its separators: the visible ones, and those an entry names. A deleted one
    /// still separates, and what it was is not known to everybody any more.
    fn add_text(&mut self, text: u64, seq: Option<&TextSeq>, named: &[Id]) {
        if self.texts.contains_key(&text) {
            return;
        }
        let first = self.all.len();
        let mut found = seq.map_or_else(Vec::new, |t| t.occurrences(SEPARATOR));
        let named = named.iter().filter_map(|&id| seq?.occurrence(id.into()));
        found.extend(named.filter(|o| o.bytes.is_empty()));
        found.sort_unstable_by_key(|o| o.position);
        found.dedup_by_key(|o| o.id);
        let len = seq.map_or(0, TextSeq::len);
        let mut start = 0;
        let mut separator = None;
        for occurrence in &found {
            self.push(text, separator, start..occurrence.bytes.start, first);
            start = occurrence.bytes.end;
            separator = Some(occurrence.id.into());
        }
        self.push(text, separator, start..len, first);
        let separators = found.iter().map(|o| o.position).collect();
        self.texts.insert(text, (first, separators));
    }

    fn push(&mut self, text: u64, separator: Option<Id>, range: Range<usize>, first: usize) {
        let ix = self.all.len();
        let id = SegmentId { text, separator };
        self.by_id.insert(id, ix);
        self.all.push(Part {
            id,
            range,
            before: (ix > first).then(|| ix - 1),
        });
    }

    fn holding(&self, doc: &SyncDoc, at: Behind) -> Option<usize> {
        let (first, separators) = self.texts.get(&at.text)?;
        let Some(char) = at.char else {
            return Some(*first);
        };
        let position = doc.read_text(StateKey(at.text))?.position(char.into())?;
        Some(first + separators.partition_point(|s| *s <= position))
    }
}

/// A place where a block stands or stood. It stays when the block moves away, so what follows it
/// does not move along.
struct Slot {
    order: Order,
    segment: usize,
    place: Option<Place>,
    through: Option<Behind>,
}

pub(crate) struct Builder<'a> {
    doc: &'a SyncDoc,
    pub(crate) parts: Parts,
    slots: Vec<Slot>,
    slot_by_entry: HashMap<Id, usize>,
    /// First slot of each segment.
    birth: Vec<usize>,
    /// Slot where each segment stands.
    current: Vec<usize>,
    /// Segments that continue another one, in the order they were joined.
    joined: Vec<usize>,
    continues: Vec<Option<usize>>,
}

/// Entries of slots nobody made: of a separator whose entry was refused or is on its way.
const NO_ENTRY: Id = Id { peer: 0, seq: 0 };

impl<'a> Builder<'a> {
    pub(crate) fn new(
        doc: &'a SyncDoc,
        entries: &[(Order, Change)],
        latest: &HashMap<Aspect, (Id, Change)>,
        own: impl Fn(&Order) -> SegmentId,
    ) -> Self {
        let mut parts = Parts::default();
        let mut named: HashMap<u64, Vec<Id>> = HashMap::new();
        for segment in entries.iter().filter_map(|(_, change)| change.segment()) {
            named
                .entry(segment.text)
                .or_default()
                .extend(segment.separator);
        }
        for (order, change) in entries {
            if let Change::New { .. } = change {
                let text = own(order).text;
                let named = named.get(&text).map_or(&[][..], Vec::as_slice);
                parts.add_text(text, doc.read_text(StateKey(text)), named);
            }
        }
        let count = parts.all.len();
        let mut builder = Self {
            doc,
            parts,
            slots: Vec::new(),
            slot_by_entry: HashMap::new(),
            birth: Vec::new(),
            current: Vec::new(),
            joined: Vec::new(),
            continues: vec![None; count],
        };
        builder.add_slots(entries, own);
        builder.join(entries, latest);
        builder
    }

    fn add_slots(&mut self, entries: &[(Order, Change)], own: impl Fn(&Order) -> SegmentId) {
        let count = self.parts.all.len();
        let mut birth: Vec<Option<usize>> = vec![None; count];
        let mut current: Vec<Option<usize>> = vec![None; count];
        for (order, change) in entries {
            let (segment, place, through) = match change {
                Change::New { place, .. } => (own(order), *place, None),
                Change::Put {
                    segment,
                    place,
                    through,
                } => (*segment, *place, *through),
                Change::Return { segment, slot } => {
                    // An entry that names a slot of something else has no effect.
                    if let (Some(&segment), Some(&slot)) =
                        (self.parts.by_id.get(segment), self.slot_by_entry.get(slot))
                        && self.slots[slot].segment == segment
                    {
                        current[segment] = Some(slot);
                    }
                    continue;
                }
                _ => continue,
            };
            let Some(&segment) = self.parts.by_id.get(&segment) else {
                continue;
            };
            let slot = self.slots.len();
            self.slots.push(Slot {
                order: *order,
                segment,
                place,
                through,
            });
            self.slot_by_entry.insert(order.1, slot);
            birth[segment].get_or_insert(slot);
            current[segment] = Some(slot);
        }
        for segment in 0..count {
            let slot = birth[segment].unwrap_or_else(|| {
                self.slots.push(Slot {
                    order: (0, NO_ENTRY),
                    segment,
                    place: None,
                    through: None,
                });
                self.slots.len() - 1
            });
            self.birth.push(slot);
            self.current.push(current[segment].unwrap_or(slot));
        }
    }

    fn join(&mut self, entries: &[(Order, Change)], latest: &HashMap<Aspect, (Id, Change)>) {
        for (order, change) in entries {
            let Change::Join { segment, onto } = change else {
                continue;
            };
            let counts = latest
                .get(&Aspect::Joined(*segment))
                .is_some_and(|(id, _)| *id == order.1);
            if !counts {
                continue;
            }
            let Some(&segment) = self.parts.by_id.get(segment) else {
                continue;
            };
            let onto = match onto {
                Some(behind) => self.parts.holding(self.doc, *behind),
                None => self.parts.all[segment].before,
            };
            let Some(onto) = onto else {
                continue;
            };
            // Two blocks joined onto each other at the same time: the later entry gives way.
            if self.head(onto) != segment {
                self.continues[segment] = Some(onto);
                self.joined.push(segment);
            }
        }
    }

    /// First segment of the block of `segment`.
    fn head(&self, mut segment: usize) -> usize {
        while let Some(onto) = self.continues[segment] {
            segment = onto;
        }
        segment
    }

    /// For every segment, those that continue it. The rest of its own text comes first.
    pub(crate) fn children(&self) -> Vec<Vec<usize>> {
        let mut out = vec![Vec::new(); self.parts.all.len()];
        for own_text in [true, false] {
            for &segment in &self.joined {
                if let Some(onto) = self.continues[segment]
                    && (self.parts.all[segment].before == Some(onto)) == own_text
                {
                    out[onto].push(segment);
                }
            }
        }
        out
    }

    /// Segments of the block that begins with `head`, in order.
    pub(crate) fn content(&self, head: usize, children: &[Vec<usize>]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut open = vec![head];
        while let Some(segment) = open.pop() {
            out.push(segment);
            open.extend(children[segment].iter().rev());
        }
        out
    }

    fn is_unmoved_split(&self, segment: usize) -> bool {
        self.current[segment] == self.birth[segment] && self.parts.all[segment].before.is_some()
    }

    /// Blocks that were split off between the block `head` and `segment`, both in the same text, and
    /// that nobody has moved. Empty when they are not connected like that.
    fn split_off(&self, head: usize, segment: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = segment;
        while self.head(at) != head {
            if self.head(at) != at || !self.is_unmoved_split(at) {
                return Vec::new();
            }
            out.push(at);
            match self.parts.all[at].before {
                Some(before) => at = before,
                None => return Vec::new(),
            }
        }
        out.reverse();
        out
    }

    /// Blocks that move along to `slot`: split off from its block by someone who did not know of the
    /// move yet.
    fn companions(&self, slot: usize) -> Vec<usize> {
        let Slot {
            order,
            segment,
            through: Some(through),
            ..
        } = &self.slots[slot]
        else {
            return Vec::new();
        };
        let Some(last) = self.parts.holding(self.doc, *through) else {
            return Vec::new();
        };
        let split = self.split_off(*segment, last);
        let knew = |&s: &usize| {
            let place = self.slots[self.birth[s]].place;
            place.is_some_and(|p| p.slot == order.1)
        };
        if split.first().is_some_and(knew) {
            return Vec::new();
        }
        split
    }

    /// The slot that `slot` follows; `None` for the start of the document, `Some(None)` when there
    /// is no such slot.
    fn parent(&self, slot: usize) -> Option<Option<usize>> {
        let Slot { segment, place, .. } = &self.slots[slot];
        let Some(place) = place else {
            // A separator without an entry stands behind the text before it.
            let nobody = self.slots[slot].order.1 == NO_ENTRY;
            let before = self.parts.all[*segment].before.filter(|_| nobody);
            return before.map(|before| Some(self.birth[before]));
        };
        let Some(&parent) = self.slot_by_entry.get(&place.slot) else {
            return Some(None);
        };
        if let Some(holding) = self.parts.holding(self.doc, place.behind) {
            let head = self.head(self.slots[parent].segment);
            let holding = self.head(holding);
            let split = self.split_off(head, holding);
            // Only what was split off right here: a part split off after the block had moved away
            // stands there, not here.
            let here = |&s: &usize| {
                let entry = self.slots[self.birth[s]].place.map(|p| p.slot);
                let made = |s: &usize| Some(self.slots[self.birth[*s]].order.1) == entry;
                entry.is_none() || entry == Some(place.slot) || split.iter().any(made)
            };
            let birth = self.birth[holding];
            if !split.is_empty()
                && split.iter().all(here)
                && birth != slot
                && !self.companions(parent).contains(&holding)
            {
                return Some(Some(birth));
            }
        }
        Some(Some(parent))
    }

    /// First segments of all blocks in document order.
    pub(crate) fn walk(&self) -> Vec<usize> {
        let count = self.parts.all.len();
        let mut roots = Vec::new();
        let mut followers: Vec<Vec<usize>> = vec![Vec::new(); self.slots.len()];
        for slot in 0..self.slots.len() {
            match self.parent(slot) {
                None => roots.push(slot),
                Some(Some(parent)) => followers[parent].push(slot),
                Some(None) => {}
            }
        }
        // What was put behind a block last stands directly behind it. Slots are popped from the end.
        for list in followers.iter_mut().chain([&mut roots]) {
            list.sort_unstable_by_key(|&slot| self.slots[slot].order);
        }
        let is_head = |s: usize| self.continues[s].is_none();
        let along: Vec<Vec<usize>> = (0..count)
            .map(|s| {
                if is_head(s) {
                    self.companions(self.current[s])
                } else {
                    Vec::new()
                }
            })
            .collect();
        let mut moves_along = vec![false; count];
        along.iter().flatten().for_each(|&s| moves_along[s] = true);

        let mut out = Vec::with_capacity(count);
        let mut done = vec![false; count];
        let mut emit = |segment: usize, done: &mut Vec<bool>| {
            for s in [segment].into_iter().chain(along[segment].iter().copied()) {
                if !core::mem::replace(&mut done[s], true) {
                    out.push(s);
                }
            }
        };
        let mut seen = vec![false; self.slots.len()];
        let mut open = roots;
        while let Some(slot) = open.pop() {
            if core::mem::replace(&mut seen[slot], true) {
                continue;
            }
            let segment = self.slots[slot].segment;
            if is_head(segment) && self.current[segment] == slot && !moves_along[segment] {
                emit(segment, &mut done);
            }
            open.extend(&followers[slot]);
        }
        // Not reachable: behind a slot whose entry was refused, or in a circle.
        let mut rest: Vec<usize> = (0..count).filter(|&s| is_head(s) && !done[s]).collect();
        rest.sort_unstable_by_key(|&s| (self.slots[self.current[s]].order, s));
        for segment in rest {
            emit(segment, &mut done);
        }
        out
    }

    /// Which segments are removed once they are empty.
    pub(crate) fn hidden(&self, latest: &HashMap<Aspect, (Id, Change)>) -> Vec<bool> {
        let mut out = vec![false; self.parts.all.len()];
        for (aspect, (_, change)) in latest {
            let (Aspect::Hidden(id), Change::Hide { through, .. }) = (aspect, change) else {
                continue;
            };
            let Some(&segment) = self.parts.by_id.get(id) else {
                continue;
            };
            out[segment] = true;
            let mut at = self.parts.holding(self.doc, *through);
            let mut between = Vec::new();
            while let Some(s) = at.filter(|&s| s != segment) {
                between.push(s);
                at = self.parts.all[s].before;
            }
            if at == Some(segment) {
                for s in between {
                    out[s] |= !latest.contains_key(&Aspect::Hidden(self.parts.all[s].id));
                }
            }
        }
        out
    }

    /// The entry that made the slot of every segment that has one.
    pub(crate) fn standing(&self) -> HashMap<SegmentId, Id> {
        let parts = self.parts.all.iter().zip(&self.current);
        parts
            .map(|(part, &slot)| (part.id, self.slots[slot].order.1))
            .filter(|(_, entry)| *entry != NO_ENTRY)
            .collect()
    }
}
