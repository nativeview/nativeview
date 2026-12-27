//! Causal frontier of a [`SyncDoc`]: a contiguous prefix per peer (`version_vector`) plus the
//! bounded ranges that arrived ahead of it (`out_of_order_seqs`).

use std::collections::BTreeMap;

use nativeview_hash::Xxh64Hasher;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{OpId, PeerId, SeqRanges, VersionVector};

use super::{MAX_TRACKED_OUT_OF_ORDER_PEERS, SyncDoc};
use crate::error::SyncError;

#[inline]
fn end(ids: IdSpan) -> u64 {
    ids.id.seq.saturating_add(u64::from(ids.len))
}

impl SyncDoc {
    fn gap_error(&self, peer: PeerId) -> SyncError {
        SyncError::OutOfOrderGapLimitExceeded {
            peer,
            max_gaps: self.max_out_of_order_gaps_per_peer,
        }
    }

    /// Checks whether observing `ids` fits within `max_out_of_order_gaps_per_peer`.
    pub(crate) fn can_observe_ops(&self, ids: IdSpan) -> Result<(), SyncError> {
        let peer = ids.id.peer;
        if ids.id.seq <= self.version_vector.get(peer).saturating_add(1) {
            return Ok(());
        }
        let fits = match self.out_of_order_seqs.get(&peer) {
            Some(pending) => {
                pending.range_count() < self.max_out_of_order_gaps_per_peer || {
                    let mut pending = pending.clone();
                    pending.insert(ids.id.seq, end(ids));
                    pending.range_count() <= self.max_out_of_order_gaps_per_peer
                }
            }
            None => self.out_of_order_seqs.len() < MAX_TRACKED_OUT_OF_ORDER_PEERS,
        };
        fits.then_some(()).ok_or_else(|| self.gap_error(peer))
    }

    /// Observes `ids` while keeping `version_vector` a strict contiguous causal prefix
    /// (`1..=vv[peer]`), so dropped or reordered operations never hide behind later ones.
    /// Zero heap allocations on the normal in-order path.
    pub(crate) fn observe_ops(&mut self, ids: IdSpan) {
        let peer = ids.id.peer;
        if ids.id.seq == 0 || end(ids) - 1 <= self.version_vector.get(peer) {
            return;
        }
        if ids.id.seq <= self.version_vector.get(peer).saturating_add(1) {
            self.advance_causal_peer(peer, end(ids) - 1);
        } else if self.can_observe_ops(ids).is_ok() {
            self.out_of_order_seqs
                .entry(peer)
                .or_default()
                .insert(ids.id.seq, end(ids));
        }
    }

    /// Advances `peer`'s causal frontier to at least `seq`, absorbing ranges it now reaches.
    pub(crate) fn advance_causal_peer(&mut self, peer: PeerId, seq: u64) {
        if seq <= self.version_vector.get(peer) {
            return;
        }
        let mut frontier = seq;
        if let Some(pending) = self.out_of_order_seqs.get_mut(&peer) {
            frontier = pending.advance(seq);
            if pending.is_empty() {
                self.out_of_order_seqs.remove(&peer);
            }
        }
        self.version_vector.set_max(peer, frontier);
    }

    /// Advances the causal frontier across every peer in `remote_vv` (used after applying a
    /// complete `SYNC_FLAG_FULL_SNAPSHOT` causal catch-up delta).
    pub(crate) fn merge_causal_frontier(&mut self, remote_vv: &VersionVector) {
        for (peer, seq) in remote_vv.iter() {
            self.advance_causal_peer(peer, seq);
        }
    }

    /// Highest sequence number known from `peer`, behind any gaps.
    pub(crate) fn last_known_seq(&self, peer: PeerId) -> u64 {
        let ahead = self.out_of_order_seqs.get(&peer);
        let last = ahead.and_then(|pending| pending.iter().last());
        last.map_or(self.version_vector.get(peer), |(_, end)| end - 1)
    }

    /// Returns `true` if `peer` currently has any tracked out-of-order ranges ahead of a gap.
    #[inline]
    pub(crate) fn has_ahead_gaps(&self, peer: PeerId) -> bool {
        self.out_of_order_seqs.contains_key(&peer)
    }

    /// Tracked out-of-order ranges `(start, end)` (exclusive `end`) ahead of a gap for `peer`.
    pub(crate) fn ahead_of_gaps_for(&self, peer: PeerId) -> Vec<(u64, u64)> {
        self.out_of_order_seqs
            .get(&peer)
            .map(|r| r.iter().collect())
            .unwrap_or_default()
    }

    /// Deterministic `XXH64` digest of `out_of_order_seqs` (`0` when empty; zero allocations).
    pub(crate) fn ahead_gaps_digest(&self) -> u64 {
        if self.out_of_order_seqs.is_empty() {
            return 0;
        }
        let mut h = Xxh64Hasher::new(0x4148_4541_4447_0001);
        h.update_u64(self.out_of_order_seqs.len() as u64);
        for (&peer, ranges) in &self.out_of_order_seqs {
            h.update_u64(peer.as_u64());
            for (start, end) in ranges.iter() {
                h.update_u64(start);
                h.update_u64(end);
            }
        }
        std::hash::Hasher::finish(&h)
    }

    /// Operations known behind a gap, as `(peer, start, end)` with exclusive `end`.
    pub(crate) fn ahead_of_gaps(&self) -> Vec<(PeerId, u64, u64)> {
        let peers = self.out_of_order_seqs.iter();
        let mut out: Vec<_> = peers
            .flat_map(|(&peer, ranges)| ranges.iter().map(move |(s, e)| (peer, s, e)))
            .collect();
        out.sort_unstable();
        out
    }

    /// Counts every local operation as seen.
    pub(crate) fn close_own_gaps(&mut self) {
        self.advance_causal_peer(self.local_peer, self.next_seq - 1);
    }

    /// Parts of `ids` that have not been observed, in order.
    pub(crate) fn unobserved(&self, ids: IdSpan) -> Vec<IdSpan> {
        let peer = ids.id.peer;
        let mut at = ids.id.seq.max(self.version_vector.get(peer) + 1);
        let end = end(ids);
        let mut out = Vec::new();
        while at < end {
            let known = self
                .out_of_order_seqs
                .get(&peer)
                .and_then(|pending| pending.range_at_or_after(at))
                .unwrap_or((end, end));
            let stop = known.0.clamp(at, end);
            if at < stop {
                out.push(IdSpan::new(OpId::new(peer, at), (stop - at) as u32));
            }
            at = known.1.max(stop);
        }
        out
    }

    /// Atomically verifies across all peers in `ops` that committing `causal_cover` (if present,
    /// e.g. `SYNC_FLAG_FULL_SNAPSHOT`) plus every op leaves each peer within
    /// `max_out_of_order_gaps_per_peer` and the number of tracked peers within
    /// `MAX_TRACKED_OUT_OF_ORDER_PEERS`. Zero heap allocations on in-order or fully covered deltas.
    pub(crate) fn validate_gap_budget(
        &self,
        ops: &[IdSpan],
        causal_cover: Option<&VersionVector>,
    ) -> Result<(), SyncError> {
        let base = |peer| {
            let cover = causal_cover.map_or(0, |vv| vv.get(peer));
            self.version_vector.get(peer).max(cover)
        };
        // Fast path: one peer in order, everything else covered.
        let mut front: Option<(PeerId, u64)> = None;
        let in_order = ops.iter().all(|&ids| {
            let peer = ids.id.peer;
            let last = end(ids) - 1;
            match &mut front {
                Some((p, frontier)) if *p == peer => {
                    let fits = ids.id.seq <= frontier.saturating_add(1);
                    *frontier = (*frontier).max(last);
                    fits
                }
                Some(_) => last <= base(peer),
                None => {
                    front = Some((peer, base(peer).max(last)));
                    ids.id.seq <= base(peer).saturating_add(1)
                }
            }
        });
        if in_order {
            return Ok(());
        }

        let mut incoming: BTreeMap<PeerId, SeqRanges> = BTreeMap::new();
        for &ids in ops.iter().filter(|ids| ids.id.seq > 0) {
            incoming
                .entry(ids.id.peer)
                .or_default()
                .insert(ids.id.seq, end(ids));
        }
        let mut tracked = self.out_of_order_seqs.len();
        for (&peer, pending) in &self.out_of_order_seqs {
            if !incoming.contains_key(&peer) && base(peer) > self.version_vector.get(peer) {
                let mut pending = pending.clone();
                pending.advance(base(peer));
                tracked -= usize::from(pending.is_empty());
            }
        }
        let mut newly_tracked = None;
        for (peer, mut ranges) in incoming {
            let existing = self.out_of_order_seqs.get(&peer);
            for (start, end) in existing.into_iter().flat_map(SeqRanges::iter) {
                ranges.insert(start, end);
            }
            ranges.advance(base(peer));
            if ranges.range_count() > self.max_out_of_order_gaps_per_peer {
                return Err(self.gap_error(peer));
            }
            match (existing.is_some(), ranges.is_empty()) {
                (true, true) => tracked -= 1,
                (false, false) => {
                    tracked += 1;
                    newly_tracked.get_or_insert(peer);
                }
                _ => {}
            }
        }
        if tracked > MAX_TRACKED_OUT_OF_ORDER_PEERS {
            return Err(self.gap_error(newly_tracked.unwrap_or(self.local_peer)));
        }
        Ok(())
    }

    /// Commits `causal_cover` (if present) and every op in `ops` in one pass, so a batch in reverse
    /// order never hits an intermediate gap limit. Zero heap allocations on the in-order path.
    pub(crate) fn observe_ops_batch(
        &mut self,
        ops: &[IdSpan],
        causal_cover: Option<&VersionVector>,
    ) {
        if let Some(cover) = causal_cover {
            self.merge_causal_frontier(cover);
        }
        let in_order = ops
            .iter()
            .take_while(|ids| {
                let next = self.version_vector.get(ids.id.peer).saturating_add(1);
                let in_order = ids.id.seq <= next;
                if in_order {
                    self.observe_ops(**ids);
                }
                in_order
            })
            .count();
        let mut grouped: BTreeMap<PeerId, SeqRanges> = BTreeMap::new();
        for &ids in &ops[in_order..] {
            grouped
                .entry(ids.id.peer)
                .or_default()
                .insert(ids.id.seq, end(ids));
        }
        // First close gaps, which frees tracked peers, then store what is still ahead without
        // ever discarding previously tracked ranges on per-peer or tracked-peer cap overflow.
        let mut existing_ahead: Vec<(PeerId, SeqRanges)> = Vec::new();
        let mut new_ahead: Vec<(PeerId, SeqRanges)> = Vec::new();
        for (peer, mut ranges) in grouped {
            let prev = self.out_of_order_seqs.remove(&peer);
            let had_prev = prev.is_some();
            if let Some(ref old) = prev {
                for (start, end) in old.iter() {
                    ranges.insert(start, end);
                }
            }
            let frontier = ranges.advance(self.version_vector.get(peer));
            self.version_vector.set_max(peer, frontier);
            let keep = if ranges.is_empty() {
                None
            } else if ranges.range_count() <= self.max_out_of_order_gaps_per_peer {
                Some(ranges)
            } else if let Some(mut old) = prev {
                let _ = old.advance(frontier);
                (!old.is_empty()).then_some(old)
            } else {
                None
            };
            if let Some(kept) = keep {
                if had_prev {
                    existing_ahead.push((peer, kept));
                } else {
                    new_ahead.push((peer, kept));
                }
            }
        }
        for (peer, ranges) in existing_ahead.into_iter().chain(new_ahead) {
            if self.out_of_order_seqs.len() < MAX_TRACKED_OUT_OF_ORDER_PEERS {
                self.out_of_order_seqs.insert(peer, ranges);
            }
        }
    }
}
