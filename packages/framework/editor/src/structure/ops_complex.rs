//! Incremental handlers for block splits (`Put` with separator) and localized single-block
//! replacements (`Change::Replace`) on [`Structure`].

use std::collections::BTreeMap;

use nativeview_crdt::says::Stand;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::TextSeq;
use nativeview_sync::{StateKey, SyncDoc};

use crate::build::Builder;
use crate::log::{self, Change, Entry, Id, Latest, Logged, Order, Place, SegmentId};
use crate::parts::{Parts, Source};
use crate::replace::{ChoiceIndex, read_rewrites};
use crate::{FastMap, FastSet, OneOrMore};

use super::{Block, Segment, Structure, kind_of, segment};

impl Structure {
    pub(super) fn apply_split_put(
        &mut self,
        doc: &SyncDoc,
        entry_id: Id,
        rear: SegmentId,
        place: Option<Place>,
        handled_deferred: &mut FastSet<u64>,
    ) -> bool {
        let Some(sep_id) = rear.separator else {
            return false;
        };
        if rear.cut != 0
            || self.homes.contains_key(&rear)
            || self.replacement_texts.contains(&rear.text)
            || !self.suggestions.is_empty()
        {
            return false;
        }
        let Some(place) = place else {
            return false;
        };
        let Some(seq) = doc.read_text(rear.text_key()) else {
            return false;
        };
        let seps = seq.occurrences(crate::SEPARATOR);
        let Some(new_sep_idx) = seps.iter().position(|o| Id::from(o.id) == sep_id) else {
            return false;
        };
        let prev_segs: Vec<SegmentId> = self
            .inc
            .as_ref()
            .and_then(|inc| inc.split_texts.get(&rear.text))
            .cloned()
            .unwrap_or_else(|| vec![SegmentId::start(rear.text)]);
        if seps.len() != prev_segs.len() {
            return false;
        }
        for (i, &seg) in prev_segs[1..].iter().enumerate() {
            let sep_pos = if i < new_sep_idx { i } else { i + 1 };
            if seg.separator != Some(seps[sep_pos].id.into()) {
                return false;
            }
        }
        let front_seg_id = prev_segs[new_sep_idx];
        let Some(&front_idx) = self.homes.get(&front_seg_id) else {
            return false;
        };
        let front_block_id = self.blocks[front_idx].id;
        // When `front_seg_id` was joined onto an earlier segment (`front_block_id != front_seg_id`),
        // `Structure::read` derives the split rear's kind from `front_seg_id`'s own text/kind rather
        // than the enclosing block's kind; fall back cleanly to full read.
        if front_block_id != front_seg_id {
            return false;
        }
        let place_valid = self.inc_ref().is_some_and(|inc| {
            inc.active_slot_of.get(&front_block_id) == Some(&place.slot)
                && !inc.slot_has_through.contains(&place.slot)
                && !inc
                    .slot_followers
                    .get(&Some(place.slot))
                    .is_some_and(|f| f.len() > 1)
        });
        if !place_valid
            || !self.blocks[front_idx].open.is_empty()
            || self
                .blocks[front_idx]
                .segments
                .last()
                .is_none_or(|s| s.id != front_seg_id)
            || self.hidden_segments.contains(&front_seg_id)
        {
            return false;
        }
        if let Some(ch) = place.behind.char {
            let Some(pos) = seq.position(ch.into()) else {
                return false;
            };
            if pos >= seps[new_sep_idx].position {
                return false;
            }
        } else if place.behind.segment != front_seg_id
            && self.homes.get(&place.behind.segment) != Some(&front_idx)
        {
            return false;
        }

        let insert_idx = front_idx + 1;
        let Some(rank) = self.allocate_rank_at(insert_idx) else {
            return false;
        };

        let mut next_segs = prev_segs;
        next_segs.insert(new_sep_idx + 1, rear);
        let old_next = next_segs.get(new_sep_idx + 2).copied();

        let total_len = seq.len();
        for (i, &sid) in next_segs.iter().enumerate() {
            if sid == rear {
                continue;
            }
            let start = if i == 0 { 0 } else { seps[i - 1].bytes.end };
            let end = if i < seps.len() {
                seps[i].bytes.start
            } else {
                total_len
            };
            let Some(&bix) = self.homes.get(&sid) else {
                return false;
            };
            let Some(seg) = self.blocks[bix].segments.iter_mut().find(|s| s.id == sid) else {
                return false;
            };
            seg.range = start..end;
            if sid == front_seg_id {
                seg.next = Some(rear);
            }
        }
        if let Some(after_id) = old_next
            && let Some(&after_bix) = self.homes.get(&after_id)
            && self.blocks[after_bix].id == after_id
        {
            self.blocks[after_bix].split_from = Some(rear);
        }

        let rear_start = seps[new_sep_idx].bytes.end;
        let rear_end = seps
            .get(new_sep_idx + 1)
            .map_or(total_len, |o| o.bytes.start);
        let inherited_kind = self.blocks[front_idx].kind.clone();
        let rear_block = Block {
            id: rear,
            kind: inherited_kind,
            attributes: BTreeMap::new(),
            segments: vec![Segment {
                id: rear,
                range: rear_start..rear_end,
                replaces: false,
                next: old_next,
                inherited_marks: Vec::new(),
            }],
            split_from: Some(front_seg_id),
            open: Vec::new(),
        };
        let text_order = self
            .inc
            .as_ref()
            .and_then(|inc| inc.text_info.get(&rear.text))
            .map(|&(_, o)| o)
            .unwrap_or(0);
        self.blocks.insert(insert_idx, rear_block);
        self.homes.insert(rear, insert_idx);
        self.shift_homes_from(insert_idx + 1, 1);
        self.slots.insert(rear, entry_id);
        if let Some(inc) = self.inc_mut() {
            inc.block_ranks.insert(insert_idx, rank);
            inc.block_new_order.insert(insert_idx, text_order);
            inc.active_slot_of.insert(rear, entry_id);
            inc.slot_owner.insert(entry_id, rear);
            let reparent = inc
                .slot_followers
                .get(&Some(place.slot))
                .filter(|f| f.len() == 1)
                .and_then(|f| f.first())
                .filter(|b| {
                    b.segment.text == rear.text
                        && b.char
                            .and_then(|c| seq.position(c.into()))
                            .is_some_and(|pos| pos > seps[new_sep_idx].position)
                });
            if let Some(moved_behind) = reparent {
                inc.slot_followers.remove(&Some(place.slot));
                inc.slot_followers
                    .insert(Some(entry_id), OneOrMore::new(Some(moved_behind)));
            }
            inc.record_follower(Some(place));
            inc.split_texts.insert(rear.text, next_segs);
            inc.multi_block_texts.insert(rear.text);
        }
        handled_deferred.insert(rear.text);
        true
    }

    pub(super) fn apply_replace(
        &mut self,
        doc: &SyncDoc,
        key: StateKey,
        rep_id: Id,
        rep_entry: Entry,
        handled_deferred: &mut FastSet<u64>,
    ) -> bool {
        let Change::Replace { ref stretches, .. } = rep_entry.change else {
            return false;
        };
        if stretches.len() != 1 {
            return false;
        }
        let target_text = stretches[0].text;
        if self.replacement_texts.contains(&target_text)
            || self.suggested_texts.contains(&target_text)
        {
            return false;
        }
        let root_seg = SegmentId::start(target_text);
        let Some(&bix) = self.homes.get(&root_seg) else {
            return false;
        };
        let (birth_entry, block_new_order) = match self.inc_ref() {
            Some(inc) => {
                if inc.split_texts.contains_key(&target_text) {
                    return false;
                }
                let Some(&(birth, _)) = inc.text_info.get(&target_text) else {
                    return false;
                };
                (birth, inc.block_new_order[bix])
            }
            None => return false,
        };
        let block_ok = self.blocks[bix].id == root_seg
            && self.blocks[bix].segments.len() == 1
            && self.blocks[bix].open.is_empty()
            && !self.hidden_segments.contains(&root_seg);
        if !block_ok {
            return false;
        }

        let rep_unit = doc
            .unit_of(rep_id.into())
            .map_or_else(|| IdSpan::new(rep_id.into(), 1), |u| u.ids);
        let rep_text = log::text_of_entry(key, rep_id);
        let local_logged = vec![
            Logged {
                order: (1, birth_entry),
                entry: Entry {
                    change: Change::New {
                        place: None,
                        kind: self.blocks[bix].kind.clone(),
                    },
                    group: None,
                },
                stand: Stand::Unsaid,
                proposed: false,
                unit_ids: IdSpan::new(birth_entry.into(), 1),
                text_raw: target_text,
            },
            Logged {
                order: (2, rep_id),
                entry: rep_entry,
                stand: doc.stand(key, rep_id.into()),
                proposed: doc.is_proposed(rep_id.into()),
                unit_ids: rep_unit,
                text_raw: rep_text,
            },
        ];
        let choices = ChoiceIndex::default();
        let open_new = FastMap::default();
        let effects = log::effects(doc, key, &local_logged, &open_new);
        let latest = Latest::read(key, &effects);
        let local_reps = read_rewrites(doc, key, &local_logged, &choices);
        if local_reps.len() != 1 {
            return false;
        }
        let source = Source {
            doc,
            key,
            rewrites: &local_reps,
            empty: TextSeq::new(),
        };
        let parts = Parts::read(&source, &effects, |id| latest.is_joined(id));
        let own = |order: &Order| SegmentId::start(log::text_of_entry(key, order.1));
        let builder = Builder::new(doc, parts, &effects, &latest, own);
        let order = builder.walk();
        let gone = builder.hidden(&latest);
        if order.len() != 1 {
            return false;
        }
        let head = order[0];
        let parts_slice = &builder.parts.all;
        if parts_slice[head].id != root_seg {
            return false;
        }
        let children = builder.children();
        let mut segments = Vec::with_capacity(4);
        let mut stack = Vec::new();
        builder.content_into(head, &children, &mut segments, &mut stack);
        let mut open = Vec::new();
        for (pos, seg_ix) in segments.iter().enumerate() {
            for (behind, p) in &builder.parts.open {
                if behind == seg_ix {
                    open.push(crate::replace::OpenPassage {
                        at: pos + 1,
                        ..p.clone()
                    });
                }
            }
        }
        if open.is_empty()
            && segments
                .iter()
                .all(|&s| gone[s] && parts_slice[s].range.is_empty())
        {
            return false;
        }

        let new_segments: Vec<Segment> =
            segments.iter().map(|&s| segment(&parts_slice[s])).collect();
        let new_kind = kind_of(&latest, parts_slice, head).to_owned();
        self.blocks[bix].kind = new_kind;
        self.blocks[bix].segments = new_segments;
        self.blocks[bix].open = open;

        for &s in &segments {
            self.homes.insert(parts_slice[s].id, bix);
        }
        let rep_text = log::text_of_entry(key, rep_id);
        self.replacement_texts.insert(target_text);
        self.replacement_texts.insert(rep_text);
        self.rewrites.push(local_reps[0].clone());

        let insert_at = self.inc_ref().map_or(self.replaced.len(), |inc| {
            inc.replaced_orders
                .partition_point(|&o| o <= block_new_order)
        });
        for (offset, (ix, part)) in parts_slice
            .iter()
            .enumerate()
            .filter(|(_, p)| p.dropped)
            .enumerate()
        {
            self.replaced.insert(insert_at + offset, part.id);
            let covers: Vec<Id> = part.covers.iter().map(|&r| local_reps[r].id).collect();
            let cov_ix = self.covered.len();
            self.covered.push((segment(part), covers));
            self.covered_by_text
                .entry(part.id.text)
                .and_modify(|list| list.push(cov_ix))
                .or_insert_with(|| OneOrMore::new(cov_ix));
            if let Some(inc) = self.inc_mut() {
                inc.replaced_orders
                    .insert(insert_at + offset, block_new_order);
            }
            if let Some(&home) = self.homes.get(&parts_slice[builder.parts.shown(ix)].id) {
                self.homes.insert(part.id, home);
            }
        }
        handled_deferred.insert(target_text);
        handled_deferred.insert(rep_text);
        true
    }
}
