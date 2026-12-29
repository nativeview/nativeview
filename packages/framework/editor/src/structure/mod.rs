//! From the log and the texts to blocks.
//!
//! Every segment ends up in exactly one place: in one block, or among the removed ones. That does
//! not depend on well-behaved entries: whatever refers to something unknown, or to itself in a
//! circle, gives way, and what cannot be reached from the start of the document comes at its end.

mod block;
mod incremental;
mod ops;
mod ops_complex;
mod text_update;

use std::sync::Arc;

use nativeview_crdt::TextSeq;
use nativeview_sync::{StateKey, SyncDoc};

use crate::build::Builder;
use crate::log::{self, Id, Latest, Order, SegmentId};
use crate::parts::{Parts, Source};
use crate::replace::{ChoiceIndex, OpenPassage, Rewrite, open_new_blocks, read_rewrites};
use crate::suggest::{Suggestion, read_suggestions};
use crate::{FastMap, FastSet, OneOrMore, fast_map_with_capacity, fast_set_with_capacity};

pub use self::block::{Block, Segment};
use self::block::{build_open_new_passage, kind_of, segment};
use self::incremental::{IncrementalState, RANK_STEP};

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
    pub(crate) slots: FastMap<SegmentId, Id>,
    pub(crate) rewrites: Vec<Rewrite>,
    /// Segments of replaced passages, with the rewrites that cover them.
    pub(crate) covered: Vec<(Segment, Vec<Id>)>,
    /// Indices into [`Self::covered`] grouped by text key for O(segments_of_text) keystrokes.
    pub(crate) covered_by_text: FastMap<u64, OneOrMore<usize>>,
    /// Block of every segment that is in one.
    pub(crate) homes: FastMap<SegmentId, usize>,
    /// Text keys that participate in any active rewrite cut or replacement text.
    pub(crate) replacement_texts: FastSet<u64>,
    /// Text keys involved in any `Beside` (`Keep::Before`/`After`) rewrite or joint.
    pub(crate) beside_texts: FastSet<u64>,
    /// Text keys referenced by any suggestion (so typing refreshes suggestion states).
    pub(crate) suggested_texts: FastSet<u64>,
    /// `(suggestion_ix, part_ix)` pairs touching each text key for O(1) suggestion refresh.
    pub(crate) suggestions_by_text: FastMap<u64, OneOrMore<(usize, usize)>>,
    /// Segments marked hidden (`gone[s]`) that currently remain visible only because they still
    /// contain text.
    pub(crate) hidden_segments: FastSet<SegmentId>,
    /// Incremental watermark and structural indexes maintained across [`Self::update`] calls.
    pub(crate) inc: Option<Arc<IncrementalState>>,
}

impl Structure {
    /// Reads the blocks of the document `key`.
    pub fn read(doc: &SyncDoc, key: StateKey) -> Self {
        let (logged, unknown_entries) = log::read(doc, key);
        let choices = ChoiceIndex::read(&logged);
        let open_new = open_new_blocks(doc, key, &logged, &choices);
        let effects = log::effects(doc, key, &logged, &open_new);
        let own = |order: &Order| SegmentId::start(log::text_of_entry(key, order.1));
        let latest = Latest::read(key, &effects);
        let rewrites = read_rewrites(doc, key, &logged, &choices);
        let source = Source {
            doc,
            key,
            rewrites: &rewrites,
            empty: TextSeq::new(),
        };
        let parts = Parts::read(&source, &effects, |id| latest.is_joined(id));
        let mut replacement_texts = parts.cut_texts.clone();
        let mut beside_texts = FastSet::default();
        let mut suggested_texts = fast_set_with_capacity(rewrites.len());
        for rw in &rewrites {
            replacement_texts.insert(rw.own_text);
            for st in &rw.stretches {
                replacement_texts.insert(st.text);
            }
            for b in &rw.besides {
                let b_text = log::text_of_entry(key, b.id);
                replacement_texts.insert(b_text);
                beside_texts.insert(b_text);
            }
            if !rw.besides.is_empty() {
                beside_texts.insert(rw.own_text);
                for st in &rw.stretches {
                    beside_texts.insert(st.text);
                }
            }
            if rw.proposed {
                suggested_texts.insert(rw.own_text);
                for st in &rw.stretches {
                    suggested_texts.insert(st.text);
                }
            }
        }
        let builder = Builder::new(doc, parts, &effects, &latest, own);
        let order = builder.walk();
        let gone = builder.hidden(&latest);
        let slots = builder.standing();

        let mut inc = IncrementalState::from_full_read(
            doc,
            key,
            &logged,
            &effects,
            &builder.parts,
            &slots,
        );
        let est = order.len();
        let mut out = Self {
            blocks: Vec::with_capacity(est),
            removed: Vec::new(),
            replaced: Vec::new(),
            suggestions: Vec::new(),
            unknown_entries,
            slots,
            rewrites,
            covered: Vec::new(),
            covered_by_text: FastMap::default(),
            homes: fast_map_with_capacity(est),
            replacement_texts,
            beside_texts,
            suggested_texts,
            suggestions_by_text: FastMap::default(),
            hidden_segments: FastSet::default(),
            inc: None,
        };
        out.fill(
            doc, key, &builder, &latest, &order, &gone, &open_new, &choices, &mut inc,
        );
        let (suggestions, suggestions_by_text) = read_suggestions(
            doc,
            key,
            &logged,
            &out.rewrites,
            &out.blocks,
            &out.homes,
            &inc.slot_owner,
        );
        out.suggestions = suggestions;
        out.suggestions_by_text = suggestions_by_text;
        out.inc = Some(Arc::new(inc));
        out
    }

    #[inline]
    pub(super) fn inc_ref(&self) -> Option<&IncrementalState> {
        self.inc.as_deref()
    }

    #[inline]
    pub(super) fn inc_mut(&mut self) -> Option<&mut IncrementalState> {
        self.inc.as_mut().map(Arc::make_mut)
    }

    /// Updates `self` to reflect the current state of `doc` under `key`.
    pub fn update(&mut self, doc: &SyncDoc, key: StateKey) -> bool {
        if self.is_up_to_date(doc, key) {
            return true;
        }
        if self.try_update_incremental(doc, key) {
            if let Some(inc) = self.inc_mut() {
                inc.incremental_updates = inc.incremental_updates.saturating_add(1);
            }
            return true;
        }
        let (prev_inc, prev_full) = self
            .inc_ref()
            .map_or((0, 0), |inc| (inc.incremental_updates, inc.full_rebuilds));
        *self = Self::read(doc, key);
        if let Some(inc) = self.inc_mut() {
            inc.incremental_updates = prev_inc;
            inc.full_rebuilds = prev_full.saturating_add(1);
        }
        false
    }

    /// Returns `true` when `self` already matches `doc` at `key` with zero pending work.
    pub(crate) fn is_up_to_date(&self, doc: &SyncDoc, key: StateKey) -> bool {
        self.inc_ref()
            .is_some_and(|inc| inc.matches_exact(doc, key))
    }

    /// Number of incremental updates applied to this [`Structure`] without a full log replay.
    #[inline]
    pub fn incremental_updates(&self) -> u64 {
        self.inc_ref().map_or(0, |inc| inc.incremental_updates)
    }

    /// Number of full log replays performed to materialize or re-sync this [`Structure`].
    #[inline]
    pub fn full_rebuilds(&self) -> u64 {
        self.inc_ref().map_or(0, |inc| inc.full_rebuilds)
    }

    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        doc: &SyncDoc,
        key: StateKey,
        builder: &Builder<'_>,
        latest: &Latest<'_>,
        order: &[usize],
        gone: &[bool],
        open_new: &FastMap<Id, bool>,
        choices: &ChoiceIndex,
        inc: &mut IncrementalState,
    ) {
        let parts = &builder.parts.all;
        let children = builder.children();
        let mut open_by_behind: FastMap<usize, Vec<OpenPassage>> = FastMap::default();
        for (behind, open) in &builder.parts.open {
            open_by_behind.entry(*behind).or_default().push(open.clone());
        }
        let log_slot = doc.slot_name(key);
        let mut seen_text_block: FastMap<u64, usize> = fast_map_with_capacity(order.len());
        let mut next_rank = RANK_STEP;
        let mut segments: Vec<usize> = Vec::with_capacity(4);
        let mut stack: Vec<usize> = Vec::new();
        for &head in order {
            builder.content_into(head, &children, &mut segments, &mut stack);
            let id = parts[head].id;

            // P4 row 2: proposed `Change::New` block whose acceptance was contested or undone
            // while others' words remain renders as an open passage `{text | }` at its slot; once
            // explicitly chosen `None` with no unseen words (`Some(&false)`), the block is removed.
            if !open_new.is_empty()
                && id.separator.is_none()
                && id.cut == 0
                && let Some(birth_id) = builder.birth_entry(head)
                && let Some(&is_open_new) = open_new.get(&birth_id)
            {
                if !is_open_new {
                    for &s in &segments {
                        self.removed.push(parts[s].id);
                        inc.removed_ranks.push(next_rank);
                    }
                    next_rank = next_rank.saturating_add(RANK_STEP);
                    continue;
                }
                let open_passage = build_open_new_passage(
                    doc,
                    log_slot,
                    birth_id,
                    &segments,
                    parts,
                    choices,
                );
                for &s in &segments {
                    self.homes.insert(parts[s].id, self.blocks.len());
                }
                let attributes = latest.attributes.get(&id).into_iter().flatten();
                self.blocks.push(Block {
                    id,
                    kind: kind_of(latest, parts, head).to_owned(),
                    attributes: attributes
                        .map(|(&name, &value)| (name, value.to_owned()))
                        .collect(),
                    segments: vec![Segment {
                        id,
                        range: 0..0,
                        replaces: false,
                        next: None,
                        inherited_marks: Vec::new(),
                    }],
                    split_from: parts[head].before.map(|b| parts[b].id),
                    open: vec![open_passage],
                });
                inc.block_ranks.push(next_rank);
                inc.block_new_order
                    .push(inc.text_info.get(&id.text).map_or(0, |&(_, o)| o));
                next_rank = next_rank.saturating_add(RANK_STEP);
                continue;
            }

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
                for &s in &segments {
                    self.removed.push(parts[s].id);
                    inc.removed_ranks.push(next_rank);
                }
                next_rank = next_rank.saturating_add(RANK_STEP);
                continue;
            }
            for &s in &segments {
                let seg_id = parts[s].id;
                let bix = self.blocks.len();
                self.homes.insert(seg_id, bix);
                if let Some(prev_bix) = seen_text_block.insert(seg_id.text, bix)
                    && prev_bix != bix
                {
                    inc.multi_block_texts.insert(seg_id.text);
                }
                if gone[s] {
                    self.hidden_segments.insert(seg_id);
                }
            }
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
            inc.block_ranks.push(next_rank);
            inc.block_new_order
                .push(inc.text_info.get(&id.text).map_or(0, |&(_, o)| o));
            next_rank = next_rank.saturating_add(RANK_STEP);
        }
        for (ix, part) in parts.iter().enumerate().filter(|(_, p)| p.dropped) {
            self.replaced.push(part.id);
            let covers = part.covers.iter().map(|&r| self.rewrites[r].id);
            let cov_ix = self.covered.len();
            self.covered.push((segment(part), covers.collect()));
            self.covered_by_text
                .entry(part.id.text)
                .and_modify(|list| list.push(cov_ix))
                .or_insert_with(|| OneOrMore::new(cov_ix));
            inc.replaced_orders.push(part.root_order);
            if let Some(&home) = self.homes.get(&parts[builder.parts.shown(ix)].id) {
                self.homes.insert(part.id, home);
            }
        }
    }

    /// Index of the block that has the segment `id`, wherever that is now.
    pub fn block_of(&self, id: SegmentId) -> Option<usize> {
        self.homes.get(&id).copied()
    }
}
