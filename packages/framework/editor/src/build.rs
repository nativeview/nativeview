//! Evaluation of the log: which segment continues which, and where every block stands.

use nativeview_sync::SyncDoc;

use crate::log::{Behind, Change, Effect, Id, Latest, Order, Place, SegmentId};
use crate::parts::Parts;
use crate::{FastMap, OneOrMore, fast_map_with_capacity};

/// Compressed sparse row (CSR) table of child segments per parent segment (2 flat `Vec`s total).
pub(crate) struct Children {
    offsets: Vec<u32>,
    items: Vec<usize>,
}

impl Children {
    #[inline]
    pub(crate) fn of(&self, segment: usize) -> &[usize] {
        let start = self.offsets[segment] as usize;
        let end = self.offsets[segment + 1] as usize;
        &self.items[start..end]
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
    slot_by_entry: FastMap<Id, usize>,
    has_through: bool,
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
        parts: Parts,
        effects: &[Effect<'_>],
        latest: &Latest<'_>,
        own: impl Fn(&Order) -> SegmentId,
    ) -> Self {
        let count = parts.all.len();
        let mut builder = Self {
            doc,
            parts,
            slots: Vec::with_capacity(count),
            slot_by_entry: fast_map_with_capacity(count),
            has_through: false,
            birth: Vec::with_capacity(count),
            current: Vec::with_capacity(count),
            joined: Vec::new(),
            continues: vec![None; count],
        };
        builder.add_slots(effects, own);
        builder.join(effects, latest);
        builder
    }

    fn add_slots(&mut self, effects: &[Effect<'_>], own: impl Fn(&Order) -> SegmentId) {
        let count = self.parts.all.len();
        let mut birth: Vec<Option<usize>> = vec![None; count];
        let mut current: Vec<Option<usize>> = vec![None; count];
        for effect in effects {
            let order = &effect.order;
            let (segment, place, through) = match effect.change {
                Change::New { place, .. } => (own(order), *place, None),
                Change::Put {
                    segment,
                    place,
                    through,
                } => (*segment, *place, *through),
                _ => continue,
            };
            let Some(&segment) = self.parts.by_id.get(&segment) else {
                continue;
            };
            let slot = self.slots.len();
            if through.is_some() {
                self.has_through = true;
            }
            self.slots.push(Slot {
                order: *order,
                segment,
                place,
                through,
            });
            self.slot_by_entry.insert(order.1, slot);
            birth[segment].get_or_insert(slot);
            if effect.is_on || effect.open_new {
                current[segment] = Some(slot);
            }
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

    fn join(&mut self, effects: &[Effect<'_>], latest: &Latest<'_>) {
        // Around a replaced passage, everything goes on as if it were one text.
        for (ix, part) in self.parts.all.iter().enumerate() {
            if part.continues() && !part.dropped && !latest.joined.contains_key(&part.id) {
                self.continues[ix] = part.before;
                self.joined.extend(part.before.map(|_| ix));
            }
        }
        for effect in effects {
            let Change::Join { segment, onto } = effect.change else {
                continue;
            };
            if latest.joined.get(segment) != Some(&Some(effect.order.1)) {
                continue;
            }
            let Some(&segment) = self.parts.by_id.get(segment) else {
                continue;
            };
            if self.parts.all[segment].dropped {
                continue;
            }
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
    /// Uses a 2-Vec CSR layout instead of per-segment heap allocations.
    pub(crate) fn children(&self) -> Children {
        let n = self.parts.all.len();
        let mut counts = vec![0u32; n];
        let mut total = 0usize;
        for &segment in &self.joined {
            if let Some(onto) = self.continues[segment] {
                counts[onto] += 1;
                total += 1;
            }
        }
        let mut offsets = Vec::with_capacity(n + 1);
        let mut acc = 0u32;
        offsets.push(0);
        for c in &counts {
            acc += *c;
            offsets.push(acc);
        }
        let mut write = offsets[..n].to_vec();
        let mut items = vec![0usize; total];
        for own_text in [true, false] {
            for &segment in &self.joined {
                if let Some(onto) = self.continues[segment]
                    && (self.parts.all[segment].before == Some(onto)) == own_text
                {
                    let pos = write[onto] as usize;
                    write[onto] += 1;
                    items[pos] = segment;
                }
            }
        }
        Children { offsets, items }
    }

    /// Appends the segments of the block that begins with `head` into `out` using reusable `stack`.
    pub(crate) fn content_into(
        &self,
        head: usize,
        children: &Children,
        out: &mut Vec<usize>,
        stack: &mut Vec<usize>,
    ) {
        out.clear();
        let direct = children.of(head);
        if direct.is_empty() {
            out.push(head);
            return;
        }
        stack.clear();
        stack.push(head);
        while let Some(segment) = stack.pop() {
            out.push(segment);
            stack.extend(children.of(segment).iter().rev().copied());
        }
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
        if self.parts.has_separators(place.behind.segment.text)
            && let Some(holding) = self.parts.holding(self.doc, place.behind)
        {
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
        const NONE: u32 = u32::MAX;
        let count = self.parts.all.len();
        let n_slots = self.slots.len();
        let mut roots = Vec::new();
        // Flat intrusive linked list per parent slot: 2 flat Vecs instead of n_slots heap Vecs.
        let mut first_follower = vec![NONE; n_slots];
        let mut next_follower = vec![NONE; n_slots];
        for (slot, next) in next_follower.iter_mut().enumerate() {
            match self.parent(slot) {
                None => roots.push(slot),
                Some(Some(parent)) => {
                    *next = first_follower[parent];
                    first_follower[parent] = slot as u32;
                }
                Some(None) => {}
            }
        }
        // What was put behind a block last stands directly behind it. Slots are popped from the end.
        if roots.len() > 1 {
            roots.sort_unstable_by_key(|&slot| self.slots[slot].order);
        }
        let is_head = |s: usize| self.continues[s].is_none() && !self.parts.all[s].dropped;
        let (along, moves_along) = if self.has_through {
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
            (along, moves_along)
        } else {
            (Vec::new(), Vec::new())
        };

        let mut out = Vec::with_capacity(count);
        let mut done = vec![false; count];
        let emit = |segment: usize, done: &mut Vec<bool>, out: &mut Vec<usize>| {
            if !core::mem::replace(&mut done[segment], true) {
                out.push(segment);
            }
            if let Some(extra) = along.get(segment) {
                for &s in extra {
                    if !core::mem::replace(&mut done[s], true) {
                        out.push(s);
                    }
                }
            }
        };
        let mut seen = vec![false; n_slots];
        let mut open = roots;
        let mut tmp_followers: Vec<usize> = Vec::new();
        while let Some(slot) = open.pop() {
            if core::mem::replace(&mut seen[slot], true) {
                continue;
            }
            let segment = self.slots[slot].segment;
            if is_head(segment)
                && self.current[segment] == slot
                && !moves_along.get(segment).copied().unwrap_or(false)
            {
                emit(segment, &mut done, &mut out);
            }
            let first = first_follower[slot];
            if first != NONE {
                let second = next_follower[first as usize];
                if second == NONE {
                    open.push(first as usize);
                } else {
                    tmp_followers.clear();
                    let mut cur = first;
                    while cur != NONE {
                        tmp_followers.push(cur as usize);
                        cur = next_follower[cur as usize];
                    }
                    tmp_followers.sort_unstable_by_key(|&s| self.slots[s].order);
                    open.extend(tmp_followers.iter().copied());
                }
            }
        }
        // Not reachable: behind a slot whose entry was refused, or in a circle.
        let mut rest: Vec<usize> = (0..count).filter(|&s| is_head(s) && !done[s]).collect();
        rest.sort_unstable_by_key(|&s| (self.slots[self.current[s]].order, s));
        for segment in rest {
            emit(segment, &mut done, &mut out);
        }
        out
    }

    /// Which segments are removed once they are empty.
    pub(crate) fn hidden(&self, latest: &Latest<'_>) -> Vec<bool> {
        let mut out = vec![false; self.parts.all.len()];
        for (id, through) in &latest.hidden {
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
                between.into_iter().for_each(|s| out[s] = true);
            }
        }
        // What only goes on after a replaced passage or a split that was undone goes with it.
        for &ix in &self.parts.flow {
            let part = &self.parts.all[ix];
            if part.continues()
                && !latest.joined.contains_key(&part.id)
                && let Some(before) = part.before
            {
                out[ix] |= out[before];
            }
        }
        out
    }

    /// The entry that made the slot of every segment that has one.
    pub(crate) fn standing(&self) -> FastMap<SegmentId, Id> {
        let mut out = fast_map_with_capacity(self.parts.all.len());
        for (part, &slot) in self.parts.all.iter().zip(&self.current) {
            let entry = self.slots[slot].order.1;
            if entry != NO_ENTRY {
                out.insert(part.id, entry);
            }
        }
        out
    }

    /// Entry id of the birth slot of `segment`, if any.
    pub(crate) fn birth_entry(&self, segment: usize) -> Option<Id> {
        let entry = self.slots.get(*self.birth.get(segment)?)?.order.1;
        (entry != NO_ENTRY).then_some(entry)
    }

    /// Effective parent-slot followers resolved by [`Self::parent`] (including followers
    /// reparented onto split rears), keeping incremental state isomorphic to [`Self::walk`].
    pub(crate) fn resolved_followers(&self) -> FastMap<Option<Id>, OneOrMore<Option<Behind>>> {
        let mut out: FastMap<Option<Id>, OneOrMore<Option<Behind>>> =
            fast_map_with_capacity(self.slots.len());
        for (ix, slot) in self.slots.iter().enumerate() {
            let parent_id = match self.parent(ix) {
                None => None,
                Some(Some(parent_slot)) => {
                    let entry = self.slots[parent_slot].order.1;
                    if entry == NO_ENTRY {
                        continue;
                    }
                    Some(entry)
                }
                Some(None) => continue,
            };
            let behind = slot.place.map(|p| p.behind);
            out.entry(parent_id)
                .and_modify(|list| list.push(behind))
                .or_insert_with(|| OneOrMore::new(behind));
        }
        out
    }
}
