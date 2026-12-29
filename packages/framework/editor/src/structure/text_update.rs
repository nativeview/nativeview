//! O(segments_of_text) text updates and rank/home helpers for incremental [`Structure`] updates.

use nativeview_sync::{StateKey, SyncDoc};

use crate::FastSet;
use crate::log::{Behind, Place, SegmentId};
use crate::suggest::refresh_suggestion_states_for_text;

use super::Structure;
use super::incremental::RANK_STEP;

impl Structure {
    /// Zero-allocation O(segments_of_text) fast path for local [`crate::Editor::insert_text`].
    /// Works on plain blocks, blocks with settled rewrites, and blocks with open suggestions.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_local_insert(
        &mut self,
        doc: &SyncDoc,
        key: StateKey,
        block_ix: usize,
        seg_ix: usize,
        text_key: StateKey,
        text_at: usize,
        inserted_len: usize,
    ) {
        let raw = text_key.raw();
        let can_fast = self.inc_ref().is_some_and(|inc| {
            inc.key == key
                && inc.doc_id == doc.instance_id()
                && inc.doc_peer == doc.local_peer()
                && inc.doc_epoch == doc.room_epoch()
                && inc.log_ver == doc.slot_data_version(key)
                && inc.says_rev == doc.says_revision()
                && !inc.split_texts.contains_key(&raw)
                && !inc.multi_block_texts.contains(&raw)
        }) && !self.beside_texts.contains(&raw);
        let touches_cut_edge = self.replacement_texts.contains(&raw)
            && self
                .blocks
                .get(block_ix)
                .and_then(|b| b.segments.get(seg_ix))
                .is_some_and(|seg| {
                    (text_at == seg.range.start && seg.id.cut > 0)
                        || (text_at == seg.range.end && seg.next.is_some())
                });
        if !can_fast || touches_cut_edge || !self.blocks[block_ix].open.is_empty() {
            self.update(doc, key);
            return;
        }
        let block = &mut self.blocks[block_ix];
        block.segments[seg_ix].range.end += inserted_len;
        for (i, seg) in block.segments.iter_mut().enumerate() {
            if i != seg_ix && seg.id.text == raw && seg.range.start >= text_at {
                seg.range.start += inserted_len;
                seg.range.end += inserted_len;
            }
        }
        if let Some(indices) = self.covered_by_text.get(&raw) {
            for cov_ix in indices.iter() {
                let cov = &mut self.covered[cov_ix].0;
                if cov.range.start >= text_at {
                    cov.range.start += inserted_len;
                    cov.range.end += inserted_len;
                }
            }
        }
        if self.suggested_texts.contains(&raw) {
            refresh_suggestion_states_for_text(doc, self, raw);
        }
        if let Some(inc) = self.inc_mut() {
            inc.doc_rev = doc.edit_rev();
            inc.incremental_updates = inc.incremental_updates.saturating_add(1);
        }
    }

    pub(super) fn apply_text_updates(
        &mut self,
        doc: &SyncDoc,
        changed_texts: &[StateKey],
        skip: &FastSet<u64>,
    ) -> bool {
        for &tk in changed_texts {
            let raw = tk.raw();
            if skip.contains(&raw) {
                continue;
            }
            if self.replacement_texts.contains(&raw) || self.suggested_texts.contains(&raw) {
                return false;
            }
            let split_segs = self
                .inc_ref()
                .and_then(|inc| inc.split_texts.get(&raw))
                .cloned();
            if let Some(segs) = split_segs {
                if !self.update_split_text(doc, tk, &segs) {
                    return false;
                }
                continue;
            }
            let Some(&block_ix) = self.homes.get(&SegmentId::start(raw)) else {
                return false;
            };
            let Some(block) = self.blocks.get_mut(block_ix) else {
                return false;
            };
            if !block.open.is_empty() {
                return false;
            }
            let Some(seg) = block
                .segments
                .iter_mut()
                .find(|s| s.id == SegmentId::start(raw))
            else {
                return false;
            };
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

    fn update_split_text(&mut self, doc: &SyncDoc, tk: StateKey, segs: &[SegmentId]) -> bool {
        let Some(seq) = doc.read_text(tk) else {
            return false;
        };
        let seps = seq.occurrences(crate::SEPARATOR);
        if seps.len() + 1 != segs.len() {
            return false;
        }
        for (sep, seg) in seps.iter().zip(&segs[1..]) {
            if seg.separator != Some(sep.id.into()) {
                return false;
            }
        }
        let total_len = seq.len();
        for (i, &seg_id) in segs.iter().enumerate() {
            let start = if i == 0 { 0 } else { seps[i - 1].bytes.end };
            let end = if i < seps.len() {
                seps[i].bytes.start
            } else {
                total_len
            };
            let range = start..end;
            if range.is_empty() && self.hidden_segments.contains(&seg_id) {
                return false;
            }
            let Some(&bix) = self.homes.get(&seg_id) else {
                return false;
            };
            let Some(block) = self.blocks.get_mut(bix) else {
                return false;
            };
            if !block.open.is_empty() {
                return false;
            }
            let Some(seg) = block.segments.iter_mut().find(|s| s.id == seg_id) else {
                return false;
            };
            seg.range = range;
        }
        true
    }

    pub(super) fn resolve_insert_index(&self, doc: &SyncDoc, place: Option<Place>) -> Option<usize> {
        let Some(place) = place else {
            return Some(0);
        };
        let inc = self.inc_ref()?;
        let &parent_seg = inc.slot_owner.get(&place.slot)?;
        if inc.active_slot_of.get(&parent_seg) != Some(&place.slot) {
            return None;
        }
        let &parent_idx = self.homes.get(&parent_seg)?;
        let parent_block = self.blocks.get(parent_idx)?;
        if parent_block.id != parent_seg {
            return None;
        }
        let holding = self.resolve_holding_segment(doc, place.behind)?;
        if self.homes.get(&holding) != Some(&parent_idx) {
            return None;
        }
        if inc.slot_has_through.contains(&place.slot)
            && parent_block.segments.last().is_none_or(|s| s.id != holding)
        {
            return None;
        }
        Some(parent_idx + 1)
    }

    pub(super) fn resolve_holding_segment(&self, doc: &SyncDoc, at: Behind) -> Option<SegmentId> {
        let inc = self.inc_ref()?;
        let Some(segs) = inc.split_texts.get(&at.segment.text) else {
            return Some(at.segment);
        };
        if self.replacement_texts.contains(&at.segment.text) {
            return None;
        }
        let Some(ch) = at.char else {
            return Some(at.segment);
        };
        let seq = doc.read_text(at.segment.text_key())?;
        let pos = seq.position(ch.into())?;
        let seps = seq.occurrences(crate::SEPARATOR);
        if seps.len() + 1 != segs.len() {
            return None;
        }
        let idx = seps.partition_point(|sep| sep.position <= pos);
        segs.get(idx).copied()
    }

    pub(super) fn allocate_rank_at(&self, insert_idx: usize) -> Option<u64> {
        let inc = self.inc_ref()?;
        let ranks = &inc.block_ranks;
        let lower = if insert_idx == 0 {
            0
        } else {
            *ranks.get(insert_idx - 1)?
        };
        let upper_live = ranks.get(insert_idx).copied();
        let rem_idx = inc.removed_ranks.partition_point(|&r| r <= lower);
        let upper_removed = inc.removed_ranks.get(rem_idx).copied();
        let upper = match (upper_live, upper_removed) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        match upper {
            Some(u) => {
                let diff = u.checked_sub(lower)?;
                (diff >= 2).then_some(lower + diff / 2)
            }
            None => lower.checked_add(RANK_STEP),
        }
    }

    pub(super) fn shift_homes_from(&mut self, start_idx: usize, delta: isize) {
        if start_idx < self.blocks.len() {
            for (ix, block) in self.blocks[start_idx..].iter().enumerate() {
                let new_ix = start_idx + ix;
                for seg in &block.segments {
                    self.homes.insert(seg.id, new_ix);
                }
            }
        }
        if !self.replaced.is_empty() {
            let threshold = if delta > 0 {
                start_idx.saturating_sub(1)
            } else {
                start_idx
            };
            for &rep_id in &self.replaced {
                if let Some(home) = self.homes.get_mut(&rep_id)
                    && *home >= threshold
                    && let Some(shifted) = home.checked_add_signed(delta)
                {
                    *home = shifted;
                }
            }
        }
    }
}
