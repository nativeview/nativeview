//! Taking back a local operation that the room refused.
//!
//! Undo is a new operation that everyone sees; a retraction removes an operation that nobody else
//! has. It touches only that operation, so text that arrived or was typed in the meantime stays,
//! and it costs no copy of the text up front.

use super::history::RestoredText;
use super::op::push_splice;
use super::order::{RunState, key};
use super::{AnchorSide, IdSpan, TextChange, TextOp, TextSeq, TextUndo, id_add};
use crate::hlc::{OpId, PeerId};
use crate::ranges::SeqRanges;

impl TextSeq {
    /// Removes the effect of `op`, an operation of this replica that was refused.
    ///
    /// `undo` is the entry the edit returned; a refused delete takes its text from there. Refused
    /// characters disappear completely unless a later operation refers to them: then their ids stay
    /// as an invisible placeholder, which is also what the room keeps
    /// ([`super::TextBody::Refused`]).
    pub fn retract(&mut self, op: &TextOp, undo: Option<&TextUndo>, changes: &mut Vec<TextChange>) {
        match op {
            TextOp::Insert { .. } => {
                let span = op.op_ids();
                self.for_each_known(span, |seq, known| {
                    seq.set_state(known, RunState::Refused, changes);
                    seq.retracted
                        .entry(known.id.peer.0)
                        .or_default()
                        .insert(known.id.seq, known.id.seq + u64::from(known.len));
                });
            }
            TextOp::Delete { spans, .. } => {
                self.unlog_delete(op.op_ids());
                let texts = match undo {
                    Some(TextUndo::Restore(texts)) => texts.as_slice(),
                    _ => &[],
                };
                for span in spans {
                    self.show_again(*span, texts, changes);
                }
            }
            TextOp::Mark { op, .. } => {
                let Some(mark) = self.marks.remove(&key(*op)) else {
                    return;
                };
                for anchor in [mark.start, mark.end] {
                    if anchor.side == AnchorSide::After
                        && !anchor.is_edge()
                        && let Some(count) = self.after_anchors.get_mut(&key(anchor.id))
                    {
                        *count -= 1;
                        if *count == 0 {
                            self.after_anchors.remove(&key(anchor.id));
                        }
                    }
                }
                if let Some(range) = self.resolve_range(&mark.start, &mark.end)
                    && !range.is_empty()
                {
                    changes.push(TextChange::Format {
                        start: range.start,
                        end: range.end,
                    });
                }
            }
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

    /// Takes the operations `ops` out of the delete log.
    fn unlog_delete(&mut self, ops: IdSpan) {
        let peer = ops.id.peer;
        let end = ops.id.seq + u64::from(ops.len);
        while let Some((&(p, seq), entry)) = self.deletes.range(..(peer.0, end)).next_back()
            && p == peer.0
            && seq + u64::from(entry.ops()) > ops.id.seq
        {
            let Some(entry) = self.deletes.remove(&(p, seq)) else {
                return;
            };
            let entry_end = seq + u64::from(entry.ops());
            if seq < ops.id.seq {
                let keep = (ops.id.seq - seq) as u32;
                self.deletes.insert((p, seq), entry.slice(0, keep));
            }
            if entry_end > end {
                let skip = (end - seq) as u32;
                self.deletes.insert((p, end), entry.slice(skip, u32::MAX));
            }
        }
    }

    /// Makes the characters of `span` visible that no other delete covers.
    fn show_again(&mut self, span: IdSpan, texts: &[RestoredText], changes: &mut Vec<TextChange>) {
        let end = span.id.seq + u64::from(span.len);
        let mut free = SeqRanges::new();
        free.insert(span.id.seq, end);
        for other in self.deletes.values().flat_map(|e| &e.spans) {
            if other.id.peer == span.id.peer {
                free.remove(other.id.seq, other.id.seq + u64::from(other.len));
            }
        }
        for (from, to) in free.iter() {
            let part = IdSpan::new(OpId::new(span.id.peer, from), (to - from) as u32);
            if let Some(ranges) = self.doomed.get_mut(&span.id.peer.0) {
                ranges.remove(from, to);
            }
            for saved in texts {
                let start = saved.span.id.seq;
                let lo = start.max(from);
                let hi = (start + u64::from(saved.span.len)).min(to);
                if saved.span.id.peer != part.id.peer || lo >= hi {
                    continue;
                }
                let text: Vec<char> = saved
                    .text
                    .chars()
                    .skip((lo - start) as usize)
                    .take((hi - lo) as usize)
                    .collect();
                let known = IdSpan::new(OpId::new(part.id.peer, lo), text.len() as u32);
                self.for_each_known(known, |seq, piece| {
                    let at = (piece.id.seq - lo) as usize;
                    let text: String = text[at..at + piece.len as usize].iter().collect();
                    seq.show_piece(piece, &text, changes);
                });
            }
        }
    }

    /// Shows one deleted piece of a run.
    fn show_piece(&mut self, piece: IdSpan, text: &str, changes: &mut Vec<TextChange>) {
        let Some((ix, at)) = self.store.find(piece.id) else {
            return;
        };
        if self.store.run(ix).state != RunState::Deleted {
            return;
        }
        let ix = if at > 0 { self.split_run(ix, at) } else { ix };
        if piece.len < self.store.run(ix).len {
            self.split_run(ix, piece.len);
        }
        let start = self.store.start_byte(ix);
        self.text.insert_str(start, text);
        self.store.show(ix, text.len() as u32);
        self.store.merge_around(ix);
        push_splice(changes, start, 0, text.len());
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
            .flat_map(|m| [m.start, m.end])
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
    #[inline]
    pub fn has_placeholders(&self) -> bool {
        !self.retracted.is_empty()
    }

    /// First character `op` refers to that is not here.
    pub fn missing_reference(&self, op: &TextOp) -> Option<OpId> {
        let mut missing = None;
        op.for_each_reference(|span| {
            if missing.is_none() {
                let mut at = span.id.seq;
                self.for_each_piece(span, |piece| {
                    if piece.span.id.seq == at {
                        at += u64::from(piece.span.len);
                    }
                });
                if at < span.id.seq + u64::from(span.len) {
                    missing = Some(id_add(span.id, (at - span.id.seq) as u32));
                }
            }
        });
        missing
    }
}
