//! `RunStore` Fugue-tree compaction queries and single-side chain tombstone removal.

use std::ops::Bound;

use crate::hlc::OpId;
use crate::text::TextSide;
use crate::text::op::IdSpan;
use crate::text::order::{IdKey, RunBody, RunIx, RunStore, key};

impl RunStore {
    /// Returns `true` if any stored run contains at least one character in `span`.
    pub(crate) fn has_any_in_span(&self, span: IdSpan) -> bool {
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
    pub(crate) fn surviving_subspans(&self, span: IdSpan) -> Vec<IdSpan> {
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
    pub(crate) fn count_runs_in_span(&self, span: IdSpan, cap: u64) -> u64 {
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
    pub(crate) fn can_compact_tombstone(&self, ix: RunIx) -> bool {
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
    pub(crate) fn try_compact_tombstone(&mut self, ix: RunIx) -> bool {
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
    pub(crate) fn all_runs_in_span_compactable(&self, span: IdSpan) -> bool {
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
