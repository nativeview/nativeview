//! Taking back a local operation that the room refused.
//!
//! Undo is a new operation that everyone sees; a retraction removes an operation that nobody else
//! has. It touches only that operation, so text that arrived or was typed in the meantime stays,
//! and it costs no copy of the text up front.

use super::order::{RunBody, RunState, key};
use super::{IdSpan, TextChange, TextOp, TextSeq};
use crate::hlc::{OpId, PeerId};
use crate::says::Effects;

impl TextSeq {
    /// Removes the effect of `op`, an operation of this replica that was refused.
    ///
    /// Refused characters disappear completely unless a later operation refers to them: then their
    /// ids stay as an invisible placeholder, which is also what the room keeps
    /// ([`super::TextBody::Refused`]).
    pub fn retract(
        &mut self,
        op: &TextOp,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) {
        self.returned.clear();
        self.forget_waiting(op.op_ids(), effects, changes);
        match op {
            TextOp::Insert { .. } => {
                self.for_each_known(op.op_ids(), |seq, known| {
                    seq.update_state(known, changes, |s| RunState {
                        body: RunBody::Refused,
                        ..s
                    });
                    seq.retracted
                        .entry(known.id.peer.0)
                        .or_default()
                        .insert(known.id.seq, known.id.seq + u64::from(known.len));
                });
            }
            TextOp::Delete { .. } => self.retract_delete(op.op_ids(), changes),
            TextOp::Mark { op, .. } => {
                if let Some(entry) = self.marks.remove(&key(*op))
                    && entry.active
                {
                    let (start, end) = (entry.mark.start, entry.mark.end);
                    self.count_edges(start, end, false);
                    self.push_format(&start, &end, changes);
                }
            }
            TextOp::Fill { op, .. } => self.retract_fill(*op, changes),
        }
        self.drop_unused_placeholders();
    }

    fn for_each_known(&mut self, span: IdSpan, mut f: impl FnMut(&mut Self, IdSpan)) {
        let mut known = Vec::new();
        self.for_each_piece(span, |piece| known.push(piece.span));
        for span in known {
            f(self, span);
        }
    }

    /// Removes refused characters nothing refers to any more.
    fn drop_unused_placeholders(&mut self) {
        loop {
            let mut dropped = false;
            let spans: Vec<IdSpan> = self
                .retracted
                .iter()
                .flat_map(|(&peer, ranges)| {
                    ranges
                        .iter()
                        .map(move |(a, b)| IdSpan::new(OpId::new(PeerId(peer), a), (b - a) as u32))
                })
                .collect();
            for span in spans {
                self.for_each_known(span, |seq, piece| {
                    let keep = seq.last_reference_in(piece);
                    let from = keep.map_or(piece.id.seq, |seq| seq + 1);
                    let end = piece.id.seq + u64::from(piece.len);
                    if from >= end {
                        return;
                    }
                    let first = OpId::new(piece.id.peer, from);
                    let Some((mut ix, at)) = seq.store.find(first) else {
                        return;
                    };
                    if at > 0 {
                        ix = seq.split_run(ix, at);
                    }
                    let run = *seq.store.run(ix);
                    if run.id.seq + u64::from(run.len) != end {
                        // The run goes on with characters of another operation: they refer to this
                        // part, so it stays.
                        seq.store.merge_around(ix);
                        return;
                    }
                    seq.store.remove(ix);
                    if let Some(ranges) = seq.retracted.get_mut(&piece.id.peer.0) {
                        ranges.remove(from, end);
                    }
                    dropped = true;
                });
            }
            self.retracted.retain(|_, ranges| !ranges.is_empty());
            if !dropped {
                return;
            }
        }
    }

    /// Last character of `span` some other run, mark, or delete refers to.
    fn last_reference_in(&self, span: IdSpan) -> Option<u64> {
        let end = span.id.seq + u64::from(span.len) - 1;
        let anchors = self
            .marks
            .values()
            .flat_map(|m| [m.mark.start, m.mark.end])
            .filter(|a| span.contains(a.id))
            .map(|a| a.id.seq)
            .max();
        let deletes = self
            .deletes
            .values()
            .flat_map(|e| &e.spans)
            .filter(|s| s.id.peer == span.id.peer && s.id.seq <= end)
            .map(|s| (s.id.seq + u64::from(s.len) - 1).min(end))
            .filter(|&seq| seq >= span.id.seq)
            .max();
        self.store
            .last_parent_in(span.id, span.len)
            .max(anchors)
            .max(deletes)
    }

    /// Reports whether refused characters are kept because something refers to them.
    #[doc(hidden)]
    #[inline]
    pub fn has_placeholders(&self) -> bool {
        !self.retracted.is_empty()
    }
}
