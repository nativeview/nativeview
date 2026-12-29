//! Causal tombstone and delete-log compaction for [`TextSeq`], plus departed-peer gap closure
//! and O(budget) delete work estimation.

mod store;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::ops::Bound;

use super::op::IdSpan;
use super::order::{IdKey, RunBody, RunIx, RunStore, key};
use super::{DeleteSteps, TextSeq, id_add};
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

/// Merges overlapping or adjacent `(peer, start, end)` inclusive ranges in place into disjoint
/// sorted intervals so binary search via `partition_point` is exact even for nested spans.
fn merge_intervals_in_place(raw: &mut Vec<(u64, u64, u64)>) {
    raw.sort_unstable();
    let mut write = 0usize;
    for read in 0..raw.len() {
        let (peer, start, end) = raw[read];
        if write > 0
            && raw[write - 1].0 == peer
            && start <= raw[write - 1].2.saturating_add(1)
        {
            raw[write - 1].2 = raw[write - 1].2.max(end);
        } else {
            raw[write] = (peer, start, end);
            write += 1;
        }
    }
    raw.truncate(write);
}

#[inline]
fn intervals_overlap(merged: &[(u64, u64, u64)], peer: u64, start: u64, end: u64) -> bool {
    let idx = merged.partition_point(|&(p, _, e)| (p, e) < (peer, start));
    merged
        .get(idx)
        .is_some_and(|&(p, s, _)| p == peer && s <= end)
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
        let mut merged_pinned: Vec<(u64, u64, u64)> = Vec::new();
        let mut stable_once_keys: Vec<IdKey> = Vec::new();
        let mut stable_multi_keys: Vec<IdKey> = Vec::new();
        for (&(peer, seq), entry) in &self.deletes {
            let last_seq = seq + u64::from(entry.ops()) - 1;
            let is_stable = stable.get(PeerId(peer)) >= last_seq && entry.off.is_empty();
            if !is_stable {
                for &span in &entry.spans {
                    merged_pinned.push((span.id.peer.0, span.id.seq, span.last().seq));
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
            merged_pinned.push((peer, seq, seq));
        }
        merge_intervals_in_place(&mut merged_pinned);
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
                        if p != peer || seq > hi {
                            break;
                        }
                        let run_end = seq + u64::from(store.run(ix).len) - 1;
                        if run_end > hi {
                            newly_pinned.push((peer, seq, run_end));
                        }
                    }
                }
                if !newly_pinned.is_empty() {
                    merged_pinned.extend(newly_pinned);
                    merge_intervals_in_place(merged_pinned);
                    continue;
                }
                let mut kept_multi: Vec<IdKey> = Vec::with_capacity(stable_multi_keys.len());
                for del_key in stable_multi_keys.drain(..) {
                    let entry = &self.deletes[&del_key];
                    let all_clear = entry.spans.iter().all(|&span| {
                        stable.get(span.id.peer) >= span.last().seq
                            && pinned_ids
                                .range(key(span.id)..=key(span.last()))
                                .next()
                                .is_none()
                            && !intervals_overlap(
                                merged_pinned,
                                span.id.peer.0,
                                span.id.seq,
                                span.last().seq,
                            )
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
                if newly_pinned.is_empty() {
                    break;
                }
                merged_pinned.extend(newly_pinned);
                merge_intervals_in_place(merged_pinned);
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
                        if run.visible()
                            || run.state.covers == 0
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
        let mut multi_ranges: Vec<(u64, u64, u64)> = stable_multi_keys
            .iter()
            .flat_map(|k| self.deletes[k].spans.iter())
            .map(|s| (s.id.peer.0, s.id.seq, s.last().seq))
            .collect();
        merge_intervals_in_place(&mut multi_ranges);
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
            merge_intervals_in_place(&mut merged_pinned);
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
            let Some(entry) = self.deletes.get_mut(&del_key) else {
                continue;
            };
            if !entry.off.is_empty() {
                continue;
            }
            let mut surviving = Vec::new();
            for &span in &entry.spans {
                surviving.extend(self.store.surviving_subspans(span));
            }
            let no_pinned = entry.spans.iter().all(|span| {
                pinned_ids
                    .range(key(span.id)..=key(span.last()))
                    .next()
                    .is_none()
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
                            && pinned_ids
                                .range(key(span.id)..=key(span.last()))
                                .next()
                                .is_none()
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
        if self.waiting.is_empty() || lost.is_empty() {
            return 0;
        }
        let mut dead = crate::ranges::IdSet::default();
        for &span in lost {
            let live: crate::ranges::IdSet =
                self.store.surviving_subspans(span).into_iter().collect();
            for gap in live.outside(span) {
                dead.insert(gap);
            }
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
            if next.is_empty() {
                break;
            }
            for span in next {
                dead.insert(span);
            }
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
