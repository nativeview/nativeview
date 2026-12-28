//! Incremental watermark state, text updates, and delta dispatch for [`Structure`].

use std::collections::{HashMap, HashSet};

use nativeview_crdt::{OpId, PeerId};
use nativeview_sync::{StateKey, SyncDoc};

use crate::log::{self, Behind, Change, Effect, Entry, Id, Logged, Place, SegmentId};
use crate::parts::Parts;

use super::Structure;

/// Initial spacing between consecutive block walk ranks (`2^32` gives 32 bisections per gap).
pub(super) const RANK_STEP: u64 = 1u64 << 32;

#[derive(Debug, Clone)]
pub(crate) struct IncrementalState {
    pub(crate) key: StateKey,
    pub(crate) doc_id: u64,
    pub(crate) doc_peer: PeerId,
    pub(crate) doc_epoch: u32,
    pub(crate) doc_rev: u64,
    pub(crate) log_ver: u32,
    pub(crate) says_rev: u64,
    pub(crate) rga_total_nodes: usize,
    pub(crate) op_ids: Vec<OpId>,
    /// Authoritative `segment -> active slot Id` (never speculatively mutated by `Transaction::push`).
    pub(crate) active_slot_of: HashMap<SegmentId, Id>,
    /// Reverse lookup `slot Id -> segment` for active and historical slots.
    pub(crate) slot_owner: HashMap<Id, SegmentId>,
    /// Slots created with `through: Some(...)` (moved blocks that can acquire split companions).
    pub(crate) slot_has_through: HashSet<Id>,
    /// Number of slots referencing each parent slot (`None` = document start).
    pub(crate) slot_follower_count: HashMap<Option<Id>, usize>,
    /// Creation RGA entry `Id` for each text created by `Change::New`.
    pub(crate) text_birth_entry: HashMap<u64, Id>,
    /// 1-based RGA order of each text's `Change::New` entry (for exact `replaced` ordering).
    pub(crate) text_new_order: HashMap<u64, usize>,
    /// 1-based RGA order of latest explicit `Change::Kind` per segment.
    pub(crate) explicit_kinds: HashMap<SegmentId, usize>,
    /// 1-based RGA order of latest `Change::Attribute` per `(segment, name)`.
    pub(crate) attr_orders: HashMap<(SegmentId, u16), usize>,
    /// Texts currently split into `> 1` segments, storing segments in text order.
    pub(crate) split_texts: HashMap<u64, Vec<SegmentId>>,
    /// Monotonic fractional walk ranks parallel to `Structure::blocks`.
    pub(crate) block_ranks: Vec<u64>,
    /// Monotonic fractional walk ranks parallel to `Structure::removed`.
    pub(crate) removed_ranks: Vec<u64>,
    /// Creation RGA order parallel to `Structure::blocks`.
    pub(crate) block_new_order: Vec<usize>,
    /// Creation RGA order parallel to `Structure::replaced` / `Structure::covered`.
    pub(crate) replaced_orders: Vec<usize>,
    pub(crate) incremental_updates: u64,
    pub(crate) full_rebuilds: u64,
}

impl IncrementalState {
    pub(crate) fn from_full_read(
        doc: &SyncDoc,
        key: StateKey,
        logged: &[Logged],
        effects: &[Effect<'_>],
        parts: &Parts,
        standing_slots: &HashMap<SegmentId, Id>,
    ) -> Self {
        let (rga_total_nodes, op_ids) = doc
            .read_rga(key)
            .map_or((0, Vec::new()), |rga| {
                (rga.total_nodes(), rga.visible_ids().to_vec())
            });
        let mut slot_owner = HashMap::with_capacity(standing_slots.len());
        let mut slot_has_through = HashSet::new();
        let mut slot_follower_count: HashMap<Option<Id>, usize> = HashMap::new();
        let mut text_birth_entry = HashMap::new();
        let mut text_new_order = HashMap::new();
        let mut explicit_kinds = HashMap::new();
        let mut attr_orders = HashMap::new();

        for effect in effects {
            let rga_pos = effect.order.0 as usize;
            let entry_id = effect.order.1;
            match effect.change {
                Change::New { place, .. } => {
                    let text = log::text_of_entry(key, entry_id);
                    let seg = SegmentId::start(text);
                    slot_owner.insert(entry_id, seg);
                    text_birth_entry.insert(text, entry_id);
                    text_new_order.insert(text, rga_pos);
                    *slot_follower_count
                        .entry(place.map(|p| p.slot))
                        .or_insert(0) += 1;
                }
                Change::Put {
                    segment,
                    place,
                    through,
                } => {
                    slot_owner.insert(entry_id, *segment);
                    if through.is_some() {
                        slot_has_through.insert(entry_id);
                    }
                    *slot_follower_count
                        .entry(place.map(|p| p.slot))
                        .or_insert(0) += 1;
                }
                Change::Kind { segment, .. } if effect.is_on => {
                    explicit_kinds.insert(*segment, rga_pos);
                }
                Change::Attribute { segment, name, .. } if effect.is_on => {
                    attr_orders.insert((*segment, *name), rga_pos);
                }
                _ => {}
            }
        }
        let _ = logged;

        let mut by_text: HashMap<u64, Vec<SegmentId>> = HashMap::new();
        for part in &parts.all {
            if part.id.cut == 0 {
                by_text.entry(part.id.text).or_default().push(part.id);
            }
        }
        by_text.retain(|_, segs| segs.len() > 1);

        Self {
            key,
            doc_id: doc.instance_id(),
            doc_peer: doc.local_peer(),
            doc_epoch: doc.room_epoch(),
            doc_rev: doc.edit_rev(),
            log_ver: doc.slot_data_version(key),
            says_rev: doc.says_revision(),
            rga_total_nodes,
            op_ids,
            active_slot_of: standing_slots.clone(),
            slot_owner,
            slot_has_through,
            slot_follower_count,
            text_birth_entry,
            text_new_order,
            explicit_kinds,
            attr_orders,
            split_texts: by_text,
            block_ranks: Vec::new(),
            removed_ranks: Vec::new(),
            block_new_order: Vec::new(),
            replaced_orders: Vec::new(),
            incremental_updates: 0,
            full_rebuilds: 1,
        }
    }

    #[inline]
    pub(crate) fn matches_exact(&self, doc: &SyncDoc, key: StateKey) -> bool {
        self.key == key
            && self.doc_id == doc.instance_id()
            && self.doc_peer == doc.local_peer()
            && self.doc_epoch == doc.room_epoch()
            && self.doc_rev == doc.edit_rev()
            && self.log_ver == doc.slot_data_version(key)
            && self.says_rev == doc.says_revision()
    }

    fn shift_orders_for_insertions(&mut self, inserted_1based: &[usize]) {
        // `inserted_1based` holds strictly increasing final 1-based positions, so
        // `thresholds[i] = inserted_1based[i] - i` is monotonically non-decreasing and
        // `orig` shifts by the count of thresholds `<= orig` in O(log K).
        let thresholds: Vec<usize> = inserted_1based
            .iter()
            .enumerate()
            .map(|(i, &ins)| ins.saturating_sub(i))
            .collect();
        let shift = |pos: &mut usize| {
            let k = thresholds.partition_point(|&t| t <= *pos);
            *pos += k;
        };
        for v in self.text_new_order.values_mut() {
            shift(v);
        }
        for v in self.explicit_kinds.values_mut() {
            shift(v);
        }
        for v in self.attr_orders.values_mut() {
            shift(v);
        }
        for v in &mut self.block_new_order {
            shift(v);
        }
        for v in &mut self.replaced_orders {
            shift(v);
        }
    }
}

enum DecodedDelta {
    Unknown,
    Known {
        rga_pos: usize,
        id: Id,
        entry: Box<Entry>,
    },
}

impl Structure {
    pub(super) fn try_update_incremental(&mut self, doc: &SyncDoc, key: StateKey) -> bool {
        let Some(inc) = self.inc.as_ref() else {
            return false;
        };
        if inc.key != key
            || inc.doc_id != doc.instance_id()
            || inc.doc_peer != doc.local_peer()
            || inc.doc_epoch != doc.room_epoch()
        {
            return false;
        }
        let doc_rev = doc.edit_rev();
        let log_ver = doc.slot_data_version(key);
        let says_rev = doc.says_revision();
        if says_rev != inc.says_rev {
            return false;
        }
        let Some(changed_keys) = doc.modified_keys_since(inc.doc_rev) else {
            return false;
        };

        // Fast path 1: log slot untouched -> text-only delta.
        if log_ver == inc.log_ver && !changed_keys.contains(&key) {
            if !self.apply_text_updates(doc, &changed_keys, &HashSet::new()) {
                return false;
            }
            if let Some(inc) = self.inc.as_mut() {
                inc.doc_rev = doc_rev;
            }
            return true;
        }

        // Log slot changed: inspect RGA delta without decoding unchanged entries.
        let Some(rga) = doc.read_rga(key) else {
            return false;
        };
        let visible_ids = rga.visible_ids();
        let new_total = rga.total_nodes();
        let prev_len = inc.op_ids.len();
        let prev_total = inc.rga_total_nodes;
        if visible_ids.len() < prev_len
            || new_total < prev_total
            || (visible_ids.len() - prev_len) != (new_total - prev_total)
        {
            return false;
        }

        let is_pure_tail = prev_len == 0
            || (visible_ids[0] == inc.op_ids[0]
                && visible_ids[prev_len - 1] == inc.op_ids[prev_len - 1]);

        let new_ops: Vec<(usize, OpId)> = if is_pure_tail {
            visible_ids[prev_len..]
                .iter()
                .enumerate()
                .map(|(i, &op)| (prev_len + i + 1, op))
                .collect()
        } else {
            let Some(diff) = diff_inserted_ops(&inc.op_ids, visible_ids) else {
                return false;
            };
            diff
        };

        let mut decoded = Vec::with_capacity(new_ops.len());
        let mut deferred_texts: HashSet<u64> = HashSet::new();
        for &(rga_pos, op_id) in &new_ops {
            let Some(node) = rga.get(op_id) else {
                return false;
            };
            match Entry::from_value(&node.value) {
                None => decoded.push(DecodedDelta::Unknown),
                Some(entry) => {
                    if entry.suggested.is_some() || !doc.stand(key, op_id).is_on() {
                        return false;
                    }
                    let id: Id = op_id.into();
                    match &entry.change {
                        Change::New { .. } => {
                            deferred_texts.insert(log::text_of_entry(key, id));
                        }
                        Change::Put {
                            segment,
                            through: None,
                            ..
                        } if segment.separator.is_some()
                            && segment.cut == 0
                            && !self.homes.contains_key(segment) =>
                        {
                            deferred_texts.insert(segment.text);
                        }
                        Change::Replace { stretches, .. } => {
                            deferred_texts.insert(log::text_of_entry(key, id));
                            for s in stretches {
                                deferred_texts.insert(s.text);
                            }
                        }
                        Change::Accept { .. } => return false,
                        _ => {}
                    }
                    decoded.push(DecodedDelta::Known {
                        rga_pos,
                        id,
                        entry: Box::new(entry),
                    });
                }
            }
        }

        if !is_pure_tail {
            let inserted_positions: Vec<usize> = new_ops.iter().map(|&(p, _)| p).collect();
            if let Some(inc_mut) = self.inc.as_mut() {
                inc_mut.shift_orders_for_insertions(&inserted_positions);
            }
        }

        let text_keys: Vec<StateKey> = changed_keys
            .iter()
            .copied()
            .filter(|&k| k != key)
            .collect();
        if !self.apply_text_updates(doc, &text_keys, &deferred_texts) {
            return false;
        }

        let mut handled_deferred: HashSet<u64> = HashSet::new();
        for item in decoded {
            match item {
                DecodedDelta::Unknown => self.unknown_entries += 1,
                DecodedDelta::Known { rga_pos, id, entry } => {
                    let is_tail = rga_pos > prev_len;
                    if !self.apply_entry(
                        doc,
                        key,
                        rga_pos,
                        id,
                        *entry,
                        is_tail,
                        &mut handled_deferred,
                    ) {
                        return false;
                    }
                }
            }
        }

        for tk in &text_keys {
            let raw = tk.raw();
            if deferred_texts.contains(&raw) && !handled_deferred.contains(&raw) {
                return false;
            }
        }

        if let Some(inc) = self.inc.as_mut() {
            if is_pure_tail {
                inc.op_ids.extend_from_slice(&visible_ids[prev_len..]);
            } else {
                inc.op_ids.clear();
                inc.op_ids.extend_from_slice(visible_ids);
            }
            inc.rga_total_nodes = new_total;
            inc.doc_rev = doc_rev;
            inc.log_ver = log_ver;
            inc.says_rev = says_rev;
        }
        true
    }

    fn apply_text_updates(
        &mut self,
        doc: &SyncDoc,
        changed_texts: &[StateKey],
        skip: &HashSet<u64>,
    ) -> bool {
        for &tk in changed_texts {
            let raw = tk.raw();
            if skip.contains(&raw) {
                continue;
            }
            if self.replacement_texts.contains(&raw) {
                return false;
            }
            let split_segs = self
                .inc
                .as_ref()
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
        let inc = self.inc.as_ref()?;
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
        let inc = self.inc.as_ref()?;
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
        let inc = self.inc.as_ref()?;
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

fn diff_inserted_ops(prev: &[OpId], cur: &[OpId]) -> Option<Vec<(usize, OpId)>> {
    let expected = cur.len().checked_sub(prev.len())?;
    let mut inserted = Vec::with_capacity(expected);
    let (mut i, mut j) = (0usize, 0usize);
    while j < cur.len() {
        if i < prev.len() && prev[i] == cur[j] {
            i += 1;
        } else {
            inserted.push((j + 1, cur[j]));
        }
        j += 1;
    }
    (i == prev.len()).then_some(inserted)
}
