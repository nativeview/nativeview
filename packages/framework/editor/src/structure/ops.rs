//! Incremental handlers for block-level structural entries (`New`, `Kind`, `Attribute`, `Hide`,
//! `Join`, `Put` move) on [`Structure`].

use std::collections::BTreeMap;

use nativeview_sync::{StateKey, SyncDoc};

use crate::FastSet;
use crate::log::{self, Behind, Change, Entry, Id, Place, SegmentId};

use super::{Block, Segment, Structure};

impl Structure {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_entry(
        &mut self,
        doc: &SyncDoc,
        key: StateKey,
        rga_pos: usize,
        id: Id,
        entry: Entry,
        is_tail: bool,
        handled_deferred: &mut FastSet<u64>,
    ) -> bool {
        match entry.change {
            Change::New { place, kind } => {
                self.apply_new(doc, key, rga_pos, id, place, kind, is_tail, handled_deferred)
            }
            Change::Kind { segment, kind, .. } => self.apply_kind(rga_pos, segment, kind, is_tail),
            Change::Attribute {
                segment,
                name,
                value,
            } => self.apply_attribute(rga_pos, segment, name, value, is_tail),
            Change::Hide { segment, through } => {
                self.apply_hide(doc, segment, through, handled_deferred)
            }
            Change::Join { segment, onto } if is_tail => self.apply_join(doc, segment, onto),
            Change::Put {
                segment,
                place,
                through: None,
            } if is_tail => self.apply_split_put(doc, id, segment, place, handled_deferred),
            Change::Put {
                segment,
                place,
                through: Some(through),
            } if is_tail => self.apply_move_put(doc, id, segment, place, through),
            Change::Replace {
                stretches,
                seen_marks,
            } if is_tail => self.apply_replace(
                doc,
                key,
                id,
                Entry {
                    change: Change::Replace {
                        stretches,
                        seen_marks,
                    },
                    group: None,
                },
                handled_deferred,
            ),
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_new(
        &mut self,
        doc: &SyncDoc,
        key: StateKey,
        rga_pos: usize,
        id: Id,
        place: Option<Place>,
        kind: String,
        is_tail: bool,
        handled_deferred: &mut FastSet<u64>,
    ) -> bool {
        let text_raw = log::text_of_entry(key, id);
        let text_str = doc.read_text(StateKey(text_raw)).map_or("", |t| t.as_str());
        if text_str.contains(crate::SEPARATOR) {
            return false;
        }
        let place_slot = place.map(|p| p.slot);
        let Some(insert_idx) = self.resolve_insert_index(doc, place) else {
            return false;
        };
        if !is_tail {
            let existing_followers = self
                .inc
                .as_ref()
                .and_then(|inc| inc.slot_followers.get(&place_slot))
                .map_or(0, crate::OneOrMore::len);
            let later_neighbor = self
                .inc
                .as_ref()
                .and_then(|inc| inc.block_new_order.get(insert_idx))
                .is_some_and(|&ord| ord > rga_pos);
            if existing_followers > 0 || later_neighbor {
                return false;
            }
        }
        let Some(rank) = self.allocate_rank_at(insert_idx) else {
            return false;
        };
        let seg_id = SegmentId::start(text_raw);
        let block = Block {
            id: seg_id,
            kind,
            attributes: BTreeMap::new(),
            segments: vec![Segment {
                id: seg_id,
                range: 0..text_str.len(),
                replaces: false,
                next: None,
                inherited_marks: Vec::new(),
            }],
            split_from: None,
            open: Vec::new(),
        };
        self.blocks.insert(insert_idx, block);
        self.homes.insert(seg_id, insert_idx);
        self.shift_homes_from(insert_idx + 1, 1);
        self.slots.insert(seg_id, id);
        if let Some(inc) = self.inc_mut() {
            inc.block_ranks.insert(insert_idx, rank);
            inc.block_new_order.insert(insert_idx, rga_pos);
            inc.active_slot_of.insert(seg_id, id);
            inc.slot_owner.insert(id, seg_id);
            inc.record_follower(place);
            inc.text_info.insert(text_raw, (id, rga_pos));
        }
        handled_deferred.insert(text_raw);
        true
    }

    fn apply_kind(
        &mut self,
        rga_pos: usize,
        segment: SegmentId,
        kind: String,
        is_tail: bool,
    ) -> bool {
        if !self.suggestions.is_empty()
            && self.suggestions.iter().any(|s| {
                s.parts.iter().any(|p| {
                    matches!(p.edit, crate::suggest::SuggestedEdit::SetKind { block, .. } if block == segment)
                })
            })
        {
            return false;
        }
        if !is_tail
            && self
                .inc
                .as_ref()
                .and_then(|inc| inc.explicit_kinds.get(&segment))
                .is_some_and(|&prev_pos| prev_pos > rga_pos)
        {
            return true;
        }
        if let Some(inc) = self.inc_ref()
            && let Some(segs) = inc.split_texts.get(&segment.text)
            && let Some(pos) = segs.iter().position(|&s| s == segment)
            && segs[pos + 1..]
                .iter()
                .any(|s| !inc.explicit_kinds.contains_key(s))
        {
            return false;
        }
        let Some(&bix) = self.homes.get(&segment) else {
            return false;
        };
        let Some(block) = self.blocks.get_mut(bix) else {
            return false;
        };
        if block.id != segment {
            return false;
        }
        block.kind = kind;
        if let Some(inc) = self.inc_mut() {
            inc.explicit_kinds.insert(segment, rga_pos);
        }
        true
    }

    fn apply_attribute(
        &mut self,
        rga_pos: usize,
        segment: SegmentId,
        name: u16,
        value: Option<String>,
        is_tail: bool,
    ) -> bool {
        if !is_tail
            && self
                .inc
                .as_ref()
                .and_then(|inc| inc.attr_orders.get(&(segment, name)))
                .is_some_and(|&prev_pos| prev_pos > rga_pos)
        {
            return true;
        }
        let Some(&bix) = self.homes.get(&segment) else {
            return false;
        };
        let Some(block) = self.blocks.get_mut(bix) else {
            return false;
        };
        if block.id != segment {
            return false;
        }
        match value {
            Some(v) => {
                block.attributes.insert(name, v);
            }
            None => {
                block.attributes.remove(&name);
            }
        }
        if let Some(inc) = self.inc_mut() {
            inc.attr_orders.insert((segment, name), rga_pos);
        }
        true
    }

    fn apply_hide(
        &mut self,
        doc: &SyncDoc,
        segment: SegmentId,
        through: Behind,
        handled_deferred: &mut FastSet<u64>,
    ) -> bool {
        if through.segment != segment
            || self.replacement_texts.contains(&segment.text)
            || self
                .inc
                .as_ref()
                .is_some_and(|inc| inc.split_texts.contains_key(&segment.text))
        {
            return false;
        }
        let Some(&bix) = self.homes.get(&segment) else {
            return false;
        };
        // Refresh live lengths for segments of this block first so a single-transaction
        // text-delete + Hide (e.g. `Editor::remove_block`) observes empty text immediately.
        {
            let Some(block) = self.blocks.get_mut(bix) else {
                return false;
            };
            if !block.open.is_empty() {
                return false;
            }
            for s in &mut block.segments {
                if self.replacement_texts.contains(&s.id.text)
                    || self
                        .inc
                        .as_ref()
                        .is_some_and(|inc| inc.split_texts.contains_key(&s.id.text))
                {
                    return false;
                }
                let text_str = doc.read_text(s.id.text_key()).map_or("", |t| t.as_str());
                if text_str.contains(crate::SEPARATOR) {
                    return false;
                }
                s.range = 0..text_str.len();
                handled_deferred.insert(s.id.text);
            }
        }
        self.hidden_segments.insert(segment);
        let should_remove = {
            let Some(block) = self.blocks.get(bix) else {
                return false;
            };
            block.open.is_empty()
                && block
                    .segments
                    .iter()
                    .all(|s| s.range.is_empty() && self.hidden_segments.contains(&s.id))
        };
        if should_remove {
            if !self.suggestions.is_empty() {
                return false;
            }
            let block = self.blocks.remove(bix);
            let rank = self
                .inc_mut()
                .map(|inc| {
                    inc.block_new_order.remove(bix);
                    inc.block_ranks.remove(bix)
                })
                .unwrap_or(0);
            for s in &block.segments {
                self.homes.remove(&s.id);
                self.hidden_segments.remove(&s.id);
                handled_deferred.insert(s.id.text);
            }
            self.shift_homes_from(bix, -1);
            if let Some(inc_arc) = self.inc.as_mut() {
                let inc = std::sync::Arc::make_mut(inc_arc);
                let pos = inc.removed_ranks.partition_point(|&r| r <= rank);
                for (offset, s) in block.segments.iter().enumerate() {
                    self.removed.insert(pos + offset, s.id);
                    inc.removed_ranks.insert(pos + offset, rank);
                }
            }
        }
        true
    }

    fn apply_join(&mut self, doc: &SyncDoc, segment: SegmentId, onto: Option<Behind>) -> bool {
        if !self.suggestions.is_empty() {
            return false;
        }
        let Some(behind) = onto else {
            return false;
        };
        if self.replacement_texts.contains(&segment.text)
            || self.replacement_texts.contains(&behind.segment.text)
        {
            return false;
        }
        let Some(&rear_idx) = self.homes.get(&segment) else {
            return false;
        };
        let Some(holding_seg) = self.resolve_holding_segment(doc, behind) else {
            return false;
        };
        let Some(&front_idx) = self.homes.get(&holding_seg) else {
            return false;
        };
        if front_idx == rear_idx {
            return false;
        }
        let (front_ok, rear_ok) = {
            let front = &self.blocks[front_idx];
            let rear = &self.blocks[rear_idx];
            let f_ok = front.open.is_empty()
                && front.segments.last().is_some_and(|s| s.id == holding_seg)
                && !front
                    .segments
                    .iter()
                    .any(|s| self.replacement_texts.contains(&s.id.text));
            let r_ok = rear.open.is_empty()
                && rear.id == segment
                && !rear
                    .segments
                    .iter()
                    .any(|s| self.replacement_texts.contains(&s.id.text));
            (f_ok, r_ok)
        };
        if !front_ok || !rear_ok {
            return false;
        }
        if let Some(inc) = self.inc_ref() {
            if let Some(rear_slot) = inc.active_slot_of.get(&segment)
                && inc.slot_has_through.contains(rear_slot)
            {
                return false;
            }
            if let Some(split_segs) = inc.split_texts.get(&segment.text) {
                let simple_pair_without_followers = holding_seg.text == segment.text
                    && split_segs.len() == 2
                    && inc
                        .active_slot_of
                        .get(&segment)
                        .is_some_and(|rear_slot| !inc.slot_followers.contains_key(&Some(*rear_slot)))
                    && inc
                        .active_slot_of
                        .get(&split_segs[0])
                        .is_some_and(|front_slot| {
                            inc.slot_followers
                                .get(&Some(*front_slot))
                                .is_none_or(|f| f.len() <= 1)
                        });
                if !simple_pair_without_followers {
                    return false;
                }
            }
        }
        let rear = self.blocks.remove(rear_idx);
        if let Some(inc) = self.inc_mut() {
            inc.block_ranks.remove(rear_idx);
            inc.block_new_order.remove(rear_idx);
        }
        self.shift_homes_from(rear_idx, -1);
        let new_front_idx = if rear_idx < front_idx {
            front_idx - 1
        } else {
            front_idx
        };
        for seg in &rear.segments {
            self.homes.insert(seg.id, new_front_idx);
        }
        self.blocks[new_front_idx].segments.extend(rear.segments);
        true
    }

    fn apply_move_put(
        &mut self,
        doc: &SyncDoc,
        entry_id: Id,
        segment: SegmentId,
        place: Option<Place>,
        through: Behind,
    ) -> bool {
        let Some(&src_idx) = self.homes.get(&segment) else {
            return false;
        };
        let src_has_complex_text = self.blocks[src_idx].segments.iter().any(|s| {
            self.replacement_texts.contains(&s.id.text)
                || self
                    .inc
                    .as_ref()
                    .is_some_and(|inc| inc.split_texts.contains_key(&s.id.text))
        });
        if src_has_complex_text
            || self.blocks[src_idx].id != segment
            || !self.blocks[src_idx].open.is_empty()
            || self
                .blocks[src_idx]
                .segments
                .last()
                .is_none_or(|s| s.id != through.segment)
            || self.resolve_holding_segment(doc, through) != Some(through.segment)
        {
            return false;
        }
        let Some(raw_dst) = self.resolve_insert_index(doc, place) else {
            return false;
        };
        if place.is_some() && raw_dst == src_idx + 1 {
            self.slots.insert(segment, entry_id);
            if let Some(inc) = self.inc_mut() {
                inc.active_slot_of.insert(segment, entry_id);
                inc.slot_owner.insert(entry_id, segment);
                inc.slot_has_through.insert(entry_id);
                inc.record_follower(place);
            }
            return true;
        }
        let block = self.blocks.remove(src_idx);
        let old_new_order = self
            .inc_mut()
            .map(|inc| {
                inc.block_ranks.remove(src_idx);
                inc.block_new_order.remove(src_idx)
            })
            .unwrap_or(0);
        let dst_idx = if src_idx < raw_dst {
            raw_dst - 1
        } else {
            raw_dst
        };
        let Some(rank) = self.allocate_rank_at(dst_idx) else {
            return false;
        };
        self.blocks.insert(dst_idx, block);
        if let Some(inc) = self.inc_mut() {
            inc.block_ranks.insert(dst_idx, rank);
            inc.block_new_order.insert(dst_idx, old_new_order);
            inc.active_slot_of.insert(segment, entry_id);
            inc.slot_owner.insert(entry_id, segment);
            inc.slot_has_through.insert(entry_id);
            inc.record_follower(place);
        }
        self.slots.insert(segment, entry_id);
        let lo = src_idx.min(dst_idx);
        let hi = src_idx.max(dst_idx);
        for ix in lo..=hi {
            for seg in &self.blocks[ix].segments {
                self.homes.insert(seg.id, ix);
            }
        }
        if !self.replaced.is_empty() {
            for &rep_id in &self.replaced {
                if let Some(home) = self.homes.get_mut(&rep_id) {
                    if *home == src_idx {
                        *home = dst_idx;
                    } else if src_idx < dst_idx && *home > src_idx && *home <= dst_idx {
                        *home -= 1;
                    } else if dst_idx < src_idx && *home >= dst_idx && *home < src_idx {
                        *home += 1;
                    }
                }
            }
        }
        true
    }
}
