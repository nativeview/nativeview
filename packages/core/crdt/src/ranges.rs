//! Coalesced set of `u64` ranges ([`SeqRanges`]) for sequence numbers of one peer.

use std::collections::BTreeMap;

use crate::hlc::{OpId, PeerId};
use crate::text::IdSpan;

/// Set of sequence numbers stored as disjoint, non-adjacent half-open ranges.
///
/// Costs one entry per *gap*, not per number: a million consecutive numbers are one range.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeqRanges {
    ranges: BTreeMap<u64, u64>,
}

impl SeqRanges {
    /// Creates an empty set.
    #[inline]
    pub const fn new() -> Self {
        Self {
            ranges: BTreeMap::new(),
        }
    }

    /// Number of disjoint ranges.
    #[inline]
    pub fn range_count(&self) -> usize {
        self.ranges.len()
    }

    /// Returns `true` when the set holds no number.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Returns `true` when `n` is in the set.
    pub fn contains(&self, n: u64) -> bool {
        self.range_at_or_after(n)
            .is_some_and(|(start, _)| start <= n)
    }

    /// First range that ends after `n`: the one holding `n`, else the next one.
    pub fn range_at_or_after(&self, n: u64) -> Option<(u64, u64)> {
        if let Some((&start, &end)) = self.ranges.range(..=n).next_back()
            && end > n
        {
            return Some((start, end));
        }
        self.ranges.range(n..).next().map(|(&s, &e)| (s, e))
    }

    /// The parts of `start..end` that are in the set, ascending.
    pub fn within(&self, start: u64, end: u64) -> impl Iterator<Item = (u64, u64)> + '_ {
        let mut at = start;
        core::iter::from_fn(move || {
            if at >= end {
                return None;
            }
            let (from, to) = self.range_at_or_after(at)?;
            let part = (from.max(at), to.min(end));
            at = to;
            (part.0 < part.1).then_some(part)
        })
    }

    /// Iterates over the ranges as `(start, end)` with exclusive `end`, ascending.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.ranges.iter().map(|(&s, &e)| (s, e))
    }

    /// Adds `start..end`, joining every range it overlaps or touches.
    pub fn insert(&mut self, mut start: u64, mut end: u64) {
        if start >= end {
            return;
        }
        if let Some((&s, &e)) = self.ranges.range(..start).next_back()
            && e >= start
        {
            start = s;
            end = end.max(e);
        }
        while let Some((&s, &e)) = self.ranges.range(start..).next() {
            if s > end {
                break;
            }
            end = end.max(e);
            self.ranges.remove(&s);
        }
        self.ranges.insert(start, end);
    }

    /// Removes `start..end`.
    pub fn remove(&mut self, start: u64, end: u64) {
        if start >= end {
            return;
        }
        if let Some((&s, &e)) = self.ranges.range(..start).next_back()
            && e > start
        {
            self.ranges.insert(s, start);
            if e > end {
                self.ranges.insert(end, e);
                return;
            }
        }
        while let Some((&s, &e)) = self.ranges.range(start..end).next() {
            self.ranges.remove(&s);
            if e > end {
                self.ranges.insert(end, e);
            }
        }
    }

    /// Moves a contiguous frontier forward: drops every number `<= frontier`, then absorbs the
    /// range that directly follows it. Returns the new frontier.
    pub fn advance(&mut self, frontier: u64) -> u64 {
        self.remove(0, frontier.saturating_add(1));
        let Some((&start, &end)) = self.ranges.iter().next() else {
            return frontier;
        };
        if frontier.checked_add(1) == Some(start) {
            self.ranges.remove(&start);
            end - 1
        } else {
            frontier
        }
    }
}

/// Moves the ids of one peer from some sequence number on, for operations that nobody else has seen
/// yet: a peer that lost its local state starts numbering anew and learns later which numbers it
/// used before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpIdShift {
    /// Whose ids.
    pub peer: PeerId,
    /// First sequence number that moves.
    pub from: u64,
    /// How far.
    pub by: u64,
}

impl OpIdShift {
    /// Moves one id.
    #[inline]
    pub fn id(&self, id: &mut OpId) {
        if id.peer == self.peer && id.seq >= self.from {
            id.seq += self.by;
        }
    }

    /// Moves spans. None may begin before [`Self::from`] and end behind it.
    pub fn spans(&self, spans: &mut [IdSpan]) {
        spans.iter_mut().for_each(|span| self.id(&mut span.id));
    }
}

/// Set of operation or character ids of any number of peers.
#[derive(Debug, Clone, Default)]
pub(crate) struct IdSet(BTreeMap<u64, SeqRanges>);

impl IdSet {
    pub(crate) fn insert(&mut self, span: IdSpan) {
        let end = span.id.seq + u64::from(span.len);
        self.0
            .entry(span.id.peer.0)
            .or_default()
            .insert(span.id.seq, end);
    }

    pub(crate) fn remove(&mut self, span: IdSpan) {
        if let Some(ranges) = self.0.get_mut(&span.id.peer.0) {
            ranges.remove(span.id.seq, span.id.seq + u64::from(span.len));
            if ranges.is_empty() {
                self.0.remove(&span.id.peer.0);
            }
        }
    }

    /// The parts of `span` in this set.
    pub(crate) fn within(&self, span: IdSpan) -> impl Iterator<Item = IdSpan> + '_ {
        let (start, end) = (span.id.seq, span.id.seq + u64::from(span.len));
        let ranges = self.0.get(&span.id.peer.0);
        ranges
            .into_iter()
            .flat_map(move |r| r.within(start, end))
            .map(move |(from, to)| IdSpan::new(OpId::new(span.id.peer, from), (to - from) as u32))
    }

    /// The parts of `span` that are not in this set.
    pub(crate) fn outside(&self, span: IdSpan) -> Vec<IdSpan> {
        let mut left = Self::default();
        left.insert(span);
        for part in self.within(span) {
            left.remove(part);
        }
        left.within(span).collect()
    }

    /// All ids.
    pub(crate) fn iter(&self) -> impl Iterator<Item = IdSpan> + '_ {
        self.0.iter().flat_map(|(&peer, ranges)| {
            ranges.iter().map(move |(from, to)| {
                IdSpan::new(OpId::new(PeerId(peer), from), (to - from) as u32)
            })
        })
    }
}

impl FromIterator<IdSpan> for IdSet {
    fn from_iter<T: IntoIterator<Item = IdSpan>>(spans: T) -> Self {
        let mut set = Self::default();
        for span in spans {
            set.insert(span);
        }
        set
    }
}

impl<'a> FromIterator<&'a IdSpan> for IdSet {
    fn from_iter<T: IntoIterator<Item = &'a IdSpan>>(spans: T) -> Self {
        spans.into_iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::SeqRanges;
    use std::collections::BTreeSet;

    #[test]
    fn matches_a_plain_set() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % bound
        };
        for _ in 0..200 {
            let mut set = SeqRanges::new();
            let mut model = BTreeSet::new();
            for _ in 0..40 {
                let start = next(60);
                let end = start + next(9);
                match next(4) {
                    0 => {
                        set.remove(start, end);
                        model.retain(|n| !(start..end).contains(n));
                    }
                    1 => {
                        let mut frontier = start;
                        while model.contains(&(frontier + 1)) {
                            frontier += 1;
                        }
                        assert_eq!(set.advance(start), frontier);
                        model.retain(|&n| n > frontier);
                    }
                    _ => {
                        set.insert(start, end);
                        model.extend(start..end);
                    }
                }
                let flat: BTreeSet<u64> = set.iter().flat_map(|(s, e)| s..e).collect();
                assert_eq!(flat, model);
                let ranges: Vec<_> = set.iter().collect();
                assert!(ranges.windows(2).all(|w| w[0].1 < w[1].0), "{ranges:?}");
                for n in 0..70 {
                    assert_eq!(set.contains(n), model.contains(&n));
                }
                let (lo, hi) = (next(60), next(70));
                let within: Vec<u64> = set.within(lo, hi).flat_map(|(s, e)| s..e).collect();
                let expected: Vec<u64> = model
                    .iter()
                    .copied()
                    .filter(|n| (lo..hi).contains(n))
                    .collect();
                assert_eq!(within, expected);
            }
        }
    }
}
