//! Incremental watermark state and log-delta dispatch for [`Structure`].

use nativeview_crdt::{OpId, PeerId};
use nativeview_sync::{StateKey, SyncDoc};

use crate::log::{self, Behind, Change, Effect, Entry, Id, Logged, Place, SegmentId};
use crate::parts::Parts;
use crate::{FastMap, FastSet, OneOrMore, fast_map_with_capacity};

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
    pub(crate) active_slot_of: FastMap<SegmentId, Id>,
    /// Reverse lookup `slot Id -> segment` for active and historical slots.
    pub(crate) slot_owner: FastMap<Id, SegmentId>,
    /// Slots created with `through: Some(...)` (moved blocks that can acquire split companions).
    pub(crate) slot_has_through: FastSet<Id>,
    /// Followers referencing each parent slot (`None` = document start), storing `place.behind`.
    pub(crate) slot_followers: FastMap<Option<Id>, OneOrMore<Option<Behind>>>,
    /// `(birth_entry_id, rga_pos)` for each text created by `Change::New`.
    pub(crate) text_info: FastMap<u64, (Id, usize)>,
    /// 1-based RGA order of latest explicit `Change::Kind` per segment.
    pub(crate) explicit_kinds: FastMap<SegmentId, usize>,
    /// 1-based RGA order of latest `Change::Attribute` per `(segment, name)`.
    pub(crate) attr_orders: FastMap<(SegmentId, u16), usize>,
    /// Texts currently split into `> 1` segments, storing segments in text order.
    pub(crate) split_texts: FastMap<u64, Vec<SegmentId>>,
    /// Texts whose visible segments appear in `>= 2` distinct blocks (splits or parted rewrites).
    pub(crate) multi_block_texts: FastSet<u64>,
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
        standing_slots: &FastMap<SegmentId, Id>,
    ) -> Self {
        let (rga_total_nodes, op_ids) = doc
            .read_rga(key)
            .map_or((0, Vec::new()), |rga| {
                (rga.total_nodes(), rga.visible_ids().to_vec())
            });
        let est = standing_slots.len();
        let mut slot_owner = fast_map_with_capacity(est);
        let mut slot_has_through = FastSet::default();
        let mut slot_followers: FastMap<Option<Id>, OneOrMore<Option<Behind>>> =
            fast_map_with_capacity(est);
        let mut text_info = fast_map_with_capacity(est);
        let mut explicit_kinds = FastMap::default();
        let mut attr_orders = FastMap::default();

        for effect in effects {
            let rga_pos = effect.order.0 as usize;
            let entry_id = effect.order.1;
            match effect.change {
                Change::New { place, .. } => {
                    let text = effect.text_raw;
                    let seg = SegmentId::start(text);
                    slot_owner.insert(entry_id, seg);
                    text_info.insert(text, (entry_id, rga_pos));
                    let behind = place.map(|p| p.behind);
                    slot_followers
                        .entry(place.map(|p| p.slot))
                        .and_modify(|list| list.push(behind))
                        .or_insert_with(|| OneOrMore::new(behind));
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
                    let behind = place.map(|p| p.behind);
                    slot_followers
                        .entry(place.map(|p| p.slot))
                        .and_modify(|list| list.push(behind))
                        .or_insert_with(|| OneOrMore::new(behind));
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

        let mut by_text: FastMap<u64, Vec<SegmentId>> = FastMap::default();
        for part in &parts.all {
            if part.id.cut == 0 && parts.has_separators(part.id.text) {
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
            slot_followers,
            text_info,
            explicit_kinds,
            attr_orders,
            split_texts: by_text,
            multi_block_texts: FastSet::default(),
            block_ranks: Vec::with_capacity(est),
            removed_ranks: Vec::new(),
            block_new_order: Vec::with_capacity(est),
            replaced_orders: Vec::new(),
            incremental_updates: 0,
            full_rebuilds: 1,
        }
    }

    #[inline]
    pub(crate) fn record_follower(&mut self, place: Option<Place>) {
        let behind = place.map(|p| p.behind);
        self.slot_followers
            .entry(place.map(|p| p.slot))
            .and_modify(|list| list.push(behind))
            .or_insert_with(|| OneOrMore::new(behind));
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
        let thresholds: Vec<usize> = inserted_1based
            .iter()
            .enumerate()
            .map(|(i, &ins)| ins.saturating_sub(i))
            .collect();
        let shift = |pos: &mut usize| {
            let k = thresholds.partition_point(|&t| t <= *pos);
            *pos += k;
        };
        for (_, v) in self.text_info.values_mut() {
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
        let Some(inc) = self.inc_ref() else {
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
            if !self.apply_text_updates(doc, &changed_keys, &FastSet::default()) {
                return false;
            }
            if let Some(inc) = self.inc_mut() {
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

        let (new_ops, last_old_pos): (Vec<(usize, OpId)>, usize) = if is_pure_tail {
            let ops = visible_ids[prev_len..]
                .iter()
                .enumerate()
                .map(|(i, &op)| (prev_len + i + 1, op))
                .collect();
            (ops, prev_len)
        } else {
            let Some(diff) = diff_inserted_ops(&inc.op_ids, visible_ids) else {
                return false;
            };
            diff
        };

        let mut decoded = Vec::with_capacity(new_ops.len());
        let mut deferred_texts: FastSet<u64> = FastSet::default();
        for &(rga_pos, op_id) in &new_ops {
            let Some(node) = rga.get(op_id) else {
                return false;
            };
            match Entry::from_value(&node.value) {
                None => decoded.push(DecodedDelta::Unknown),
                Some(entry) => {
                    if doc.is_proposed(op_id) || !doc.is_on(key, op_id) {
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
                        Change::Choose { .. } | Change::Beside { .. } => return false,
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
            if let Some(inc_mut) = self.inc_mut() {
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

        let mut handled_deferred: FastSet<u64> = FastSet::default();
        for item in decoded {
            match item {
                DecodedDelta::Unknown => self.unknown_entries += 1,
                DecodedDelta::Known { rga_pos, id, entry } => {
                    let is_tail = rga_pos > last_old_pos;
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

        if let Some(inc) = self.inc_mut() {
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
}

fn diff_inserted_ops(prev: &[OpId], cur: &[OpId]) -> Option<(Vec<(usize, OpId)>, usize)> {
    let expected = cur.len().checked_sub(prev.len())?;
    let mut inserted = Vec::with_capacity(expected);
    let (mut i, mut j, mut last_old_pos) = (0usize, 0usize, 0usize);
    while j < cur.len() {
        if i < prev.len() && prev[i] == cur[j] {
            i += 1;
            last_old_pos = j + 1;
        } else {
            inserted.push((j + 1, cur[j]));
        }
        j += 1;
    }
    (i == prev.len()).then_some((inserted, last_old_pos))
}
