//! Causal tombstone and delete-log compaction for [`TextSeq`], plus departed-peer gap closure
//! and O(budget) delete work estimation.

use std::collections::BTreeSet;
use std::ops::Bound;

use super::op::IdSpan;
use super::order::{IdKey, RunBody, RunIx, RunStore, key};
use super::{DeleteSteps, TextSeq, TextSide, id_add};
use crate::hlc::{OpId, PeerId, VersionVector};

/// Summary of space reclaimed by [`TextSeq::compact`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextCompactionStats {
    /// Tombstone runs removed from the Fugue tree.
    pub removed_runs: usize,
    /// Deleted characters purged from the Fugue tree.
    pub removed_chars: u64,
    /// Irreversible delete-log entries purged.
    pub removed_deletes: usize,
    /// Hidden deleted text bytes reclaimed.
    pub removed_hidden_bytes: usize,
}

/// Merges overlapping or adjacent `(peer, start, end)` inclusive ranges into disjoint sorted
/// intervals so binary search via `partition_point` is exact even for nested spans.
fn merge_intervals(mut raw: Vec<(u64, u64, u64)>) -> Vec<(u64, u64, u64)> {
    raw.sort_unstable();
    let mut merged: Vec<(u64, u64, u64)> = Vec::with_capacity(raw.len());
    for (peer, start, end) in raw {
        if let Some(last) = merged.last_mut()
            && last.0 == peer
            && start <= last.2.saturating_add(1)
        {
            last.2 = last.2.max(end);
        } else {
            merged.push((peer, start, end));
        }
    }
    merged
}

#[inline]
fn intervals_overlap(merged: &[(u64, u64, u64)], peer: u64, start: u64, end: u64) -> bool {
    let idx = merged.partition_point(|&(p, _, e)| (p, e) < (peer, start));
    merged
        .get(idx)
        .is_some_and(|&(p, s, _)| p == peer && s <= end)
}

impl RunStore {
    /// Returns `true` if any stored run contains at least one character in `span`.
    pub(super) fn has_any_in_span(&self, span: IdSpan) -> bool {
        let start = key(span.id);
        let end = key(span.last());
        if let Some((&(peer, seq), &ix)) = self.by_id.range(..=start).next_back()
            && peer == span.id.peer.0
            && seq + u64::from(self.run(ix).len) > span.id.seq
        {
            return true;
        }
        self.by_id.range(start..=end).next().is_some()
    }

    /// Returns the sub-spans of `span` that still exist in `self`, preserving exact coverage for
    /// replayable delete-log trimming after partial compaction.
    pub(super) fn surviving_subspans(&self, span: IdSpan) -> Vec<IdSpan> {
        let mut out: Vec<IdSpan> = Vec::new();
        let peer = span.id.peer;
        let span_start = span.id.seq;
        let span_end = span.last().seq;
        let mut push_overlap = |run_seq: u64, run_len: u32| {
            let run_end = run_seq + u64::from(run_len) - 1;
            let lo = span_start.max(run_seq);
            let hi = span_end.min(run_end);
            if lo <= hi {
                let len = (hi - lo + 1) as u32;
                if let Some(prev) = out.last_mut()
                    && prev.id.peer == peer
                    && prev.id.seq + u64::from(prev.len) == lo
                    && let Some(merged_len) = prev.len.checked_add(len)
                {
                    prev.len = merged_len;
                } else {
                    out.push(IdSpan::new(OpId::new(peer, lo), len));
                }
            }
        };
        let start_key = key(span.id);
        let end_key = key(span.last());
        if let Some((&(p, seq), &ix)) = self.by_id.range(..=start_key).next_back()
            && p == peer.0
        {
            push_overlap(seq, self.run(ix).len);
        }
        for (&(p, seq), &ix) in self
            .by_id
            .range((Bound::Excluded(start_key), Bound::Included(end_key)))
        {
            if p != peer.0 || seq > span_end {
                break;
            }
            push_overlap(seq, self.run(ix).len);
        }
        out
    }

    /// Counts how many stored runs overlap `span`, stopping once `cap` is exceeded.
    pub(super) fn count_runs_in_span(&self, span: IdSpan, cap: u64) -> u64 {
        let start = key(span.id);
        let end = key(span.last());
        let mut count = 0u64;
        if let Some((&(peer, seq), &ix)) = self.by_id.range(..=start).next_back()
            && peer == span.id.peer.0
            && seq + u64::from(self.run(ix).len) > span.id.seq
        {
            count += 1;
            if count > cap {
                return count;
            }
        }
        for (&(peer, seq), _) in self
            .by_id
            .range((Bound::Excluded(start), Bound::Included(end)))
        {
            if peer != span.id.peer.0 || seq > span.last().seq {
                break;
            }
            count += 1;
            if count > cap {
                return count;
            }
        }
        count
    }

    /// Checks whether dead tombstone run `ix` can be removed without changing Fugue tree order:
    /// - leaf (zero children), OR
    /// - right-chain (`run.side == Right`, all children on `(run.last_id(), Right)` with no
    ///   interleaving sibling on `(run.parent, Right)`), OR
    /// - left-chain (`run.side == Left`, all children on `(run.id, Left)` with no interleaving
    ///   sibling on `(run.parent, Left)`).
    pub(super) fn can_compact_tombstone(&self, ix: RunIx) -> bool {
        let run = *self.run(ix);
        let from = key(run.id);
        let to = key(run.last_id());
        let expected_parent = match run.side {
            TextSide::Right => to,
            TextSide::Left => from,
        };
        let mut min_child: Option<OpId> = None;
        let mut max_child: Option<OpId> = None;
        for &(parent, side, child_id) in self
            .kids
            .range((from, TextSide::Left, OpId::ZERO)..)
            .take_while(|(parent, _, _)| *parent <= to)
        {
            if parent != expected_parent || side != run.side {
                return false;
            }
            min_child = Some(min_child.map_or(child_id, |c| c.min(child_id)));
            max_child = Some(max_child.map_or(child_id, |c| c.max(child_id)));
        }
        let (Some(min_c), Some(max_c)) = (min_child, max_child) else {
            return true;
        };
        let lo = run.id.min(min_c);
        let hi = run.id.max(max_c);
        let parent_key = key(run.parent);
        !self
            .kids
            .range((parent_key, run.side, lo)..=(parent_key, run.side, hi))
            .any(|&(_, _, sib)| sib != run.id)
    }

    /// Removes dead tombstone run `ix` when [`Self::can_compact_tombstone`] holds, reparenting
    /// any single-side chain children directly onto `(run.parent, run.side)`.
    pub(super) fn try_compact_tombstone(&mut self, ix: RunIx) -> bool {
        if !self.can_compact_tombstone(ix) {
            return false;
        }
        let run = *self.run(ix);
        let from = key(run.id);
        let to = key(run.last_id());
        let children: Vec<(IdKey, TextSide, OpId)> = self
            .kids
            .range((from, TextSide::Left, OpId::ZERO)..)
            .take_while(|(parent, _, _)| *parent <= to)
            .copied()
            .collect();
        let parent_key = key(run.parent);
        for (old_parent, side, child_id) in children {
            let child_ix = self.by_id[&key(child_id)];
            self.kids.remove(&(old_parent, side, child_id));
            self.runs[child_ix as usize].parent = run.parent;
            self.runs[child_ix as usize].side = run.side;
            self.kids.insert((parent_key, run.side, child_id));
        }
        self.remove(ix);
        true
    }

    /// Checks whether every stored run overlapping `span` is compactable.
    pub(super) fn all_runs_in_span_compactable(&self, span: IdSpan) -> bool {
        let mut cursor = span.id.seq;
        let end = span.last().seq;
        while cursor <= end {
            let Some((ix, off)) = self.find(OpId::new(span.id.peer, cursor)) else {
                return false;
            };
            let run = self.run(ix);
            if run.visible()
                || run.state.covers == 0
                || run.state.body == RunBody::Refused
                || !self.can_compact_tombstone(ix)
            {
                return false;
            }
            let remaining_in_run = u64::from(run.len - off);
            cursor = cursor.saturating_add(remaining_in_run);
        }
        true
    }
}

impl TextSeq {
    /// Removes causally stable, irreversible tombstones and their delete-log entries once every
    /// known peer has observed `stable` and no peer can undo them any more.
    ///
    /// Preserves the Fugue tree order, every visible character, formatting mark, anchor edge,
    /// pending waiting operation, and full replayability of `full_delta_since`.
    pub fn compact(&mut self, stable: &VersionVector) -> TextCompactionStats {
        let mut stats = TextCompactionStats::default();
        if self.store.run_count() == 0 && self.deletes.is_empty() {
            return stats;
        }

        // Collect all OpIds pinned by marks, after-anchors, or waiting operations.
        let mut pinned_ids: BTreeSet<IdKey> = BTreeSet::new();
        for &k in self.after_anchors.keys() {
            pinned_ids.insert(k);
        }
        for entry in self.marks.values() {
            if entry.mark.start.id != OpId::ZERO {
                pinned_ids.insert(key(entry.mark.start.id));
            }
            if entry.mark.end.id != OpId::ZERO {
                pinned_ids.insert(key(entry.mark.end.id));
            }
        }
        for &wait_key in self.waiting.keys() {
            pinned_ids.insert(wait_key);
        }
        for ops in self.waiting.values() {
            for w in ops {
                for span in w.op.references() {
                    for off in 0..span.len {
                        pinned_ids.insert(key(id_add(span.id, off)));
                    }
                }
            }
        }

        // Phase 1: Pin every target span of any unstable or partially-undone delete first, plus
        // collect candidate stable `Once` vs `Forward`/`Backward` delete entries.
        let mut pinned_ranges: Vec<(u64, u64, u64)> = Vec::new();
        let mut stable_once_keys: Vec<IdKey> = Vec::new();
        let mut stable_multi_keys: Vec<IdKey> = Vec::new();
        for (&(peer, seq), entry) in &self.deletes {
            let last_seq = seq + u64::from(entry.ops()) - 1;
            let is_stable = stable.get(PeerId(peer)) >= last_seq && entry.off.is_empty();
            if !is_stable {
                for &span in &entry.spans {
                    pinned_ranges.push((span.id.peer.0, span.id.seq, span.last().seq));
                }
            } else if matches!(entry.steps, DeleteSteps::Forward | DeleteSteps::Backward) {
                stable_multi_keys.push((peer, seq));
            } else {
                stable_once_keys.push((peer, seq));
            }
        }

        // Phase 2: Fixed-point pin propagation across physical run boundaries and
        // `Forward`/`Backward` multi-op delete spans.
        for &(peer, seq) in &pinned_ids {
            pinned_ranges.push((peer, seq, seq));
        }
        let mut merged_pinned = merge_intervals(pinned_ranges);
        let propagate_pins = |store: &RunStore,
                              merged_pinned: &mut Vec<(u64, u64, u64)>,
                              stable_multi_keys: &mut Vec<IdKey>| {
            loop {
                let mut newly_pinned: Vec<(u64, u64, u64)> = Vec::new();
                for &(peer, lo, hi) in merged_pinned.iter() {
                    let start_key = (peer, lo);
                    let end_key = (peer, hi);
                    if let Some((&(p, seq), &ix)) = store.by_id.range(..=start_key).next_back()
                        && p == peer
                    {
                        let run_end = seq + u64::from(store.run(ix).len) - 1;
                        if run_end >= lo && (seq < lo || run_end > hi) {
                            newly_pinned.push((peer, seq, run_end));
                        }
                    }
                    for (&(p, seq), &ix) in
                        store.by_id.range((Bound::Excluded(start_key), Bound::Included(end_key)))
                    {
                        if p != peer || seq > hi { break; }
                        let run_end = seq + u64::from(store.run(ix).len) - 1;
                        if run_end > hi { newly_pinned.push((peer, seq, run_end)); }
                    }
                }
                if !newly_pinned.is_empty() {
                    merged_pinned.extend(newly_pinned);
                    *merged_pinned = merge_intervals(core::mem::take(merged_pinned));
                    continue;
                }
                let mut kept_multi: Vec<IdKey> = Vec::with_capacity(stable_multi_keys.len());
                for del_key in stable_multi_keys.drain(..) {
                    let entry = &self.deletes[&del_key];
                    let all_clear = entry.spans.iter().all(|&span| {
                        stable.get(span.id.peer) >= span.last().seq
                            && pinned_ids.range(key(span.id)..=key(span.last())).next().is_none()
                            && !intervals_overlap(merged_pinned, span.id.peer.0, span.id.seq, span.last().seq)
                            && store.all_runs_in_span_compactable(span)
                    });
                    if all_clear {
                        kept_multi.push(del_key);
                    } else {
                        for &span in &entry.spans {
                            newly_pinned.push((span.id.peer.0, span.id.seq, span.last().seq));
                        }
                    }
                }
                *stable_multi_keys = kept_multi;
                if newly_pinned.is_empty() { break; }
                merged_pinned.extend(newly_pinned);
                *merged_pinned = merge_intervals(core::mem::take(merged_pinned));
            }
        };
        propagate_pins(&self.store, &mut merged_pinned, &mut stable_multi_keys);

        let compact_runs = |store: &mut RunStore,
                            blocked: &[(u64, u64, u64)],
                            extra_blocked: &[(u64, u64, u64)]|
         -> Vec<IdSpan> {
            let mut removed = Vec::new();
            let mut removed_any = true;
            while removed_any {
                removed_any = false;
                let candidates: Vec<RunIx> = store
                    .iter()
                    .filter_map(|(ix, run)| {
                        if run.visible() || run.state.covers == 0
                            || run.state.body == RunBody::Refused
                            || stable.get(run.id.peer) < run.last_id().seq
                        {
                            return None;
                        }
                        let start = key(run.id);
                        let end = key(id_add(run.id, run.len - 1));
                        if pinned_ids.range(start..=end).next().is_some()
                            || intervals_overlap(blocked, run.id.peer.0, run.id.seq, end.1)
                            || intervals_overlap(extra_blocked, run.id.peer.0, run.id.seq, end.1)
                        {
                            return None;
                        }
                        Some(ix)
                    })
                    .collect();
                for ix in candidates.into_iter().rev() {
                    let run = *store.run(ix);
                    if store.find(run.id) != Some((ix, 0)) || store.run(ix).len != run.len {
                        continue;
                    }
                    if store.try_compact_tombstone(ix) {
                        removed.push(IdSpan::new(run.id, run.len));
                        removed_any = true;
                    }
                }
            }
            removed
        };

        // Step 1: Compact free runs outside every `Forward`/`Backward` span.
        let multi_ranges = merge_intervals(
            stable_multi_keys
                .iter()
                .flat_map(|k| self.deletes[k].spans.iter())
                .map(|s| (s.id.peer.0, s.id.seq, s.last().seq))
                .collect(),
        );
        let mut removed_spans = compact_runs(&mut self.store, &merged_pinned, &multi_ranges);

        // Step 2: Atomically verify & commit `Forward`/`Backward` multi-op delete groups against
        // the exact post-reparenting `RunStore` so no surviving multi-op delete references a purged run.
        while !stable_multi_keys.is_empty() {
            let mut trial = self.store.clone();
            let trial_removed = compact_runs(&mut trial, &merged_pinned, &[]);
            let mut failed_spans: Vec<(u64, u64, u64)> = Vec::new();
            let mut kept_multi: Vec<IdKey> = Vec::with_capacity(stable_multi_keys.len());
            for del_key in stable_multi_keys.drain(..) {
                let entry = &self.deletes[&del_key];
                if entry.spans.iter().all(|s| !trial.has_any_in_span(*s)) {
                    kept_multi.push(del_key);
                } else {
                    for &s in &entry.spans {
                        failed_spans.push((s.id.peer.0, s.id.seq, s.last().seq));
                    }
                }
            }
            stable_multi_keys = kept_multi;
            if failed_spans.is_empty() {
                self.store = trial;
                removed_spans.extend(trial_removed);
                break;
            }
            merged_pinned.extend(failed_spans);
            merged_pinned = merge_intervals(merged_pinned);
            propagate_pins(&self.store, &mut merged_pinned, &mut stable_multi_keys);
        }

        for &span in &removed_spans {
            let hidden_bytes: usize = self.hidden.parts(span).map(|(_, s)| s.len()).sum();
            self.hidden.remove(span);
            stats.removed_runs += 1;
            stats.removed_chars += u64::from(span.len);
            stats.removed_hidden_bytes += hidden_bytes;
            if self.typed_end.is_some_and(|id| span.contains(id)) {
                self.typed_end = None;
            }
        }

        // Reconcile stable `Once` delete-log entries (trim to surviving sub-spans or drop).
        for del_key in stable_once_keys {
            let Some(entry) = self.deletes.get_mut(&del_key) else { continue };
            if !entry.off.is_empty() { continue; }
            let mut surviving = Vec::new();
            for &span in &entry.spans {
                surviving.extend(self.store.surviving_subspans(span));
            }
            let no_pinned = entry.spans.iter().all(|span| {
                pinned_ids.range(key(span.id)..=key(span.last())).next().is_none()
            });
            if surviving.is_empty() && no_pinned {
                self.deletes.remove(&del_key);
                stats.removed_deletes += 1;
            } else if !surviving.is_empty() {
                entry.spans = surviving;
            }
        }

        // Reconcile stable `Forward`/`Backward` multi-op delete entries.
        for del_key in stable_multi_keys {
            let all_gone = self.deletes.get(&del_key).is_some_and(|entry| {
                entry.off.is_empty()
                    && entry.spans.iter().all(|span| {
                        !self.store.has_any_in_span(*span)
                            && pinned_ids.range(key(span.id)..=key(span.last())).next().is_none()
                    })
            });
            if all_gone {
                self.deletes.remove(&del_key);
                stats.removed_deletes += 1;
            }
        }

        if !removed_spans.is_empty() {
            self.fills.retain(|_, spans| {
                spans.retain(|s| self.store.has_any_in_span(*s));
                !spans.is_empty()
            });
        }
        stats
    }

    /// Drops waiting operations blocked on permanently lost operations `lost` of a departed peer,
    /// cascading transitively to operations waiting on any dropped waiting inserts.
    pub fn close_lost_peer_gaps(&mut self, lost: &[IdSpan]) -> usize {
        if self.waiting.is_empty() || lost.is_empty() { return 0; }
        let mut dead = crate::ranges::IdSet::default();
        for &span in lost {
            let live: crate::ranges::IdSet = self.store.surviving_subspans(span).into_iter().collect();
            for gap in live.outside(span) { dead.insert(gap); }
        }
        let mut dropped = 0usize;
        loop {
            let mut next = Vec::new();
            for queue in self.waiting.values_mut() {
                queue.retain(|w| {
                    let blocked = w.op.references().any(|r| dead.within(r).next().is_some());
                    if blocked {
                        self.waiting_ops = self.waiting_ops.saturating_sub(1);
                        self.waiting_bytes = self.waiting_bytes.saturating_sub(w.op.heap_bytes());
                        dropped += 1;
                        next.push(w.op.op_ids());
                    }
                    !blocked
                });
            }
            if next.is_empty() { break; }
            for span in next { dead.insert(span); }
        }
        self.waiting.retain(|_, q| !q.is_empty());
        dropped
    }

    /// Estimates how many stored runs overlap `spans`, stopping early once `cap` is exceeded.
    pub fn estimate_delete_runs(&self, spans: &[IdSpan], cap: u64) -> u64 {
        let mut total = 0u64;
        for &span in spans {
            let count = self.store.count_runs_in_span(span, cap.saturating_sub(total));
            total = total.saturating_add(count.max(1));
            if total > cap {
                return total;
            }
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hlc::PeerId;
    use crate::text::TextOp;

    fn assert_replay_exact(seq: &TextSeq, expected: &str) {
        seq.check_invariants();
        assert_eq!(seq.as_str(), expected);
        let mut replica = TextSeq::new();
        let mut changes = Vec::new();
        for op in seq.full_delta_since(&VersionVector::new()) {
            replica.apply(&op, &mut changes).expect("replay");
        }
        assert_eq!(replica.as_str(), expected);
        assert_eq!(replica.waiting_ops, 0, "no stalled waiting ops on replay");
        replica.check_invariants();
    }

    #[test]
    fn compact_removes_ten_thousand_tombstones_for_both_right_and_left_chains() {
        fn next_op(peer: PeerId, seq: &mut u64) -> OpId {
            let id = OpId::new(peer, *seq);
            *seq += 1;
            id
        }
        for build_left_chain in [false, true] {
            let (p1, p2, p3) = (PeerId::new(1), PeerId::new(2), PeerId::new(3));
            let (mut s1, mut s2, mut s3) = (1u64, 1u64, 1u64);
            let mut seq = TextSeq::new();
            let _ = seq.insert(0, "X", next_op(p1, &mut s1)).expect("anchor");
            // Alternate insertion peers (`p1`/`p2`) and delete via third peer (`p3`) so neither
            // runs nor deletes coalesce: genuinely builds >=10,000 runs AND >=10,000 deletes.
            for i in 1..=10_000usize {
                let id = if i % 2 == 0 { next_op(p1, &mut s1) } else { next_op(p2, &mut s2) };
                let pos = if build_left_chain { 0 } else { seq.len() };
                let _ = seq.insert(pos, "a", id).expect("insert");
            }
            for _ in 1..=10_000usize {
                let pos = if build_left_chain { 0 } else { 1 };
                let _ = seq.delete(pos..pos + 1, next_op(p3, &mut s3)).expect("delete");
            }
            assert!(seq.run_count() >= 10_000, "left={build_left_chain}");
            let mut stable = VersionVector::new();
            stable.set_max(p1, s1 - 1);
            stable.set_max(p2, s2 - 1);
            stable.set_max(p3, s3 - 1);
            let stats = seq.compact(&stable);
            assert!(stats.removed_runs >= 10_000 && stats.removed_chars >= 10_000 && stats.removed_deletes >= 10_000, "left={build_left_chain}: {stats:?}");
            assert_eq!(seq.run_count(), 1);
            let _ = seq.insert(1, "!", next_op(p1, &mut s1)).expect("after compact");
            assert_replay_exact(&seq, "X!");
        }
    }

    #[test]
    fn compact_partial_once_and_forward_backward_overlap_remain_replayable() {
        let (p1, p2, p3) = (PeerId::new(1), PeerId::new(2), PeerId::new(3));
        let mut seq = TextSeq::new();
        let mut changes = Vec::new();
        let ins = |id, parent, side, s: &str| TextOp::Insert {
            id, parent: Some(parent), side, body: crate::text::TextBody::Text(s.into()),
        };
        let del = |op, steps, span| TextOp::Delete { op, steps, spans: vec![span] };

        // 1. `Once` multi-target delete over fork anchor `a` + leaf `b`.
        let _ = seq.insert(0, "a", OpId::new(p1, 1)).expect("a");
        let _ = seq.insert(1, "b", OpId::new(p1, 2)).expect("b");
        seq.apply(&ins(OpId::new(p3, 1), OpId::new(p1, 1), TextSide::Right, "R"), &mut changes).expect("R");
        seq.apply(&ins(OpId::new(p2, 10), OpId::new(p1, 1), TextSide::Left, "L"), &mut changes).expect("L");
        seq.apply(&del(OpId::new(p1, 10), DeleteSteps::Once, IdSpan::new(OpId::new(p1, 1), 2)), &mut changes).expect("del");
        let mut stable = VersionVector::new();
        stable.set_max(p1, 10);
        stable.set_max(p2, 10);
        stable.set_max(p3, 1);
        assert_eq!(seq.compact(&stable).removed_chars, 1);
        assert_replay_exact(&seq, "LR");

        // 2. Merged-run counterexample (`abc`, covers 2,1,1 => `bc` merged) for Forward & Backward.
        for steps in [DeleteSteps::Forward, DeleteSteps::Backward] {
            let mut seq2 = TextSeq::new();
            let _ = seq2.insert(0, "abc", OpId::new(p1, 1)).expect("abc");
            seq2.apply(&del(OpId::new(p1, 5), steps, IdSpan::new(OpId::new(p1, 1), 2)), &mut changes).expect("d1");
            seq2.apply(&del(OpId::new(p1, 10), DeleteSteps::Once, IdSpan::new(OpId::new(p1, 1), 1)), &mut changes).expect("d2");
            seq2.apply(&del(OpId::new(p2, 1), DeleteSteps::Once, IdSpan::new(OpId::new(p1, 3), 1)), &mut changes).expect("d3");
            let mut stable2 = VersionVector::new();
            stable2.set_max(p1, 20);
            assert_eq!(seq2.compact(&stable2).removed_chars, 0);
            assert_replay_exact(&seq2, "");
        }

        // 3. Structural reparenting counterexample: `root -> a -> b -> z` and `root -> y`
        // with `a < b < y < z`, stable Forward/Backward delete `ab` + independent stable delete `b`.
        let (a, b, y, z) = (OpId::new(p1, 1), OpId::new(p1, 2), OpId::new(p2, 3), OpId::new(p3, 4));
        assert!(a < b && b < y && y < z);
        for steps in [DeleteSteps::Forward, DeleteSteps::Backward] {
            let mut seq3 = TextSeq::new();
            let _ = seq3.insert(0, "a", a).expect("a");
            let _ = seq3.insert(1, "b", b).expect("b");
            seq3.apply(&TextOp::Insert {
                id: y, parent: None, side: TextSide::Right,
                body: crate::text::TextBody::Text("y".into()),
            }, &mut changes).expect("y");
            seq3.apply(&ins(z, b, TextSide::Right, "z"), &mut changes).expect("z");
            seq3.apply(&del(OpId::new(p1, 10), steps, IdSpan::new(a, 2)), &mut changes).expect("dab");
            seq3.apply(&del(OpId::new(p1, 20), DeleteSteps::Once, IdSpan::new(b, 1)), &mut changes).expect("db");
            let mut stable3 = VersionVector::new();
            stable3.set_max(p1, 30);
            stable3.set_max(p2, 10);
            stable3.set_max(p3, 10);
            assert_eq!(seq3.compact(&stable3).removed_chars, 0, "reparenting must preserve {steps:?}");
            assert_replay_exact(&seq3, "zy");
        }

        // 4. Fully stable `Forward` and `Backward` multi-op deletes compact cleanly & replay.
        for steps in [DeleteSteps::Forward, DeleteSteps::Backward] {
            let mut seq4 = TextSeq::new();
            let _ = seq4.insert(0, "hello", OpId::new(p1, 1)).expect("hello");
            let _ = seq4.insert(5, "!", OpId::new(p1, 10)).expect("!");
            seq4.apply(&del(OpId::new(p1, 20), steps, IdSpan::new(OpId::new(p1, 1), 5)), &mut changes).expect("del");
            let mut stable4 = VersionVector::new();
            stable4.set_max(p1, 30);
            let stats4 = seq4.compact(&stable4);
            assert_eq!((stats4.removed_chars, stats4.removed_deletes), (5, 1));
            assert_replay_exact(&seq4, "!");
        }
    }
}
