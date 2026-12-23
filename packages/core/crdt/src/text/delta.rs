//! Everything a replica at some version is missing.

use super::op::{IdSpan, TextBody};
use super::order::{Run, RunIx, RunState};
use super::{TextOp, TextSeq, TextSide, id_add};
use crate::hlc::{OpId, PeerId, VersionVector};

/// Longest text of one insert in a delta, well below the wire's field limit.
const MAX_DELTA_TEXT_BYTES: usize = 1024 * 1024;

impl TextSeq {
    /// Operations not covered by `since`, parents before children.
    ///
    /// Runs travel as one operation however many keystrokes produced them, and characters deleted
    /// in the meantime travel without their text.
    pub fn delta_since(&self, since: &VersionVector) -> Vec<TextOp> {
        let mut out = Vec::new();
        let known_only = !self.inserts_since(since, &mut out);
        let inserts = out.len();
        for (&(peer, seq), entry) in &self.deletes {
            let known = since.get(PeerId(peer)).saturating_sub(seq - 1);
            if known < u64::from(entry.ops()) {
                let known = known as u32;
                let rest = entry.slice(known, u32::MAX);
                out.push(TextOp::Delete {
                    op: OpId::new(PeerId(peer), seq + u64::from(known)),
                    steps: rest.steps,
                    spans: rest.spans,
                });
            }
        }
        for mark in self.marks.values().filter(|m| !since.contains(m.op)) {
            out.push(TextOp::Mark {
                op: mark.op,
                timestamp: mark.timestamp,
                kind: mark.kind,
                value: mark.value.clone(),
                start: mark.start,
                end: mark.end,
            });
        }
        for op in self.waiting.values().flatten() {
            let ids = op.op_ids();
            if since.get(ids.id.peer) < ids.id.seq + u64::from(ids.len) - 1 {
                out.push(op.clone());
            }
        }
        if known_only && out.len() == inserts {
            out.clear();
        }
        out
    }

    /// Returns `true` when at least one insert is not covered by `since`.
    fn inserts_since(&self, since: &VersionVector, out: &mut Vec<TextOp>) -> bool {
        let mut news = false;
        // Document order puts left children in front of their parent, so walk up to the first
        // ancestor that is already sent before sending a run.
        let mut sent = vec![false; self.store.slab_len()];
        let mut path: Vec<RunIx> = Vec::new();
        for (ix, _) in self.store.iter() {
            let mut cur = Some(ix);
            while let Some(ix) = cur
                && !sent[ix as usize]
            {
                sent[ix as usize] = true;
                path.push(ix);
                cur = self.store.find(self.store.run(ix).parent).map(|(p, _)| p);
            }
            while let Some(ix) = path.pop() {
                news |= self.push_run(ix, since, out);
            }
        }
        news
    }

    fn push_run(&self, ix: RunIx, since: &VersionVector, out: &mut Vec<TextOp>) -> bool {
        let run: &Run = self.store.run(ix);
        let known = since.get(run.id.peer).saturating_sub(run.id.seq - 1);
        let news = known < u64::from(run.len);
        // The version vector of a peer covers refused ids whether or not it ever saw their
        // structure, so that part is always sent.
        let known = if run.state == RunState::Refused {
            0
        } else {
            known
        };
        if known >= u64::from(run.len) {
            return false;
        }
        let mut off = known as u32;
        let mut push = |off: u32, body: TextBody| {
            let (parent, side) = if off == 0 {
                ((run.parent != OpId::ZERO).then_some(run.parent), run.side)
            } else {
                (Some(id_add(run.id, off - 1)), TextSide::Right)
            };
            out.push(TextOp::Insert {
                id: id_add(run.id, off),
                parent,
                side,
                body,
            });
        };
        match run.state {
            RunState::Deleted => push(off, TextBody::Deleted(run.len - off)),
            RunState::Refused => push(off, TextBody::Refused(run.len - off)),
            RunState::Visible => {
                let start = self.store.start_byte(ix);
                let mut rest =
                    &self.text[start + self.char_bytes(ix, start, off)..start + run.bytes as usize];
                while !rest.is_empty() {
                    let mut cut = rest.len().min(MAX_DELTA_TEXT_BYTES);
                    while !rest.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    let (piece, tail) = rest.split_at(cut);
                    push(off, TextBody::Text(piece.to_owned()));
                    off += piece.chars().count() as u32;
                    rest = tail;
                }
            }
        }
        news
    }

    /// Ids of all characters whose insert was refused but whose place is kept.
    pub fn refused_spans(&self) -> impl Iterator<Item = IdSpan> + '_ {
        self.store
            .iter()
            .filter(|(_, run)| run.state == RunState::Refused)
            .map(|(_, run)| IdSpan::new(run.id, run.len))
    }
}
