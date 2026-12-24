//! Statements that arrive before what they are about, and statements a later one replaces.

use crate::hlc::{OpId, PeerId};
use crate::ranges::IdSet;
use crate::text::order::{IdKey, key};
use crate::text::{IdSpan, MAX_EARLY_STATEMENTS, TextChange, TextError, TextReference, TextSeq};

impl TextSeq {
    /// The operations in `targets` that have not arrived. An error when `peer` has too many such
    /// statements open.
    pub(in crate::text) fn missing_targets(
        &self,
        peer: PeerId,
        targets: &[IdSpan],
    ) -> Result<Vec<IdSpan>, TextError> {
        let mut missing = Vec::new();
        for target in targets {
            let known = self.known_parts(TextReference::Ops(*target));
            missing.extend(known.iter().collect::<IdSet>().outside(*target));
        }
        let open = || self.early.keys().filter(|(_, (by, _))| *by == peer.0);
        if !missing.is_empty() && open().count() >= MAX_EARLY_STATEMENTS {
            return Err(TextError::TooManyWaiting);
        }
        Ok(missing)
    }

    /// Counts what was said about the operations `ops` before they arrived.
    pub(in crate::text) fn apply_early_statements(
        &mut self,
        ops: IdSpan,
        changes: &mut Vec<TextChange>,
    ) {
        let about = (ops.id.peer.0, (0, 0))..=(ops.id.peer.0, (u64::MAX, u64::MAX));
        let mut met: Vec<(IdKey, Vec<IdSpan>)> = Vec::new();
        for (&(_, statement), missing) in self.early.range_mut(about) {
            let arrived = cut(missing, ops);
            if !arrived.is_empty() {
                met.push((statement, arrived));
            }
        }
        if met.is_empty() {
            return;
        }
        self.early.retain(|_, missing| !missing.is_empty());
        for ((peer, seq), arrived) in met {
            let Some(entry) = self.taken_back.get(&(peer, seq)) else {
                continue;
            };
            let (taken, chars) = (entry.taken, entry.chars.clone());
            let says = Some((seq, taken));
            self.change_votes(PeerId(peer), says, &arrived, &chars, changes);
        }
    }

    /// The refused operations `ops` are gone. Statements about them wait again, in case the same
    /// operations arrive once more.
    pub(in crate::text) fn expect_again(&mut self, ops: IdSpan) {
        let gone: IdSet = [ops].iter().collect();
        for (&statement, entry) in &self.taken_back {
            let missing: Vec<IdSpan> = entry.targets.iter().flat_map(|t| gone.within(*t)).collect();
            if !missing.is_empty() {
                let about = (ops.id.peer.0, statement);
                self.early.entry(about).or_default().extend(missing);
            }
        }
    }

    /// Drops statements that a later one replaces: of all that the author of `op` said about the
    /// same operations and characters as `op` says, up to the number `through`, only the last one
    /// counts. Undoing and redoing one edit again and again then leaves one statement.
    ///
    /// Statements the room may still refuse have to stay, because the one before counts again
    /// then: for the own replica of a client, `through` is what the room has judged.
    #[doc(hidden)]
    pub fn settle(&mut self, op: OpId, through: u64) {
        let Some(entry) = self.taken_back.get(&key(op)) else {
            return;
        };
        let judged = self.taken_back.range((op.peer.0, 0)..=(op.peer.0, through));
        let same = judged.filter(|(_, e)| e.targets == entry.targets && e.chars == entry.chars);
        let mut replaced: Vec<IdKey> = same.map(|(&at, _)| at).collect();
        replaced.pop();
        for at in replaced {
            self.taken_back.remove(&at);
            self.early.retain(|(_, statement), _| *statement != at);
        }
    }
}

/// Takes the parts of `ops` out of `spans` and returns them.
fn cut(spans: &mut Vec<IdSpan>, ops: IdSpan) -> Vec<IdSpan> {
    let end = |s: IdSpan| s.id.seq + u64::from(s.len);
    let part = |from: u64, to: u64| {
        let id = OpId::new(ops.id.peer, from);
        (from < to).then(|| IdSpan::new(id, (to - from) as u32))
    };
    let mut out = Vec::new();
    for ix in 0..spans.len() {
        let span = spans[ix];
        let (from, to) = (span.id.seq.max(ops.id.seq), end(span).min(end(ops)));
        let Some(inside) = part(from, to).filter(|_| span.id.peer == ops.id.peer) else {
            continue;
        };
        out.push(inside);
        spans[ix].len = (from - span.id.seq) as u32;
        spans.extend(part(to, end(span)));
    }
    spans.retain(|span| span.len > 0);
    out
}
