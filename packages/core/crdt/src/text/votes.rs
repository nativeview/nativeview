//! Who took back an operation, and for which characters.

use std::collections::BTreeMap;
use std::ops::Bound;

use super::IdSpan;
use super::order::{IdKey, key};
use crate::hlc::{OpId, PeerId};
use crate::ranges::SeqRanges;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Vote {
    len: u32,
    /// Sequence number of the statement. Later ones of the same peer win.
    at: u64,
    taken: bool,
}

/// The latest statement of every peer about every part of one operation.
///
/// Statements of one peer replace each other in the order that peer made them, and statements of
/// different peers do not touch each other. The result is therefore the same in whatever order
/// they arrive, without comparing clocks and without chains of undone undos.
#[derive(Debug, Clone, Default)]
pub(super) struct Votes(BTreeMap<(u64, IdKey), Vote>);

impl Votes {
    /// Splits the vote of `by` that spans `at`, so that one begins there.
    fn cut(&mut self, by: u64, at: OpId) {
        let Some((&(b, (peer, seq)), vote)) = self.0.range_mut(..(by, key(at))).next_back() else {
            return;
        };
        if b != by || peer != at.peer.0 || seq + u64::from(vote.len) <= at.seq {
            return;
        }
        let keep = (at.seq - seq) as u32;
        let rest = Vote {
            len: vote.len - keep,
            ..*vote
        };
        vote.len = keep;
        self.0.insert((by, key(at)), rest);
    }

    /// Cuts the votes of `by` at the edges of `ids` and returns those inside.
    fn inside(&mut self, by: PeerId, ids: IdSpan) -> Vec<(u64, Vote)> {
        let end = OpId::new(ids.id.peer, ids.id.seq + u64::from(ids.len));
        self.cut(by.0, ids.id);
        self.cut(by.0, end);
        self.0
            .range((by.0, key(ids.id))..(by.0, key(end)))
            .map(|(&(_, (_, seq)), &vote)| (seq, vote))
            .collect()
    }

    /// Records the statement `at` of `by` about `ids`, unless a later one is known.
    pub(super) fn set(&mut self, by: PeerId, ids: IdSpan, at: u64, taken: bool) {
        let mut open = SeqRanges::new();
        open.insert(ids.id.seq, ids.id.seq + u64::from(ids.len));
        for (seq, vote) in self.inside(by, ids) {
            if vote.at < at {
                self.0.remove(&(by.0, (ids.id.peer.0, seq)));
            } else {
                open.remove(seq, seq + u64::from(vote.len));
            }
        }
        for (from, to) in open.iter() {
            let len = (to - from) as u32;
            self.0
                .insert((by.0, (ids.id.peer.0, from)), Vote { len, at, taken });
        }
    }

    /// Forgets what `by` said about `ids`.
    pub(super) fn clear(&mut self, by: PeerId, ids: IdSpan) {
        for (seq, _) in self.inside(by, ids) {
            self.0.remove(&(by.0, (ids.id.peer.0, seq)));
        }
    }

    /// Parts of `ids` that somebody has taken back.
    pub(super) fn taken(&self, ids: IdSpan) -> SeqRanges {
        let mut out = SeqRanges::new();
        let (start, end) = (ids.id.seq, ids.id.seq + u64::from(ids.len));
        let peer = ids.id.peer.0;
        let mut from = Bound::Unbounded;
        while let Some((&(by, _), _)) = self.0.range((from, Bound::Unbounded)).next() {
            let first = self
                .0
                .range((by, (peer, 0))..=(by, (peer, start)))
                .next_back()
                .map_or(start, |(&(_, (_, seq)), _)| seq);
            for (&(_, (_, seq)), vote) in self.0.range((by, (peer, first))..(by, (peer, end))) {
                if vote.taken {
                    out.insert(seq.max(start), (seq + u64::from(vote.len)).min(end));
                }
            }
            from = Bound::Excluded((by, (u64::MAX, u64::MAX)));
        }
        out
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Takes over the votes of a neighbouring part of the same delete.
    pub(super) fn append(&mut self, other: &Self) {
        self.0.extend(other.0.iter().map(|(&k, &v)| (k, v)));
    }

    /// The votes about `ids` alone.
    pub(super) fn part(&self, spans: &[IdSpan]) -> Self {
        if self.is_empty() {
            return Self::default();
        }
        let mut out = Self::default();
        for (&(by, (peer, seq)), vote) in &self.0 {
            for span in spans.iter().filter(|s| s.id.peer.0 == peer) {
                let lo = seq.max(span.id.seq);
                let hi = (seq + u64::from(vote.len)).min(span.id.seq + u64::from(span.len));
                if lo < hi {
                    let len = (hi - lo) as u32;
                    out.0.insert((by, (peer, lo)), Vote { len, ..*vote });
                }
            }
        }
        out
    }
}
